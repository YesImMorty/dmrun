//! DreamMaker lexical analysis.
//!
//! Strings deliberately retain their escape sequences: the runtime, rather
//! than the lexer, implements DM's text escape semantics. Raw strings have a
//! distinct payload so they never need an in-band sentinel.

use std::borrow::Cow;
use std::fmt;
use std::io::Read;
use std::path::Path;

use crate::ast::Ident2;
use crate::FastSet;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct IdentKey(Ident2);

impl std::hash::Hash for IdentKey {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.as_bytes().hash(state);
    }
}

impl std::borrow::Borrow<[u8]> for IdentKey {
    #[inline]
    fn borrow(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

pub(crate) type LexerNames = Rc<RefCell<FastSet<IdentKey>>>;

const IDENT_CONT: [bool; 256] = {
    let mut table = [false; 256];
    let mut b = 0usize;
    while b < 256 {
        let ch = b as u8;
        table[b] = ch.is_ascii_alphanumeric() || ch == b'_';
        b += 1;
    }
    table
};
use crate::{Context, DMError, FileId, HasLocation, Location, Severity};

/// String literal contents and the processing mode required by the runtime.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum StrLit {
    /// A quoted or block string whose backslash escapes are still source text.
    Cooked(Box<str>),
    /// An `@` string. Its contents are verbatim and cannot be interpolated.
    Raw(Box<str>),
}

impl StrLit {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Cooked(text) | Self::Raw(text) => text,
        }
    }

    pub fn into_string(self) -> String {
        match self {
            Self::Cooked(text) | Self::Raw(text) => text.into_string(),
        }
    }

    pub fn is_raw(&self) -> bool {
        matches!(self, Self::Raw(_))
    }
}

impl From<StrLit> for String {
    fn from(value: StrLit) -> Self {
        value.into_string()
    }
}

/// A punctuation token recognized by DreamMaker.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Punctuation {
    Tab,
    Newline,
    Space,
    Not,
    NotEq,
    DoubleQuote,
    Hash,
    EscapedHash,
    TokenPaste,
    TokenRepeat,
    Backslash,
    Mod,
    FloatMod,
    FloatModAssign,
    ModAssign,
    BitAnd,
    And,
    AndAssign,
    BitAndAssign,
    SingleQuote,
    LParen,
    RParen,
    Mul,
    Pow,
    MulAssign,
    Add,
    PlusPlus,
    AddAssign,
    Comma,
    Sub,
    MinusMinus,
    SubAssign,
    Dot,
    TightDot,
    Super,
    Ellipsis,
    Slash,
    BlockComment,
    LineComment,
    DivAssign,
    Colon,
    LeadingColon,
    CloseColon,
    Scope,
    AssignInto,
    Semicolon,
    Less,
    LShift,
    LShiftAssign,
    LessEq,
    LessOrGreater,
    LessGreater,
    Assign,
    Eq,
    Greater,
    GreaterEq,
    RShift,
    RShiftAssign,
    QuestionMark,
    SafeDot,
    SafeColon,
    SafeLBracket,
    LBracket,
    RBracket,
    BitXor,
    BitXorAssign,
    LBrace,
    BlockString,
    BitOr,
    BitOrAssign,
    Or,
    OrAssign,
    RBrace,
    BitNot,
    NotEquiv,
    Equiv,
    In,
}

impl Punctuation {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tab => "\t",
            Self::Newline => "\n",
            Self::Space => " ",
            Self::Not => "!",
            Self::NotEq => "!=",
            Self::DoubleQuote => "\"",
            Self::Hash | Self::EscapedHash => "#",
            Self::TokenPaste => "##",
            Self::TokenRepeat => "###",
            Self::Backslash => "\\",
            Self::Mod => "%",
            Self::FloatMod => "%%",
            Self::FloatModAssign => "%%=",
            Self::ModAssign => "%=",
            Self::BitAnd => "&",
            Self::And => "&&",
            Self::AndAssign => "&&=",
            Self::BitAndAssign => "&=",
            Self::SingleQuote => "'",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::Mul => "*",
            Self::Pow => "**",
            Self::MulAssign => "*=",
            Self::Add => "+",
            Self::PlusPlus => "++",
            Self::AddAssign => "+=",
            Self::Comma => ",",
            Self::Sub => "-",
            Self::MinusMinus => "--",
            Self::SubAssign => "-=",
            Self::Dot | Self::TightDot => ".",
            Self::Super => "..",
            Self::Ellipsis => "...",
            Self::Slash => "/",
            Self::BlockComment => "/*",
            Self::LineComment => "//",
            Self::DivAssign => "/=",
            Self::Colon | Self::LeadingColon | Self::CloseColon => ":",
            Self::Scope => "::",
            Self::AssignInto => ":=",
            Self::Semicolon => ";",
            Self::Less => "<",
            Self::LShift => "<<",
            Self::LShiftAssign => "<<=",
            Self::LessEq => "<=",
            Self::LessOrGreater => "<=>",
            Self::LessGreater => "<>",
            Self::Assign => "=",
            Self::Eq => "==",
            Self::Greater => ">",
            Self::GreaterEq => ">=",
            Self::RShift => ">>",
            Self::RShiftAssign => ">>=",
            Self::QuestionMark => "?",
            Self::SafeDot => "?.",
            Self::SafeColon => "?:",
            Self::SafeLBracket => "?[",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::BitXor => "^",
            Self::BitXorAssign => "^=",
            Self::LBrace => "{",
            Self::BlockString => "{\"",
            Self::BitOr => "|",
            Self::BitOrAssign => "|=",
            Self::Or => "||",
            Self::OrAssign => "||=",
            Self::RBrace => "}",
            Self::BitNot => "~",
            Self::NotEquiv => "~!",
            Self::Equiv => "~=",
            Self::In => "in",
        }
    }

    pub fn single_quoted(self) -> &'static str {
        match self {
            Self::Tab => "'\t'",
            Self::Newline => "'\n'",
            Self::Space => "' '",
            Self::Not => "'!'",
            Self::NotEq => "'!='",
            Self::DoubleQuote => "'\"'",
            Self::Hash | Self::EscapedHash => "'#'",
            Self::TokenPaste => "'##'",
            Self::TokenRepeat => "'###'",
            Self::Backslash => "'\\'",
            Self::Mod => "'%'",
            Self::FloatMod => "'%%'",
            Self::FloatModAssign => "'%%='",
            Self::ModAssign => "'%='",
            Self::BitAnd => "'&'",
            Self::And => "'&&'",
            Self::AndAssign => "'&&='",
            Self::BitAndAssign => "'&='",
            Self::SingleQuote => "'''",
            Self::LParen => "'('",
            Self::RParen => "')'",
            Self::Mul => "'*'",
            Self::Pow => "'**'",
            Self::MulAssign => "'*='",
            Self::Add => "'+'",
            Self::PlusPlus => "'++'",
            Self::AddAssign => "'+='",
            Self::Comma => "','",
            Self::Sub => "'-'",
            Self::MinusMinus => "'--'",
            Self::SubAssign => "'-='",
            Self::Dot | Self::TightDot => "'.'",
            Self::Super => "'..'",
            Self::Ellipsis => "'...'",
            Self::Slash => "'/'",
            Self::BlockComment => "'/*'",
            Self::LineComment => "'//'",
            Self::DivAssign => "'/='",
            Self::Colon | Self::LeadingColon | Self::CloseColon => "':'",
            Self::Scope => "'::'",
            Self::AssignInto => "':='",
            Self::Semicolon => "';'",
            Self::Less => "'<'",
            Self::LShift => "'<<'",
            Self::LShiftAssign => "'<<='",
            Self::LessEq => "'<='",
            Self::LessOrGreater => "'<=>'",
            Self::LessGreater => "'<>'",
            Self::Assign => "'='",
            Self::Eq => "'=='",
            Self::Greater => "'>'",
            Self::GreaterEq => "'>='",
            Self::RShift => "'>>'",
            Self::RShiftAssign => "'>>='",
            Self::QuestionMark => "'?'",
            Self::SafeDot => "'?.'",
            Self::SafeColon => "'?:'",
            Self::SafeLBracket => "'?['",
            Self::LBracket => "'['",
            Self::RBracket => "']'",
            Self::BitXor => "'^'",
            Self::BitXorAssign => "'^='",
            Self::LBrace => "'{'",
            Self::BlockString => "'{\"'",
            Self::BitOr => "'|'",
            Self::BitOrAssign => "'|='",
            Self::Or => "'||'",
            Self::OrAssign => "'||='",
            Self::RBrace => "'}'",
            Self::BitNot => "'~'",
            Self::NotEquiv => "'~!'",
            Self::Equiv => "'~='",
            Self::In => "'in'",
        }
    }
}

impl fmt::Display for Punctuation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Group by first byte, with longest forms preceding their prefixes.
#[cfg(test)]
const PUNCTUATION_TABLE: &[(&[u8], Punctuation)] = &[
    (b" ", Punctuation::Space),
    (b"!=", Punctuation::NotEq),
    (b"!", Punctuation::Not),
    (b"###", Punctuation::TokenRepeat),
    (b"##", Punctuation::TokenPaste),
    (b"#", Punctuation::Hash),
    (b"%%=", Punctuation::FloatModAssign),
    (b"%%", Punctuation::FloatMod),
    (b"%=", Punctuation::ModAssign),
    (b"%", Punctuation::Mod),
    (b"&&=", Punctuation::AndAssign),
    (b"&&", Punctuation::And),
    (b"&=", Punctuation::BitAndAssign),
    (b"&", Punctuation::BitAnd),
    (b"'", Punctuation::SingleQuote),
    (b"(", Punctuation::LParen),
    (b")", Punctuation::RParen),
    (b"**", Punctuation::Pow),
    (b"*=", Punctuation::MulAssign),
    (b"*", Punctuation::Mul),
    (b"++", Punctuation::PlusPlus),
    (b"+=", Punctuation::AddAssign),
    (b"+", Punctuation::Add),
    (b",", Punctuation::Comma),
    (b"--", Punctuation::MinusMinus),
    (b"-=", Punctuation::SubAssign),
    (b"-", Punctuation::Sub),
    (b"...", Punctuation::Ellipsis),
    (b"..", Punctuation::Super),
    (b".", Punctuation::Dot),
    (b"/*", Punctuation::BlockComment),
    (b"//", Punctuation::LineComment),
    (b"/=", Punctuation::DivAssign),
    (b"/", Punctuation::Slash),
    (b"::", Punctuation::Scope),
    (b":=", Punctuation::AssignInto),
    (b":", Punctuation::Colon),
    (b";", Punctuation::Semicolon),
    (b"<<=", Punctuation::LShiftAssign),
    (b"<=>", Punctuation::LessOrGreater),
    (b"<<", Punctuation::LShift),
    (b"<=", Punctuation::LessEq),
    (b"<>", Punctuation::LessGreater),
    (b"<", Punctuation::Less),
    (b"==", Punctuation::Eq),
    (b"=", Punctuation::Assign),
    (b">>=", Punctuation::RShiftAssign),
    (b">=", Punctuation::GreaterEq),
    (b">>", Punctuation::RShift),
    (b">", Punctuation::Greater),
    (b"?.", Punctuation::SafeDot),
    (b"?:", Punctuation::SafeColon),
    (b"?[", Punctuation::SafeLBracket),
    (b"?", Punctuation::QuestionMark),
    (b"[", Punctuation::LBracket),
    (b"\t", Punctuation::Tab),
    (b"\n", Punctuation::Newline),
    (b"\"", Punctuation::DoubleQuote),
    (b"]", Punctuation::RBracket),
    (b"^=", Punctuation::BitXorAssign),
    (b"^", Punctuation::BitXor),
    (b"{\"", Punctuation::BlockString),
    (b"{", Punctuation::LBrace),
    (b"||=", Punctuation::OrAssign),
    (b"||", Punctuation::Or),
    (b"|=", Punctuation::BitOrAssign),
    (b"|", Punctuation::BitOr),
    (b"}", Punctuation::RBrace),
    (b"~!", Punctuation::NotEquiv),
    (b"~=", Punctuation::Equiv),
    (b"~", Punctuation::BitNot),
];



/// A documentation comment's target item.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum DocTarget {
    FollowingItem,
    EnclosingItem,
}

/// Line and block documentation comments.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum CommentKind {
    Block,
    Line,
}

/// A documentation comment, without its opening and closing delimiters.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct DocComment {
    pub kind: CommentKind,
    pub target: DocTarget,
    pub text: Box<str>,
}

impl DocComment {
    pub fn new(kind: CommentKind, target: DocTarget) -> Self {
        Self { kind, target, text: Box::default() }
    }

    pub fn describe_type(&self) -> &'static str {
        match (self.kind, self.target) {
            (CommentKind::Block, DocTarget::FollowingItem) => "/**",
            (CommentKind::Block, DocTarget::EnclosingItem) => "/*!",
            (CommentKind::Line, DocTarget::FollowingItem) => "///",
            (CommentKind::Line, DocTarget::EnclosingItem) => "//!",
        }
    }
}

impl fmt::Display for DocComment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.describe_type())?;
        f.write_str(&self.text)?;
        if self.kind == CommentKind::Block {
            f.write_str("*/")?;
        }
        Ok(())
    }
}

/// A single lexical token.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Token {
    /// Convenience value for parsers. The lexer itself does not emit this.
    Eof,
    Punct(Punctuation),
    /// Identifier text and whether a space or tab immediately followed it.
    Ident(#[serde(with = "macro_ident")] Ident2, bool),
    /// A non-interpolated string. Raw and cooked contents are explicit.
    String(StrLit),
    InterpStringBegin(String),
    InterpStringPart(String),
    InterpStringEnd(String),
    Resource(String),
    Int(i32),
    Float(f32),
    DocComment(DocComment),
    /// In-band syntax pragma transition emitted by `Preprocessor` for `Parser`.
    Pragma(crate::SyntaxState),
    /// A directive took the end of this line, so only a new indentation ends the statement.
    LineJoin,
}

// Lexer tokens in a directive journal are independent of the compiled
// object tree's AST identifier dictionary.
mod macro_ident {
    use super::Ident2;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(name: &Ident2, serializer: S) -> Result<S::Ok,S::Error> {
        serializer.serialize_str(name.as_str())
    }
    pub fn deserialize<'de,D: Deserializer<'de>>(deserializer: D) -> Result<Ident2,D::Error> {
        Ok(String::deserialize(deserializer)?.into())
    }
}

impl Token {
    pub fn is_whitespace(&self) -> bool {
        matches!(
            self,
            Self::DocComment(_)
                | Self::Eof
                | Self::Punct(Punctuation::Tab)
                | Self::Punct(Punctuation::Newline)
                | Self::Punct(Punctuation::Space)
        )
    }

    pub fn is_ident(&self, ident: &str) -> bool {
        matches!(self, Self::Ident(candidate, _) if candidate == ident)
    }

    /// Whether pretty-printing should insert a separator before this token.
    pub fn separate_from(&self, previous: &Token) -> bool {
        use Punctuation::*;
        const SPACED: &[Punctuation] = &[
            In, Eq, NotEq, Mod, FloatMod, And, BitAndAssign, AndAssign, Mul, Pow,
            MulAssign, Add, AddAssign, Sub, SubAssign, DivAssign, Colon, AssignInto,
            Less, LShift, LShiftAssign, LessEq, LessOrGreater, LessGreater, Assign,
            Greater, GreaterEq, RShift, RShiftAssign, QuestionMark, BitXorAssign,
            BitOrAssign, OrAssign, Or,
        ];
        if [self, previous].into_iter().any(|token| {
            matches!(token, Token::Punct(punctuation) if SPACED.contains(punctuation))
        }) {
            return true;
        }

        if matches!(previous, Token::Ident(_, true) | Token::Punct(Comma)) {
            return true;
        }
        match (previous, self) {
            (Token::Ident(_, _), Token::Punct(_))
            | (Token::Ident(_, _), Token::InterpStringEnd(_))
            | (Token::Ident(_, _), Token::InterpStringPart(_))
            | (Token::Punct(_), Token::Ident(_, _))
            | (Token::InterpStringBegin(_), Token::Ident(_, _))
            | (Token::InterpStringPart(_), Token::Ident(_, _)) => false,
            (Token::Ident(_, _), _) | (_, Token::Ident(_, _)) => true,
            _ => false,
        }
    }

    pub fn single_quoted(&self) -> Cow<'static, str> {
        match self {
            Self::Eof => Cow::Borrowed("EOF"),
            Self::Punct(punctuation) => Cow::Borrowed(punctuation.single_quoted()),
            _ => Cow::Owned(format!("'{self}'")),
        }
    }
}

/// Format a raw string without changing its contents.
fn format_raw(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    if !text.contains('"') && !text.contains('\r') && !text.contains('\n') {
        return write!(f, "@\"{text}\"");
    }
    if !text.contains("\"}") {
        return write!(f, "@{{\"{text}\"}}");
    }
    let mut salt = 0usize;
    loop {
        let delimiter = if salt == 0 { "dmrun".to_owned() } else { format!("dmrun{salt}") };
        if !text.contains(&delimiter) {
            return write!(f, "@({delimiter}){text}{delimiter}");
        }
        salt += 1;
    }
}

impl fmt::Display for StrLit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cooked(text) => Quote(text).fmt(f),
            Self::Raw(text) => format_raw(f, text),
        }
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Eof => f.write_str("__EOF__"),
            Self::Punct(punctuation) => punctuation.fmt(f),
            Self::Ident(ident, _) => f.write_str(ident),
            Self::String(string) => string.fmt(f),
            Self::InterpStringBegin(text) => write!(f, "\"{text}["),
            Self::InterpStringPart(text) => write!(f, "]{text}["),
            Self::InterpStringEnd(text) => write!(f, "]{text}\""),
            Self::Resource(path) => write!(f, "'{path}'"),
            Self::Int(value) => FormatFloat(*value as f32).fmt(f),
            Self::Float(value) => FormatFloat(*value).fmt(f),
            Self::DocComment(comment) => comment.fmt(f),
            Self::Pragma(_) | Self::LineJoin => Ok(()),
        }
    }
}

/// Quote source text whose escapes have not yet been interpreted.
pub struct Quote<'a>(pub &'a str);

impl fmt::Display for Quote<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.contains("\"}") {
            format_raw(f, self.0)
        } else if self.0.contains('"') || self.0.contains('\n') {
            write!(f, "{{\"{}\"}}", self.0)
        } else {
            write!(f, "\"{}\"", self.0)
        }
    }
}

/// Format a number using DM's ordinary six-significant-digit presentation.
pub struct FormatFloat(pub f32);

impl fmt::Display for FormatFloat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.0;
        if value.is_nan() {
            return f.write_str(if value.is_sign_negative() { "-1.#IND" } else { "1.#IND" });
        }
        if value.is_infinite() {
            return f.write_str(if value.is_sign_negative() { "-1.#INF" } else { "1.#INF" });
        }
        if value == 0.0 {
            return f.write_str("0");
        }

        let exponent = value.abs().log10().floor();
        let factor = 10.0f32.powf(5.0 - exponent);
        if exponent >= 6.0 || exponent <= -5.0 {
            let mantissa = (value * factor).round() * 1.0e-5;
            let mut precision = 0;
            while precision < 5
                && (mantissa * 10.0f32.powi(precision))
                    != (mantissa * 10.0f32.powi(precision)).round()
            {
                precision += 1;
            }
            write!(f, "{:.*}e{:+04}", precision as usize, mantissa, exponent)
        } else {
            write!(f, "{}", (value * factor).round() / factor)
        }
    }
}

/// A token and its source position.
#[derive(Clone, Debug, PartialEq)]
pub struct LocatedToken {
    pub location: Location,
    pub token: Token,
}

impl LocatedToken {
    pub const fn new(location: Location, token: Token) -> Self {
        Self { location, token }
    }
}

fn from_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| byte as char).collect()
}

/// Decode source as UTF-8, using one Unicode scalar per byte for legacy files.
pub fn from_utf8_or_latin1(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => from_latin1(error.as_bytes()),
    }
}

/// Borrow valid UTF-8 and allocate only for legacy source bytes.
pub fn from_utf8_or_latin1_borrowed(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => Cow::Owned(from_latin1(bytes)),
    }
}

/// Byte cursor with DM's one-byte-per-column source locations.
pub struct LocationTracker<'a> {
    inner: Cow<'a, [u8]>,
    offset: usize,
    location: Location,
    at_line_end: bool,
}

impl<'a> LocationTracker<'a> {
    pub fn new(file: FileId, inner: Cow<'a, [u8]>) -> Self {
        let offset = if inner.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
        Self {
            inner,
            offset,
            location: Location { file, line: 0, column: 0 },
            at_line_end: true,
        }
    }

    pub fn from_location(location: Location, inner: Cow<'a, [u8]>) -> Self {
        let at_line_end = location.column == u16::MAX;
        Self { inner, offset: 0, location: location.pred(), at_line_end }
    }

    pub fn count_location<'b>(file: FileId, content: &'b [u8]) -> Location {
        let mut tracker = LocationTracker::<'b>::new(file, Cow::Borrowed(content));
        tracker.by_ref().for_each(drop);
        tracker.location()
    }

    pub fn location(&self) -> Location {
        self.location
    }

    pub fn remaining(&self) -> &[u8] {
        &self.inner[self.offset..]
    }

    fn peek(&self) -> Option<u8> {
        self.remaining().first().copied()
    }

    #[inline]
    fn advance_on_line(&mut self, count: usize) {
        self.offset += count;
        self.location.column = u16::try_from(self.location.column as usize + count)
            .expect("per-line source column limit exceeded");
    }
}

impl fmt::Debug for LocationTracker<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocationTracker")
            .field("offset", &self.offset)
            .field("location", &self.location)
            .field("at_line_end", &self.at_line_end)
            .finish()
    }
}

impl Iterator for LocationTracker<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        let &byte = self.inner.get(self.offset)?;
        if self.at_line_end {
            self.at_line_end = false;
            self.location.line = self.location.line.checked_add(1)
                .expect("per-file source line limit exceeded");
            self.location.column = 0;
        }
        self.offset += 1;
        self.location.column = self.location.column.checked_add(1)
            .expect("per-line source column limit exceeded");
        if byte == b'\n' {
            self.at_line_end = true;
        }
        Some(byte)
    }
}

fn buffer_read<R: Read>(file: FileId, mut reader: R) -> Result<Vec<u8>, DMError> {
    let mut bytes = Vec::new();
    if let Err(error) = reader.read_to_end(&mut bytes) {
        return Err(DMError::new(LocationTracker::count_location(file, &bytes), "i/o error reading file").with_cause(error));
    }
    Ok(bytes)
}

/// Read a complete source file, retaining the partial-read location on error.
pub fn buffer_file(file: FileId, path: &Path) -> Result<Vec<u8>, DMError> {
    let mut bytes = std::fs::metadata(path)
        .ok()
        .map(|metadata| Vec::with_capacity(metadata.len() as usize + 1))
        .unwrap_or_default();
    let mut file_handle = std::fs::File::open(path).map_err(|error| {
        DMError::new(Location { file, line: 1, column: 1 }, "i/o error opening file").with_cause(error)
    })?;
    if let Err(error) = file_handle.read_to_end(&mut bytes) {
        return Err(DMError::new(LocationTracker::count_location(file, &bytes), "i/o error reading file").with_cause(error));
    }
    Ok(bytes)
}

#[derive(Copy, Clone, Debug)]
enum StringEnd {
    Quote,
    Block,
}

#[derive(Copy, Clone, Debug)]
struct Interpolation {
    end: StringEnd,
    brackets: usize,
    parentheses: usize,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Directive {
    None,
    Hash,
    /// Before the name of a `#define`.
    DefineName,
    /// Immediately after a `#define` name where `(` opens a parameter list.
    DefineParamsStart,
    /// Inside the parameter list of a function-like `#define`.
    DefineParams,
    /// Before the name of an `#undef`, `#ifdef` or `#ifndef`.
    MacroName,
    /// On an `#if` or `#elif` condition line where another `#` starts a directive.
    Condition,
    Ordinary,
    Include,
    Stringy,
}

/// Streaming lexer. Diagnostics are registered on the compilation context.
pub struct Lexer<'ctx> {
    context: &'ctx Context,
    pub(crate) names: LexerNames,
    input: LocationTracker<'ctx>,
    last_token_start: usize,
    final_newline: bool,
    at_line_head: bool,
    close_allowed: bool,
    directive: Directive,
    /// Set while the source belongs to an inactive conditional branch.
    pub(crate) skipping: bool,
    interpolations: Vec<Interpolation>,
}

impl fmt::Debug for Lexer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lexer")
            .field("input", &self.input)
            .field("final_newline", &self.final_newline)
            .field("at_line_head", &self.at_line_head)
            .field("close_allowed", &self.close_allowed)
            .field("directive", &self.directive)
            .field("interpolations", &self.interpolations)
            .finish()
    }
}

impl HasLocation for Lexer<'_> {
    fn location(&self) -> Location {
        self.input.location()
    }
}

impl<'ctx> Lexer<'ctx> {
    pub fn new<I: Into<Cow<'ctx, [u8]>>>(context: &'ctx Context, file: FileId, input: I) -> Self {
        Self::from_input(context, LocationTracker::new(file, input.into()))
    }

    pub fn from_input(context: &'ctx Context, input: LocationTracker<'ctx>) -> Self {
        Self {
            context,
            input,
            names: Default::default(),
            last_token_start: 0,
            final_newline: false,
            at_line_head: true,
            close_allowed: true,
            directive: Directive::None,
            skipping: false,
            interpolations: Vec::new(),
        }
    }

    /// Verbatim source slice covered by the most recently emitted token.
    pub(crate) fn last_token_raw(&self) -> Cow<'_, str> {
        let start = self.last_token_start.min(self.input.offset);
        from_utf8_or_latin1_borrowed(&self.input.inner[start..self.input.offset])
    }

    pub fn from_read<R: Read>(context: &'ctx Context, file: FileId, reader: R) -> Result<Self, DMError> {
        Ok(Self::new(context, file, buffer_read(file, reader)?))
    }

    pub fn from_file(context: &'ctx Context, file: FileId, path: &Path) -> Result<Self, DMError> {
        Ok(Self::new(context, file, buffer_file(file, path)?))
    }

    pub fn remaining(&self) -> &[u8] {
        self.input.remaining()
    }

    fn peek(&self) -> Option<u8> {
        self.input.peek()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let previous_line = self.input.location().line;
        let byte = self.input.next();
        if self.input.location().line > previous_line {
            self.at_line_head = true;
            self.directive = Directive::None;
        }
        if let Some(byte) = byte {
            if byte != b' ' && byte != b'\t' {
                self.at_line_head = false;
            }
        }
        byte
    }

    fn error(&self, location: Location, message: impl Into<String>) {
        DMError::new(location, message).register(self.context);
    }

    /// Skip insignificant horizontal layout, or one continued physical line.
    fn skip_layout(&mut self, continuation: bool) {
        if !continuation && !self.at_line_head && !self.input.at_line_end {
            let rem = self.remaining();
            let mut n = 0usize;
            let mut saw_ws = false;
            while n < rem.len() {
                match rem[n] {
                    b' ' | b'\t' => {
                        saw_ws = true;
                        n += 1;
                    }
                    b'\r' => n += 1,
                    _ => break,
                }
            }
            if n > 0 {
                self.input.advance_on_line(n);
                if saw_ws {
                    self.close_allowed = false;
                }
            }
            return;
        }
        let mut continuation = if continuation { 2 } else { 0 };
        loop {
            match self.peek() {
                Some(b'\r') => {
                    self.next_byte();
                }
                Some(b' ' | b'\t') if (!self.at_line_head && !self.input.at_line_end) || continuation > 0 => {
                    self.next_byte();
                    self.close_allowed = false;
                }
                Some(b'\n') if continuation == 2 => {
                    self.next_byte();
                    continuation = 1;
                    self.close_allowed = true;
                }
                _ => return,
            }
        }
    }

    /// Whether the next non-comment, non-continuation byte is not horizontal
    /// whitespace or end-of-line/file. Block comments and `\` line continuations
    /// are transparent, matching BYOND's adjacency rules for `:label` and `.path`.
    fn peek_touches_next(&self) -> bool {
        let bytes = self.remaining();
        let mut i = 0;
        let mut after_continuation = false;
        loop {
            match bytes.get(i).copied() {
                None | Some(b'\r' | b'\n') => return false,
                Some(b' ' | b'\t') => {
                    if after_continuation {
                        i += 1;
                    } else {
                        return false;
                    }
                }
                Some(b'/') if bytes.get(i + 1) == Some(&b'*') => {
                    i += 2;
                    let mut depth = 1usize;
                    while i < bytes.len() && depth > 0 {
                        if bytes[i..].starts_with(b"/*") {
                            depth += 1;
                            i += 2;
                        } else if bytes[i..].starts_with(b"*/") {
                            depth -= 1;
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                }
                Some(b'/') if bytes.get(i + 1) == Some(&b'/') => return false,
                Some(b'\\') => {
                    let mut j = i + 1;
                    if bytes.get(j) == Some(&b'\r') {
                        j += 1;
                    }
                    if bytes.get(j) == Some(&b'\n') {
                        j += 1;
                        after_continuation = true;
                        i = j;
                    } else {
                        return true;
                    }
                }
                Some(_) => return true,
            }
        }
    }

    /// Whether horizontal whitespace follows after skipping any immediately
    /// adjacent block comments (matching BYOND for `goto a/*hi*/ :`, `a/*hi*/ :`,
    /// and `#define FOO/*hi*/ (x)`).
    fn peek_has_trailing_hspace(&self) -> bool {
        let bytes = self.remaining();
        let mut i = 0;
        loop {
            match bytes.get(i).copied() {
                Some(b' ' | b'\t' | b'\r' | b'\n') => return true,
                Some(b'/') if bytes.get(i + 1) == Some(&b'*') => {
                    i += 2;
                    let mut depth = 1usize;
                    while i < bytes.len() && depth > 0 {
                        if bytes[i..].starts_with(b"/*") {
                            depth += 1;
                            i += 2;
                        } else if bytes[i..].starts_with(b"*/") {
                            depth -= 1;
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                }
                _ => return false,
            }
        }
    }

    #[inline]
    fn read_punctuation(&mut self, first: u8) -> Option<Punctuation> {
        use Punctuation as P;
        let rem = self.input.remaining();
        let b1 = rem.first().copied();
        let (punct, extra) = match first {
            b'(' => (P::LParen, 0),
            b')' => (P::RParen, 0),
            b',' => (P::Comma, 0),
            b';' => (P::Semicolon, 0),
            b'[' => (P::LBracket, 0),
            b']' => (P::RBracket, 0),
            b'}' => (P::RBrace, 0),
            b'"' => (P::DoubleQuote, 0),
            b'\'' => (P::SingleQuote, 0),
            b' ' => (P::Space, 0),
            b'\t' => (P::Tab, 0),
            b'\n' => (P::Newline, 0),
            b'/' => match b1 {
                Some(b'/') => (P::LineComment, 1),
                Some(b'*') => (P::BlockComment, 1),
                Some(b'=') => (P::DivAssign, 1),
                _ => (P::Slash, 0),
            },
            b'.' => match b1 {
                Some(b'.') => if rem.get(1) == Some(&b'.') { (P::Ellipsis, 2) } else { (P::Super, 1) },
                _ => (P::Dot, 0),
            },
            b'=' => match b1 {
                Some(b'=') => (P::Eq, 1),
                _ => (P::Assign, 0),
            },
            b':' => match b1 {
                Some(b':') => (P::Scope, 1),
                Some(b'=') => (P::AssignInto, 1),
                _ => (P::Colon, 0),
            },
            b'{' => match b1 {
                Some(b'"') => (P::BlockString, 1),
                _ => (P::LBrace, 0),
            },
            b'!' => match b1 {
                Some(b'=') => (P::NotEq, 1),
                _ => (P::Not, 0),
            },
            b'+' => match b1 {
                Some(b'+') => (P::PlusPlus, 1),
                Some(b'=') => (P::AddAssign, 1),
                _ => (P::Add, 0),
            },
            b'-' => match b1 {
                Some(b'-') => (P::MinusMinus, 1),
                Some(b'=') => (P::SubAssign, 1),
                _ => (P::Sub, 0),
            },
            b'*' => match b1 {
                Some(b'*') => (P::Pow, 1),
                Some(b'=') => (P::MulAssign, 1),
                _ => (P::Mul, 0),
            },
            b'<' => match b1 {
                Some(b'<') => if rem.get(1) == Some(&b'=') { (P::LShiftAssign, 2) } else { (P::LShift, 1) },
                Some(b'=') => if rem.get(1) == Some(&b'>') { (P::LessOrGreater, 2) } else { (P::LessEq, 1) },
                Some(b'>') => (P::LessGreater, 1),
                _ => (P::Less, 0),
            },
            b'>' => match b1 {
                Some(b'>') => if rem.get(1) == Some(&b'=') { (P::RShiftAssign, 2) } else { (P::RShift, 1) },
                Some(b'=') => (P::GreaterEq, 1),
                _ => (P::Greater, 0),
            },
            b'&' => match b1 {
                Some(b'&') => if rem.get(1) == Some(&b'=') { (P::AndAssign, 2) } else { (P::And, 1) },
                Some(b'=') => (P::BitAndAssign, 1),
                _ => (P::BitAnd, 0),
            },
            b'|' => match b1 {
                Some(b'|') => if rem.get(1) == Some(&b'=') { (P::OrAssign, 2) } else { (P::Or, 1) },
                Some(b'=') => (P::BitOrAssign, 1),
                _ => (P::BitOr, 0),
            },
            b'?' => match b1 {
                Some(b'.') => (P::SafeDot, 1),
                Some(b':') => (P::SafeColon, 1),
                Some(b'[') => (P::SafeLBracket, 1),
                _ => (P::QuestionMark, 0),
            },
            b'#' => match b1 {
                Some(b'#') => if rem.get(1) == Some(&b'#') { (P::TokenRepeat, 2) } else { (P::TokenPaste, 1) },
                _ => (P::Hash, 0),
            },
            b'%' => match b1 {
                Some(b'%') => if rem.get(1) == Some(&b'=') { (P::FloatModAssign, 2) } else { (P::FloatMod, 1) },
                Some(b'=') => (P::ModAssign, 1),
                _ => (P::Mod, 0),
            },
            b'^' => match b1 {
                Some(b'=') => (P::BitXorAssign, 1),
                _ => (P::BitXor, 0),
            },
            b'~' => match b1 {
                Some(b'!') => (P::NotEquiv, 1),
                Some(b'=') => (P::Equiv, 1),
                _ => (P::BitNot, 0),
            },
            _ => return None,
        };
        if extra > 0 {
            self.input.advance_on_line(extra);
        }
        Some(punct)
    }

    fn read_identifier_token(&mut self) -> Token {
        let start = self.input.offset - 1;
        // The first byte already established line and directive state.
        let rem = &self.input.inner[start..];
        let mut len = usize::from(rem[0] != b'\\');
        let mut escaped = false;
        loop {
            while len < rem.len() && IDENT_CONT[rem[len] as usize] {
                len += 1;
            }
            if !starts_escape(&rem[len..]) { break; }
            escaped = true;
            len += 2;
        }
        self.input.advance_on_line(len - 1);
        let whitespace = match self.peek() {
            Some(b' ' | b'\t' | b'\r' | b'\n') => true,
            Some(b'/') => self.peek_has_trailing_hspace(),
            _ => false,
        };
        let prev_directive = self.directive;
        if !escaped {
            // Fast path: every scanned byte is ASCII IDENT_CONT. Look up directly
            // by `&[u8]` in `LexerNames` so cache hits skip UTF-8 validation completely.
            let slice = &self.input.inner[start..start + len];
            match prev_directive {
                Directive::None | Directive::Ordinary | Directive::Include | Directive::Condition | Directive::Stringy => {}
                Directive::Hash => {
                    self.directive = match slice {
                        b"warn" | b"error" => Directive::Stringy,
                        b"include" => Directive::Include,
                        b"define" => Directive::DefineName,
                        b"undef" | b"ifdef" | b"ifndef" => Directive::MacroName,
                        b"if" | b"elif" => Directive::Condition,
                        _ => Directive::Ordinary,
                    };
                }
                Directive::DefineName => {
                    self.directive = if whitespace { Directive::Ordinary } else { Directive::DefineParamsStart };
                }
                Directive::MacroName | Directive::DefineParamsStart => self.directive = Directive::Ordinary,
                Directive::DefineParams => {}
            }
            let raw_directive_word = matches!(
                prev_directive,
                Directive::Hash | Directive::DefineName | Directive::MacroName | Directive::DefineParams
            );
            if !raw_directive_word && slice == b"in" {
                self.close_allowed = false;
                return Token::Punct(Punctuation::In);
            }
            let mut names = self.names.borrow_mut();
            let name = if let Some(shared) = names.get(slice) {
                shared.0.clone()
            } else {
                let text = std::str::from_utf8(slice).expect("ASCII identifier");
                let name = Ident2::from(text);
                names.insert(IdentKey(name.clone()));
                name
            };
            self.close_allowed = true;
            return Token::Ident(name, whitespace);
        }

        let raw = from_utf8_or_latin1_borrowed(&self.input.inner[start..start + len]);
        let mut text = Cow::Borrowed(raw.as_ref());
        match prev_directive {
            Directive::Hash => {
                self.directive = match raw.as_ref() {
                    "warn" | "error" => Directive::Stringy,
                    "include" => Directive::Include,
                    "define" => Directive::DefineName,
                    "undef" | "ifdef" | "ifndef" => Directive::MacroName,
                    "if" | "elif" => Directive::Condition,
                    _ => Directive::Ordinary,
                };
            }
            // Escaped macro names keep their raw backslashes, and macro parameter
            // names keep them so `#define M(a\+b)` / `M(a\b)` / `M(\a)` are rejected.
            Directive::DefineName => {
                self.directive = if whitespace { Directive::Ordinary } else { Directive::DefineParamsStart };
            }
            Directive::MacroName => self.directive = Directive::Ordinary,
            Directive::DefineParams => {}
            Directive::DefineParamsStart => {
                self.directive = Directive::Ordinary;
                text = Cow::Owned(unescape_name(&raw));
            }
            _ => text = Cow::Owned(unescape_name(&raw)),
        }
        let text = &*text;
        let raw_directive_word = matches!(
            prev_directive,
            Directive::Hash | Directive::DefineName | Directive::MacroName | Directive::DefineParams
        );
        if !raw_directive_word {
            if text == "in" {
                self.close_allowed = false;
                return Token::Punct(Punctuation::In);
            }
            if let Some(op) = escaped_operator(text) {
                self.close_allowed = false;
                return Token::Punct(op);
            }
        }
        let mut names = self.names.borrow_mut();
        let name = if let Some(shared) = names.get(text.as_bytes()) {
            shared.0.clone()
        } else {
            let name = Ident2::from(text);
            names.insert(IdentKey(name.clone()));
            name
        };
        self.close_allowed = true;
        Token::Ident(name, whitespace)
    }

    fn read_resource(&mut self, start: Location) -> Token {
        let mut bytes = Vec::new();
        let mut segment = self.input.offset;
        // Preserve the two leading separators of UNC and verbatim paths.
        if self.remaining().starts_with(b"\\\\") && !self.remaining().starts_with(b"\\\\\\\\") {
            self.next_byte();
            self.next_byte();
        }
        while let Some(byte) = self.next_byte() {
            match byte {
                b'\'' => {
                    let tail = &self.input.inner[segment..self.input.offset - 1];
                    if bytes.is_empty() {
                        return Token::Resource(from_utf8_or_latin1_borrowed(tail).into_owned());
                    }
                    bytes.extend_from_slice(tail);
                    return Token::Resource(from_utf8_or_latin1(bytes));
                }
                // A single backslash between path components is a DM path
                // separator. Keep escaped quotes and doubled slashes literal.
                b'\\' if matches!(self.peek(), Some(b'\\' | b'\'')) => {
                    bytes.extend_from_slice(&self.input.inner[segment..self.input.offset - 1]);
                    segment = self.input.offset;
                    self.next_byte();
                }
                _ => {}
            }
        }
        self.error(start, "unterminated resource literal");
        bytes.extend_from_slice(&self.input.inner[segment..self.input.offset]);
        Token::Resource(from_utf8_or_latin1(bytes))
    }

    fn skip_line_continuation_layout(&mut self) {
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\r')) {
                self.next_byte();
            }
            if self.peek() == Some(b'\n') {
                self.next_byte();
            } else {
                break;
            }
        }
    }

    /// Read the raw message payload of `#warn` / `#error` to end of line
    /// (supporting `\` line continuations, without `[...]` string interpolation).
    fn read_directive_message(&mut self, first: u8) -> Token {
        let mut bytes = Vec::new();
        let mut next = Some(first);
        loop {
            let Some(byte) = next.take().or_else(|| self.next_byte()) else {
                break;
            };
            match byte {
                b'\n' => break,
                b'\r' => {
                    if self.peek() == Some(b'\n') {
                        self.next_byte();
                        break;
                    }
                }
                b'\\' => match self.peek() {
                    Some(b'\n') => {
                        self.next_byte();
                    }
                    Some(b'\r') => {
                        self.next_byte();
                        if self.peek() == Some(b'\n') {
                            self.next_byte();
                        }
                    }
                    _ => bytes.push(b'\\'),
                },
                other => bytes.push(other),
            }
        }
        Token::String(StrLit::Raw(from_utf8_or_latin1(bytes).into_boxed_str()))
    }

    /// Brackets in the file name of an `#include` are plain text, but have to be paired.
    fn read_bracketed_file_name(&mut self) -> Option<Token> {
        if self.directive != Directive::Include {
            return None;
        }
        let rem = self.remaining();
        let mut i = 0usize;
        let mut depth = 0usize;
        let mut saw_open_bracket = false;
        let mut joined = Vec::new();
        let mut segment = 0usize;
        let mut crossed_line = false;
        while i < rem.len() {
            match rem[i] {
                b'"' => {
                    if depth != 0 || !saw_open_bracket {
                        return None;
                    }
                    let tail = &rem[segment..i];
                    let text = if joined.is_empty() {
                        from_utf8_or_latin1_borrowed(tail).into_owned()
                    } else {
                        joined.extend_from_slice(tail);
                        from_utf8_or_latin1(joined)
                    };
                    let consumed = i + 1;
                    if crossed_line {
                        for _ in 0..consumed {
                            self.next_byte();
                        }
                    } else {
                        self.input.advance_on_line(consumed);
                    }
                    return Some(Token::String(StrLit::Cooked(text.into_boxed_str())));
                }
                b'\n' => return None,
                b'\\' => match rem.get(i + 1).copied() {
                    Some(byte @ (b'\r' | b'\n')) if depth == 0 => {
                        joined.extend_from_slice(&rem[segment..i]);
                        i += 2;
                        if byte == b'\r' && rem.get(i) == Some(&b'\n') {
                            i += 1;
                        }
                        while matches!(rem.get(i), Some(b' ' | b'\t' | b'\r')) {
                            i += 1;
                        }
                        segment = i;
                        crossed_line = true;
                    }
                    Some(b'\r' | b'\n') | None => return None,
                    Some(_) => i += 2,
                },
                b'[' => {
                    saw_open_bracket = true;
                    depth += 1;
                    i += 1;
                }
                b']' => {
                    depth = depth.saturating_sub(1);
                    i += 1;
                }
                _ => i += 1,
            }
        }
        None
    }

    fn read_cooked_string(
        &mut self,
        start: Location,
        end: StringEnd,
        closing_interpolation: bool,
    ) -> Token {
        // Escapes remain source text. Only a physical line continuation
        // requires joining noncontiguous pieces before decoding.
        let mut joined = Vec::new();
        let mut segment = self.input.offset;
        let mut opening_interpolation = false;
        let stop = loop {
            if !self.input.at_line_end {
                let rem = self.remaining();
                let mut n = 0usize;
                while n < rem.len() {
                    let b = rem[n];
                    if b == b'"' || b == b'[' || b == b'\\' || b == b'\n' {
                        break;
                    }
                    n += 1;
                }
                if n > 0 {
                    self.input.advance_on_line(n);
                }
            }
            let Some(byte) = self.next_byte() else {
                self.error(start, "unterminated string literal");
                break self.input.offset;
            };
            match byte {
                b'"' if matches!(end, StringEnd::Quote) => break self.input.offset - 1,
                b'"' if self.peek() == Some(b'}') => {
                    self.next_byte();
                    break self.input.offset - 2;
                }
                b'[' => {
                    self.interpolations.push(Interpolation { end, brackets: 1, parentheses: 0 });
                    opening_interpolation = true;
                    break self.input.offset - 1;
                }
                b'\\' => {
                    let escape = self.input.offset - 1;
                    if let Some(byte @ (b'\r' | b'\n')) = self.next_byte() {
                        joined.extend_from_slice(&self.input.inner[segment..escape]);
                        if byte == b'\r' && self.peek() == Some(b'\n') {
                            self.next_byte();
                        }
                        self.skip_line_continuation_layout();
                        segment = self.input.offset;
                    }
                }
                _ => {}
            }
        };
        let tail = &self.input.inner[segment..stop];
        let text = if joined.is_empty() {
            from_utf8_or_latin1_borrowed(tail).into_owned()
        } else {
            joined.extend_from_slice(tail);
            from_utf8_or_latin1(joined)
        };
        match (opening_interpolation, closing_interpolation) {
            (true, true) => Token::InterpStringPart(text),
            (true, false) => Token::InterpStringBegin(text),
            (false, true) => Token::InterpStringEnd(text),
            (false, false) => Token::String(StrLit::Cooked(text.into_boxed_str())),
        }
    }

    fn read_raw_contents(&mut self, start: Location, terminator: &[u8], complex: bool) -> StrLit {
        let mut bytes = Vec::new();
        let mut simple_newline_reported = false;
        loop {
            let Some(byte) = self.next_byte() else {
                self.error(start, "unterminated raw string");
                break;
            };
            bytes.push(byte);
            if bytes.ends_with(terminator) {
                bytes.truncate(bytes.len() - terminator.len());
                break;
            }
            if !complex && matches!(byte, b'\r' | b'\n') && !simple_newline_reported {
                self.error(start, "line break in simple raw string");
                simple_newline_reported = true;
            }
        }
        if complex {
            if bytes.starts_with(b"\r\n") {
                bytes.drain(..2);
            } else if matches!(bytes.first(), Some(b'\r' | b'\n')) {
                bytes.drain(..1);
            }
            if bytes.ends_with(b"\r\n") {
                bytes.truncate(bytes.len() - 2);
            } else if matches!(bytes.last(), Some(b'\r' | b'\n')) {
                bytes.pop();
            }
        }
        StrLit::Raw(from_utf8_or_latin1(bytes).into_boxed_str())
    }

    fn read_raw_string(&mut self, start: Location) -> Token {
        let string = match self.next_byte() {
            None | Some(b'\n' | b'\r') => {
                self.error(start, "unterminated raw string");
                StrLit::Raw(Box::default())
            }
            Some(b'(') => {
                let mut terminator = Vec::new();
                loop {
                    match self.next_byte() {
                        Some(b')') => break,
                        Some(byte) => terminator.push(byte),
                        None => {
                            self.error(start, "unterminated raw string terminator");
                            return Token::String(StrLit::Raw(Box::default()));
                        }
                    }
                }
                if terminator.is_empty() {
                    self.error(start, "empty raw string terminator");
                    StrLit::Raw(Box::default())
                } else {
                    self.read_raw_contents(start, &terminator, true)
                }
            }
            Some(b'{') if self.peek() == Some(b'"') => {
                self.next_byte();
                self.read_raw_contents(start, b"\"}", true)
            }
            Some(delimiter) => self.read_raw_contents(start, &[delimiter], false),
        };
        Token::String(string)
    }

    fn read_number(&mut self, start: Location, first: u8) -> Token {
        if first == b'0' {
            if !self.peek().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_') {
                return Token::Int(0);
            }
        } else if first.is_ascii_digit() {
            let mut val: u64 = (first - b'0') as u64;
            let rem = self.remaining();
            let mut len = 0usize;
            while len < rem.len() && rem[len].is_ascii_digit() {
                if val <= i32::MAX as u64 {
                    val = val * 10 + (rem[len] - b'0') as u64;
                }
                len += 1;
            }
            if val <= i32::MAX as u64
                && !matches!(rem.get(len), Some(b'.' | b'e' | b'E' | b'_' | b'#'))
            {
                self.input.advance_on_line(len);
                return Token::Int(val as i32);
            }
        }
        let begin = self.input.offset - 1;
        let mut separators = false;
        let mut radix = 10u32;
        let mut prefixed = false;
        let mut integer = first != b'.';

        if first == b'0' {
            radix = 8;
            let marker = self.peek();
            let selected = match marker {
                Some(b'x' | b'X') => Some(16),
                Some(b'b' | b'B') => Some(2),
                Some(b'o' | b'O') => Some(8),
                _ => None,
            };
            if let Some(selected) = selected {
                radix = selected;
                prefixed = true;
                self.next_byte();
            }
        }

        let mut exponent_marker = false;
        loop {
            let Some(byte) = self.peek() else { break };
            match byte {
                b'_' => {
                    separators = true;
                    self.next_byte();
                }
                b'.' if integer && radix != 16 && !prefixed => {
                    integer = false;
                    self.next_byte();
                }
                b'e' | b'E' if radix != 16 && !matches!(radix, 2) => {
                    integer = false;
                    exponent_marker = true;
                    self.next_byte();
                }
                b'+' | b'-' if exponent_marker => {
                    exponent_marker = false;
                    self.next_byte();
                }
                _ if byte.is_ascii_digit() || (radix == 16 && byte.is_ascii_hexdigit()) => {
                    exponent_marker = false;
                    self.next_byte();
                }
                _ => break,
            }
        }

        let raw = std::str::from_utf8(&self.input.inner[begin..self.input.offset]).expect("ASCII number");
        let stripped;
        let text = if separators {
            stripped = raw.replace('_', "");
            stripped.as_str()
        } else {
            raw
        };
        if matches!(text, "1" | "1.") && (self.remaining().starts_with(b"#INF") || self.remaining().starts_with(b"#IND")) {
            let infinity = self.remaining()[3] == b'F';
            for _ in 0..4 { self.next_byte(); }
            return Token::Float(if infinity { f32::INFINITY } else { f32::NAN });
        }
        if integer {
            let digits = if prefixed { &text[2..] } else { text };
            if radix == 16 && digits.len() > 8 {
                return long_hex(digits);
            }
            match i32::from_str_radix(digits, radix) {
                Ok(value) => Token::Int(value),
                Err(error) if radix == 10 => match text.parse::<f32>() {
                    Ok(value) => {
                        if value.to_string() != text {
                            DMError::new(start, format!("precision loss of integer constant: \"{text}\" to {value}"))
                                .set_severity(Severity::Warning)
                                .register(self.context);
                        }
                        Token::Float(value)
                    }
                    Err(_) => {
                        self.error(start, format!("bad base-{radix} integer \"{text}\": {error}"));
                        Token::Int(0)
                    }
                },
                Err(error) => match u32::from_str_radix(digits, radix) {
                    Ok(value) if radix == 16 => Token::Float(value as f32),
                    _ => {
                        self.error(start, format!("bad base-{radix} integer \"{text}\": {error}"));
                        Token::Int(0)
                    }
                },
            }
        } else {
            match text.parse::<f32>() {
                Ok(value) => Token::Float(value),
                Err(error) => {
                    self.error(start, format!("bad float \"{text}\": {error}"));
                    Token::Float(0.0)
                }
            }
        }
    }

    fn skip_block_comment(&mut self, start: Location, drop_doc_comments: bool) -> Option<LocatedToken> {
        let saved_directive = self.directive;
        let mut target = None;
        match self.peek() {
            Some(b'*') if !self.input.remaining().starts_with(b"*/") => {
                self.next_byte();
                target = Some(DocTarget::FollowingItem);
            }
            Some(b'!') => {
                self.next_byte();
                target = Some(DocTarget::EnclosingItem);
            }
            _ => {}
        }

        let mut depth = 1usize;
        let begin = self.input.offset;
        let end = loop {
            if !self.input.at_line_end {
                let rem = self.remaining();
                let mut n = 0usize;
                while n < rem.len() {
                    let b = rem[n];
                    if b == b'/' || b == b'*' || b == b'\n' {
                        break;
                    }
                    n += 1;
                }
                if n > 0 {
                    self.input.advance_on_line(n);
                }
            }
            if self.input.remaining().starts_with(b"/*") {
                self.next_byte();
                self.next_byte();
                depth += 1;
                continue;
            }
            if self.input.remaining().starts_with(b"*/") {
                self.next_byte();
                self.next_byte();
                depth -= 1;
                if depth == 0 {
                    break self.input.offset - 2;
                }
                continue;
            }
            match self.next_byte() {
                Some(_) => {}
                None => {
                    self.error(start, "unterminated block comment");
                    break self.input.offset;
                }
            }
        };

        self.directive = saved_directive;
        if drop_doc_comments {
            return None;
        }

        Some(LocatedToken::new(start, Token::DocComment(DocComment {
            kind: CommentKind::Block,
            target: target.unwrap_or(DocTarget::FollowingItem),
            text: from_utf8_or_latin1_borrowed(&self.input.inner[begin..end]).into(),
        })))
    }

    fn skip_line_comment(&mut self, drop_doc_comments: bool) -> Option<Token> {
        let mut target = None;
        match self.peek() {
            Some(b'/') => {
                self.next_byte();
                if !drop_doc_comments {
                    target = Some(DocTarget::FollowingItem);
                }
            }
            Some(b'!') => {
                self.next_byte();
                if !drop_doc_comments {
                    target = Some(DocTarget::EnclosingItem);
                }
            }
            _ => {}
        }

        if target.is_none() {
            let rem = self.remaining();
            let mut pos = 0usize;
            while pos < rem.len() {
                let b = rem[pos];
                if b == b'\n' || b == b'\r' || b == b'\\' {
                    break;
                }
                pos += 1;
            }
            if pos == rem.len()
                || rem[pos] == b'\n'
                || (rem[pos] == b'\r' && rem.get(pos + 1) == Some(&b'\n'))
            {
                self.input.advance_on_line(pos);
                return None;
            }
            self.input.advance_on_line(pos);
        }

        let mut bytes = Vec::new();
        let mut backslash = false;
        loop {
            match self.peek() {
                None => break,
                Some(b'\n') if !backslash => break,
                Some(b'\r') if !backslash && self.input.remaining().get(1) == Some(&b'\n') => break,
                Some(byte) => {
                    let location = self.location();
                    self.next_byte();
                    if byte == b'\r' {
                        continue;
                    }
                    if target.is_some() && byte != b'\n' {
                        bytes.push(byte);
                    }
                    if backslash {
                        if byte == b'\n' {
                            DMError::new(location, "backslash in line comment may be commenting out the following line")
                                .set_severity(Severity::Warning)
                                .register(self.context);
                        }
                        backslash = false;
                    } else if byte == b'\\' {
                        backslash = true;
                    }
                }
            }
        }

        target.map(|target| {
            Token::DocComment(DocComment {
                kind: CommentKind::Line,
                target,
                text: from_utf8_or_latin1(bytes).into_boxed_str(),
            })
        })
    }

    /// Advance over inactive source to the next line end or `#`.
    /// The text need not be valid DM, but quotes still hide comment openers.
    fn skip_inactive(&mut self) {
        while let Some(byte) = self.peek() {
            if matches!(byte, b'\n' | b'#') {
                return;
            }
            self.next_byte();
            let start = self.location();
            match (byte, self.peek()) {
                (b'/', Some(b'/')) => {
                    self.next_byte();
                    self.skip_line_comment(true);
                }
                (b'/', Some(b'*')) => {
                    self.next_byte();
                    self.skip_block_comment(start, true);
                }
                (b'"' | b'\'', _) => self.skip_inactive_quote(byte, true),
                (b'{', Some(b'"')) => {
                    self.next_byte();
                    self.skip_inactive_block(start, true);
                }
                (b'@', Some(b'{')) if self.remaining().starts_with(b"{\"") => {
                    self.next_byte();
                    self.next_byte();
                    self.skip_inactive_block(start, false);
                }
                (b'@', Some(b'(')) => {
                    self.next_byte();
                    self.skip_inactive_delim_raw();
                }
                (b'@', Some(delim)) if !matches!(delim, b'\r' | b'\n') => {
                    self.next_byte();
                    self.skip_inactive_quote(delim, false);
                }
                _ => {}
            }
        }
    }

    fn skip_inactive_delim_raw(&mut self) {
        let rem = self.remaining();
        let mut end = 0usize;
        while end < rem.len() && !matches!(rem[end], b')' | b'\r' | b'\n') {
            end += 1;
        }
        if end == 0 || rem.get(end) != Some(&b')') {
            return;
        }
        let delim = rem[..end].to_vec();
        self.input.advance_on_line(end + 1);
        let body_start = self.input.offset;
        while self.next_byte().is_some() {
            if self.input.inner[body_start..self.input.offset].ends_with(&delim) {
                return;
            }
        }
    }

    fn skip_inactive_quote(&mut self, quote: u8, escapes: bool) {
        while let Some(byte) = self.peek().filter(|&byte| byte != b'\n') {
            self.next_byte();
            if byte == quote {
                return;
            }
            if escapes && byte == b'\\' && self.peek().is_some_and(|byte| byte != b'\n') {
                self.next_byte();
            }
        }
    }

    fn skip_inactive_block(&mut self, start: Location, escapes: bool) {
        while let Some(byte) = self.next_byte() {
            if byte == b'"' && self.peek() == Some(b'}') {
                self.next_byte();
                return;
            }
            if escapes && byte == b'\\' {
                self.next_byte();
            }
        }
        self.error(start, "unterminated string literal");
    }

    pub(crate) fn next_token(&mut self, keep_midline_ws: bool, drop_doc_comments: bool) -> Option<LocatedToken> {
        use Punctuation as P;
        use Token as T;

        let mut continuation = false;
        let mut illegal_reported = false;
        if self.skipping && (self.directive == Directive::None || self.input.at_line_end) {
            self.skip_inactive();
        }
        loop {
            // Horizontal whitespace is significant to the indenter at line start
            // (and inside macro stringify / directives when keep_midline_ws is true).
            if !continuation && (keep_midline_ws || self.at_line_head || self.input.at_line_end) {
                if let Some(byte @ (b' ' | b'\t')) = self.peek() {
                    let location = self.location();
                    self.last_token_start = self.input.offset;
                    self.next_byte();
                    self.close_allowed = false;
                    return Some(LocatedToken::new(location, T::Punct(if byte == b'\t' { P::Tab } else { P::Space })));
                }
            }
            let was_continuation = continuation;
            let saved_directive = self.directive;
            self.skip_layout(continuation);
            continuation = false;
            self.last_token_start = self.input.offset;
            let Some(first) = self.next_byte() else {
                if self.final_newline {
                    return None;
                }
                self.final_newline = true;
                let mut location = self.location();
                if !self.interpolations.is_empty() {
                    self.error(location, "unterminated string interpolation");
                    self.interpolations.clear();
                }
                location.column = location.column.saturating_add(1);
                return Some(LocatedToken::new(location, T::Punct(P::Newline)));
            };
            if was_continuation && first != b'\n' {
                self.directive = saved_directive;
            }
            let location = self.location();
            let locate = |token| LocatedToken::new(location, token);

            if self.directive == Directive::Stringy {
                self.directive = Directive::None;
                return Some(locate(self.read_directive_message(first)));
            }

            if first.is_ascii_alphabetic() || first == b'_' {
                return Some(locate(self.read_identifier_token()));
            }

            if first.is_ascii_digit() || (first == b'.' && self.peek().is_some_and(|byte| byte.is_ascii_digit())) {
                if self.directive == Directive::DefineParamsStart {
                    self.directive = Directive::Ordinary;
                }
                self.close_allowed = false;
                return Some(locate(self.read_number(location, first)));
            }

            let punctuation = self.read_punctuation(first).map(|punctuation| match punctuation {
                P::Colon if self.peek_touches_next() => {
                    if self.close_allowed { P::CloseColon } else { P::LeadingColon }
                }
                P::Dot if self.peek_touches_next() => P::TightDot,
                other => other,
            });

            if self.directive == Directive::DefineParamsStart
                && !matches!(punctuation, Some(P::BlockComment | P::LineComment | P::LParen))
                && !(punctuation.is_none() && first == b'\\' && matches!(self.peek(), Some(b'\r' | b'\n')))
            {
                self.directive = Directive::Ordinary;
            }

            return match punctuation {
                Some(P::Hash) if matches!(self.directive, Directive::None | Directive::Condition) => {
                    self.directive = Directive::Hash;
                    Some(locate(T::Punct(P::Hash)))
                }
                Some(P::BlockComment) => match self.skip_block_comment(location, drop_doc_comments) {
                    Some(token) => Some(token),
                    None => continue,
                },
                Some(P::LineComment) => match self.skip_line_comment(drop_doc_comments) {
                    Some(comment) => Some(locate(comment)),
                    None => continue,
                },
                Some(P::SingleQuote) => Some(locate(self.read_resource(location))),
                Some(P::DoubleQuote) => Some(locate(match self.read_bracketed_file_name() {
                    Some(name) => name,
                    None => self.read_cooked_string(location, StringEnd::Quote, false),
                })),
                Some(P::BlockString) => Some(locate(self.read_cooked_string(location, StringEnd::Block, false))),
                Some(open @ (P::LBracket | P::SafeLBracket)) => {
                    if let Some(interpolation) = self.interpolations.last_mut() {
                        interpolation.brackets += 1;
                    }
                    Some(locate(T::Punct(open)))
                }
                Some(P::RBracket) => {
                    let resumes_string = self.interpolations.last().is_some_and(|interpolation| {
                        interpolation.brackets == 1 && interpolation.parentheses == 0
                    });
                    if resumes_string {
                        let end = self.interpolations.pop().unwrap().end;
                        return Some(locate(self.read_cooked_string(location, end, true)));
                    }
                    if let Some(interpolation) = self.interpolations.last_mut() {
                        interpolation.brackets = interpolation.brackets.saturating_sub(1);
                    }
                    self.close_allowed = true;
                    Some(locate(T::Punct(P::RBracket)))
                }
                Some(P::LParen) => {
                    if self.directive == Directive::DefineParamsStart {
                        self.directive = Directive::DefineParams;
                    }
                    if let Some(interpolation) = self.interpolations.last_mut() {
                        interpolation.parentheses += 1;
                    }
                    Some(locate(T::Punct(P::LParen)))
                }
                Some(P::RParen) => {
                    if self.directive == Directive::DefineParams {
                        self.directive = Directive::Ordinary;
                    }
                    if let Some(interpolation) = self.interpolations.last_mut() {
                        interpolation.parentheses = interpolation.parentheses.saturating_sub(1);
                    }
                    self.close_allowed = true;
                    Some(locate(T::Punct(P::RParen)))
                }
                Some(punctuation) => {
                    self.close_allowed = false;
                    Some(locate(T::Punct(punctuation)))
                }
                None => match first {
                    b'\\' if self.peek().is_some_and(|b| !matches!(b, b'\r' | b'\n')) => {
                        Some(locate(self.read_identifier_token()))
                    }
                    b'\\' => {
                        self.at_line_head = false;
                        continuation = matches!(self.peek(), Some(b'\r' | b'\n'));
                        continue;
                    }
                    b'@' => Some(locate(self.read_raw_string(location))),
                    _ => {
                        if !illegal_reported {
                            let mut message = format!("illegal byte 0x{first:x}");
                            if first.is_ascii_graphic() || first == b' ' {
                                use std::fmt::Write;
                                let _ = write!(message, " ({:?})", first as char);
                            }
                            self.error(location, message);
                            illegal_reported = true;
                        }
                        continue;
                    }
                },
            };
        }
    }
}

/// DreamMaker puts everything after the eighth digit into a separate wrapping 32-bit low word.
fn long_hex(digits: &str) -> Token {
    let (high, low) = digits.split_at(8);
    let low = &low[low.len().saturating_sub(8)..];
    let high = u32::from_str_radix(high, 16).unwrap();
    let low = u32::from_str_radix(low, 16).unwrap();
    match (high, low) {
        (0, low @ 0..=0x7FFF_FFFF) => Token::Int(low as i32),
        (high, low) => Token::Float((f64::from(high) * 4294967296.0 + f64::from(low)) as f32),
    }
}

/// Whether a backslash belongs to a name. Only `\` immediately before `\r`/`\n` continues the line.
fn starts_escape(rem: &[u8]) -> bool {
    rem.first() == Some(&b'\\') && rem.get(1).is_some_and(|&b| !matches!(b, b'\r' | b'\n'))
}

/// Map an unescaped word that contained backslashes to its BYOND operator/reserved token, if any.
pub(crate) fn escaped_operator(text: &str) -> Option<Punctuation> {
    use Punctuation as P;
    Some(match text {
        "!" => P::Not,
        "!=" => P::NotEq,
        "#" => P::EscapedHash,
        "%" => P::Mod,
        "%%" => P::FloatMod,
        "%%=" => P::FloatModAssign,
        "%=" => P::ModAssign,
        "&" => P::BitAnd,
        "&&" => P::And,
        "&&=" => P::AndAssign,
        "&=" => P::BitAndAssign,
        "*" => P::Mul,
        "**" => P::Pow,
        "*=" => P::MulAssign,
        "+" => P::Add,
        "++" => P::PlusPlus,
        "+=" => P::AddAssign,
        "-" => P::Sub,
        "--" => P::MinusMinus,
        "-=" => P::SubAssign,
        "." => P::Dot,
        "/" => P::Slash,
        "/=" => P::DivAssign,
        ":" => P::Colon,
        ":=" => P::AssignInto,
        "<" => P::Less,
        "<<" => P::LShift,
        "<<=" => P::LShiftAssign,
        "<=" => P::LessEq,
        "<=>" => P::LessOrGreater,
        "=" => P::Assign,
        "==" => P::Eq,
        ">" => P::Greater,
        ">=" => P::GreaterEq,
        ">>" => P::RShift,
        ">>=" => P::RShiftAssign,
        "?." => P::SafeDot,
        "?:" => P::SafeColon,
        "\\" => P::Backslash,
        "^" => P::BitXor,
        "^=" => P::BitXorAssign,
        "|" => P::BitOr,
        "|=" => P::BitOrAssign,
        "||" => P::Or,
        "||=" => P::OrAssign,
        "~" => P::BitNot,
        "~!" => P::NotEquiv,
        "~=" => P::Equiv,
        _ => return None,
    })
}

fn unescape_name(raw: &str) -> String {
    let mut chars = raw.chars();
    let mut name = String::with_capacity(raw.len());
    while let Some(c) = chars.next() {
        name.push(match c {
            '\\' => match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(escaped) => escaped,
                None => break,
            },
            c => c,
        });
    }
    name
}

impl Iterator for Lexer<'_> {
    type Item = LocatedToken;

    fn next(&mut self) -> Option<LocatedToken> {
        self.next_token(true, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_byte_dispatch_keeps_longest_operator_and_exact_cursor() {
        let ctx = Context::default();
        let file = ctx.register_file(Path::new("operators.dm"));
        for &(raw, expected) in PUNCTUATION_TABLE {
            let mut lexer = Lexer::new(&ctx, file, raw);
            let first = lexer.next_byte().unwrap();
            assert_eq!(lexer.read_punctuation(first), Some(expected));
            assert!(lexer.remaining().is_empty());
        }
    }

    #[test]
    fn source_slices_preserve_continuations_escapes_and_byte_columns() {
        let ctx = Context::default();
        let file = ctx.register_file(Path::new("slices.dm"));
        let input = b"abc_123+1_024 /*one /*nest*/ two*/ \"a\\[b\\\r\n  c\" 1.#INF 1#IND 0xA_B // ignored\nnext";
        let tokens: Vec<_> = Lexer::new(&ctx, file, &input[..])
            .filter(|t| !matches!(t.token, Token::Punct(Punctuation::Space | Punctuation::Newline)))
            .collect();
        assert_eq!(tokens[1].location.column, 8);
        assert_eq!(tokens[2].token, Token::Int(1024));
        assert!(matches!(&tokens[3].token, Token::DocComment(c) if &*c.text == "one /*nest*/ two"));
        assert!(matches!(&tokens[4].token, Token::String(s) if s.as_str() == r"a\[bc"));
        assert_eq!(tokens[5].token, Token::Float(f32::INFINITY));
        assert!(matches!(tokens[6].token, Token::Float(n) if n.is_nan()));
        assert_eq!(tokens[7].token, Token::Int(171));
        assert_eq!((tokens[8].location.line, tokens[8].location.column), (3, 1));
        assert!(ctx.errors().is_empty());
    }

    #[test]
    fn empty_block_comment_ends_at_its_own_closer() {
        let ctx = Context::default();
        let file = ctx.register_file(Path::new("comments.dm"));
        let texts: Vec<_> = Lexer::new(&ctx, file, &b"1/**/2/***/3/****/4/*!*/5/*a/**/b*/6"[..])
            .map(|t| match t.token {
                Token::DocComment(c) => c.text.to_string(),
                token => token.to_string(),
            })
            .collect();
        assert_eq!(texts, ["1", "", "2", "", "3", "*", "4", "", "5", "a/**/b", "6", "\n"]);
        assert!(ctx.errors().is_empty());
    }

    #[test]
    fn hex_literals_above_the_signed_range_are_floats() {
        let ctx = Context::default();
        let file = ctx.register_file(Path::new("radix.dm"));
        let tokens: Vec<_> = Lexer::new(&ctx, file, &b"0x7FFFFFFF 0x80000000 0xFFFF_FFFF 0x00000000FF"[..])
            .map(|t| t.token)
            .filter(|t| !matches!(t, Token::Punct(_)))
            .collect();
        assert_eq!(tokens, [
            Token::Int(i32::MAX), Token::Float(2147483648.0), Token::Float(4294967296.0),
            Token::Int(255),
        ]);
        assert!(ctx.errors().is_empty());
        let long = Lexer::new(&ctx, file, &b"0x123456789"[..]).next().unwrap();
        assert_eq!(long.token, Token::Float(1311768499227459584.0));
        // >16-digit low words wrap mod 2^32 and combine in f64 before rounding to f32.
        let extra: Vec<_> = Lexer::new(
            &ctx,
            file,
            &b"0x00000000100000000 0x00000000123456789 0x00000001100000000 0x00000001123456789 0x00000000FFFFFFFF00000005 0x01000001FFFFFFFF 0x0100000100000008 0x0100000100000009"[..],
        )
        .map(|t| t.token)
        .filter(|t| !matches!(t, Token::Punct(_)))
        .collect();
        assert_eq!(extra, [
            Token::Int(0),
            Token::Int(0x2345_6789),
            Token::Float(4294967296.0),
            Token::Float(4886718464.0),
            Token::Int(5),
            Token::Float(72057602627862528.0),
            Token::Float(72057594037927936.0),
            Token::Float(72057602627862528.0),
        ]);
        assert!(ctx.errors().is_empty());
        Lexer::new(&ctx, file, &b"020000000000"[..]).for_each(drop);
        assert_eq!(ctx.errors().len(), 1);
    }
}
