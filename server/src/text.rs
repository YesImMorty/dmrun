//! Rich text: the core idea of the prototype.
//!
//! BYOND flattens `"[user] hits [target]!"` into a byte string the moment it is
//! evaluated, so a localization layer can only guess the sentence back from the
//! output (reverse lookup, template matching, literal AC...). Here an
//! interpolated string keeps its *template* and its *arguments* until the moment
//! it is shown to a client. Anything that inspects the text (==, length,
//! findtext, assoc keys, switch) sees the canonical English rendering, so DM
//! semantics are unchanged; only output is rendered per client locale.

use std::cell::{Cell, OnceCell, RefCell};
use std::fmt;
use std::hash::{BuildHasher, Hash, Hasher};
use std::rc::{Rc, Weak};

use dm::bits;

use crate::i18n::Catalog;

/// Fixed seed so cached text hashes can skip byte scans and equality checks
/// across `Text`, `HashedText`, and `Key::Text`.
const TEXT_HASH_STATE: foldhash::fast::FixedState = foldhash::fast::FixedState::with_seed(0x9e37_79b9_7f4a_7c15);

#[inline]
fn compute_hash(s: &str) -> u64 {
    let h = TEXT_HASH_STATE.hash_one(s.as_bytes());
    if h == 0 { 1 } else { h }
}

/// An immutable string with a precomputed `u64` hash for fast associative key
/// hashing and mismatch rejection.
#[derive(Clone, Debug)]
pub struct HashedText {
    pub text: Rc<str>,
    pub hash: u64,
}

impl HashedText {
    #[inline]
    pub fn from_rc(text: Rc<str>, hash: u64) -> Self {
        Self { text, hash }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl PartialEq for HashedText {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && (Rc::ptr_eq(&self.text, &other.text) || self.as_str() == other.as_str())
    }
}

impl Eq for HashedText {}

impl Hash for HashedText {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

/// Marker chars standing in for BYOND's `\improper` / `\proper` name bytes.
pub const IMPROPER: char = '\u{E001}';
pub const PROPER: char = '\u{E002}';

// DM text drops NUL. Use it internally for the raw 0xff formatting prefix,
// so the prefix occupies one byte and one character for native indexing.
pub(crate) const LEGACY_ESCAPE: char = '\0';

/// BYOND's native text operations case-map one code point at a time.
pub(crate) fn simple_uppercase(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_uppercase();
    }
    let mut mapped = c.to_uppercase();
    let first = mapped.next().unwrap_or(c);
    if mapped.next().is_none() { first } else { c }
}

pub(crate) fn simple_lowercase(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    if c.is_uppercase() { c.to_lowercase().next().unwrap_or(c) } else { c }
}

#[derive(Clone)]
pub struct Text(Rc<Node>);

const SHORT_INTERN_LIMIT: usize = 64;
const SHORT_INTERN_INIT_PRUNE: usize = 65_536;
const SHORT_INTERN_HARD_CAP: usize = 262_144;
// Above this many parts, repeated concatenation would copy the whole list.
const CONCAT_PART_LIMIT: usize = 64;

struct ShortIntern {
    map: crate::fast::HashMap<Rc<str>, Weak<Node>>,
    next_prune: usize,
    full_misses: usize,
}

impl Default for ShortIntern {
    fn default() -> Self {
        Self {
            map: Default::default(),
            next_prune: SHORT_INTERN_INIT_PRUNE,
            full_misses: 0,
        }
    }
}

impl ShortIntern {
    #[inline]
    fn get_or_insert(&mut self, s: &str, existing_rc: Option<&Rc<str>>) -> Option<Text> {
        if let Some(slot) = self.map.get_mut(s) {
            if let Some(node) = slot.upgrade() {
                return Some(Text(node));
            }
            let rc = existing_rc.cloned().unwrap_or_else(|| Rc::from(s));
            let node = Rc::new(Node::Plain { text: rc, hash: Cell::new(0), markers: Cell::new(u32::MAX) });
            *slot = Rc::downgrade(&node);
            return Some(Text(node));
        }
        if self.map.len() >= self.next_prune
            || (self.map.len() >= SHORT_INTERN_HARD_CAP && self.full_misses >= SHORT_INTERN_INIT_PRUNE)
        {
            self.map.retain(|_, w| w.strong_count() > 0);
            self.full_misses = 0;
            self.next_prune = (self.map.len().saturating_mul(3) / 2).max(SHORT_INTERN_INIT_PRUNE);
        }
        if self.map.len() >= SHORT_INTERN_HARD_CAP {
            self.full_misses += 1;
            return None;
        }
        let rc = existing_rc.cloned().unwrap_or_else(|| Rc::from(s));
        let node = Rc::new(Node::Plain { text: rc.clone(), hash: Cell::new(0), markers: Cell::new(u32::MAX) });
        self.map.insert(rc, Rc::downgrade(&node));
        Some(Text(node))
    }
}

enum Node {
    // A name marker takes three UTF-8 bytes here and two bytes in DM.
    // Cache its count in the enum's spare space for repeated byte indexing.
    Plain { text: Rc<str>, hash: Cell<u64>, markers: Cell<u32> },
    Rich(Box<RichNode>, Cell<u32>),
}

enum RichNode {
    Interp { tpl: Rc<Template>, args: Vec<Arg>, flat: OnceCell<Rc<str>>, hash: Cell<u64> },
    Concat { parts: Vec<Text>, flat: OnceCell<Rc<str>>, hash: Cell<u64> },
    /// A list joined for display; each locale chooses its own separators.
    List { items: Vec<Arg>, or: bool, flat: OnceCell<Rc<str>>, hash: Cell<u64> },
}

const _: () = assert!(std::mem::size_of::<Node>() <= 32);

thread_local! {
    static EMPTY_NODE: Rc<Node> = Rc::new(Node::Plain { text: Rc::from(""), hash: Cell::new(0), markers: Cell::new(0) });
    static SHORT_PLAIN_INTERN: RefCell<ShortIntern> = Default::default();
}

/// Drop the current thread's short-string interning table on round swap so
/// dead `Rc<str>` keys do not stay pinned on idle/reused world threads.
pub(crate) fn reset_round() {
    SHORT_PLAIN_INTERN.with_borrow_mut(|intern| *intern = ShortIntern::default());
}

/// Heap-backed text shared between value roots, associative keys and caches.
/// Inspect cached strings without materializing any lazy English rendering.
#[derive(Default)]
pub(crate) struct TextHeap {
    seen: crate::fast::HashSet<usize>,
    pending: Vec<Text>,
    pub(crate) nodes: usize,
    pub(crate) strings: usize,
    pub(crate) templates: usize,
    pub(crate) bytes: usize,
}

impl TextHeap {
    const RC_HEADER: usize = std::mem::size_of::<[usize; 2]>();

    pub(crate) fn string(&mut self, text: &Rc<str>) {
        if self.seen.insert(Rc::as_ptr(text).cast::<u8>() as usize) {
            self.strings += 1;
            self.bytes += Self::RC_HEADER + text.len();
        }
    }

    pub(crate) fn template(&mut self, tpl: &Rc<Template>) {
        use std::mem::size_of;

        if self.seen.insert(Rc::as_ptr(tpl) as usize) {
            self.templates += 1;
            self.bytes += Self::RC_HEADER + size_of::<Template>() + tpl.segs.capacity() * size_of::<Seg>();
            self.string(&tpl.key);
            for seg in &tpl.segs {
                if let Seg::Lit(s) = seg {
                    self.bytes += s.capacity();
                }
            }
        }
    }

    pub(crate) fn text(&mut self, root: &Text) {
        self.node(root);
        while let Some(text) = self.pending.pop() {
            self.node(&text);
        }
    }

    fn node(&mut self, text: &Text) {
        use std::mem::size_of;

        if !self.seen.insert(Rc::as_ptr(&text.0) as usize) {
            return;
        }
        self.nodes += 1;
        self.bytes += Self::RC_HEADER + size_of::<Node>();
        let rich = match &*text.0 {
            Node::Plain { text, .. } => {
                self.string(text);
                return;
            }
            Node::Rich(rich, _) => rich,
        };
        self.bytes += size_of::<RichNode>();
        let flat = match &**rich {
            RichNode::Interp { tpl, args, flat, .. } => {
                self.template(tpl);
                self.args(args);
                flat
            }
            RichNode::Concat { parts, flat, .. } => {
                self.bytes += parts.capacity() * size_of::<Text>();
                self.pending.extend(parts.iter().cloned());
                flat
            }
            RichNode::List { items, flat, .. } => {
                self.args(items);
                flat
            }
        };
        if let Some(flat) = flat.get() {
            self.string(flat);
        }
    }

    fn args(&mut self, args: &Vec<Arg>) {
        self.bytes += args.capacity() * std::mem::size_of::<Arg>();
        for arg in args {
            if let Arg::Gendered(gendered) = arg {
                self.bytes += std::mem::size_of::<GenderedArg>();
                self.string(&gendered.gender);
            }
            match arg.shown() {
                Arg::Text(text) => self.pending.push(text.clone()),
                Arg::Atom(atom) => {
                    self.bytes += std::mem::size_of::<AtomSnap>();
                    for field in [&atom.name, &atom.initial_name, &atom.gender] {
                        self.string(field);
                    }
                }
                Arg::Datum(name, reference) => {
                    self.string(name);
                    self.string(reference);
                }
                Arg::NamedDatum(name, reference) => {
                    self.pending.push(name.clone());
                    self.string(reference);
                }
                Arg::Null(reference) => self.string(reference),
                Arg::Num(_) | Arg::Gendered(_) => {}
            }
        }
    }

    pub(crate) fn short_interner(&mut self) -> usize {
        SHORT_PLAIN_INTERN.with_borrow(|intern| {
            for (text, node) in &intern.map {
                self.string(text);
                if let Some(node) = node.upgrade() {
                    self.text(&Text(node));
                } else {
                    // The weak reference still retains the allocation.
                    self.bytes += Self::RC_HEADER + std::mem::size_of::<Node>();
                }
            }
            intern.map.capacity() * (std::mem::size_of::<(Rc<str>, Weak<Node>)>() + 1)
        })
    }
}

/// A compiled interpolated string literal. `key` is the catalog key: escapes
/// processed, text macros kept as `\the`, embedded expressions as `{0}`.
pub struct Template {
    pub key: Rc<str>,
    pub segs: Vec<Seg>,
    icon_args: Vec<usize>,
    textless_args: Vec<usize>,
    uses_gender: bool,
}

impl Template {
    pub fn new<'a>(lead: &str, tails: impl Iterator<Item = &'a str>) -> Self {
        let mut segs = Vec::new();
        let mut key = String::new();
        parse_literal(lead, &mut segs, &mut key);
        for (i, tail) in tails.enumerate() {
            segs.push(Seg::Arg(i));
            key.push_str(&format!("{{{i}}}"));
            parse_literal(tail, &mut segs, &mut key);
        }
        let mut icon_args = Vec::new();
        let mut textless_args = Vec::new();
        let mut pending = PendingMacros::default();
        for (i, seg) in segs.iter().enumerate() {
            match seg {
                Seg::Macro(m) => pending.push(*m),
                Seg::Arg(a) => {
                    if matches!(segs.get(i + 1), Some(Seg::Macro(Macro::Th))) {
                        let _ = pending.take();
                        textless_args.push(*a);
                        continue;
                    }
                    match pending.take() {
                        Some(Macro::Icon) => icon_args.push(*a),
                        Some(Macro::Ref | Macro::Roman { .. }) => textless_args.push(*a),
                        _ => {}
                    }
                }
                Seg::Lit(_) => {}
            }
        }
        let uses_gender = segs.iter().any(|seg| matches!(seg, Seg::Macro(m) if m.uses_gender()));
        Self { key: key.into(), segs, icon_args, textless_args, uses_gender }
    }

    pub fn is_icon_arg(&self, index: usize) -> bool {
        self.icon_args.binary_search(&index).is_ok()
    }

    /// False under `\ref`, `\roman`, `\th` and `\icon`, those never ask an object for its `operator""`
    pub fn shows_text(&self, index: usize) -> bool {
        self.textless_args.binary_search(&index).is_err() && !self.is_icon_arg(index)
    }

    pub fn uses_gender(&self) -> bool {
        self.uses_gender
    }
}

/// Prefix macros waiting for upcoming embedded arguments.
/// BYOND resolves competing prefixes in a fixed priority order (article > `\ref` >
/// `\icon` > `\roman` > `\Roman`) and keeps unconsumed lower-priority prefixes
/// queued for subsequent arguments.
#[derive(Default)]
struct PendingMacros {
    article: Option<Macro>,
    refs: usize,
    icons: usize,
    roman_lower: usize,
    roman_upper: usize,
}

impl PendingMacros {
    fn push(&mut self, m: Macro) {
        match m {
            Macro::The { .. } | Macro::A { .. } => self.article = Some(m),
            Macro::Ref => self.refs += 1,
            Macro::Icon => self.icons += 1,
            Macro::Roman { cap: false } => self.roman_lower += 1,
            Macro::Roman { cap: true } => self.roman_upper += 1,
            _ => {}
        }
    }

    fn take(&mut self) -> Option<Macro> {
        if let Some(m) = self.article.take() {
            return Some(m);
        }
        if self.refs > 0 {
            self.refs -= 1;
            return Some(Macro::Ref);
        }
        if self.icons > 0 {
            self.icons -= 1;
            return Some(Macro::Icon);
        }
        if self.roman_lower > 0 {
            self.roman_lower -= 1;
            return Some(Macro::Roman { cap: false });
        }
        if self.roman_upper > 0 {
            self.roman_upper -= 1;
            return Some(Macro::Roman { cap: true });
        }
        None
    }
}

pub enum Seg {
    Lit(String),
    Arg(usize),
    Macro(Macro),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Macro {
    The { cap: bool },
    A { cap: bool },
    S,
    He { cap: bool },
    His { cap: bool },
    Him,
    Himself,
    Hers { cap: bool },
    /// `\ref[x]`: a unique id for the following value (resolved by the VM).
    Ref,
    Icon,
    /// `[n]\th`: the ordinal suffix of the preceding number (1st, 2nd, 11th).
    Th,
    /// `\roman[n]`, `\Roman[n]`: the following number in roman numerals.
    Roman { cap: bool },
}

impl Macro {
    fn is_article(self) -> bool {
        matches!(self, Macro::The { .. } | Macro::A { .. })
    }

    fn is_pronoun(self) -> bool {
        matches!(self, Macro::He { .. } | Macro::His { .. } | Macro::Him | Macro::Himself | Macro::Hers { .. })
    }

    fn uses_gender(self) -> bool {
        self.is_pronoun() || matches!(self, Macro::A { .. })
    }
}

#[derive(Clone)]
pub enum Arg {
    Text(Text),
    Num(f32),
    Atom(Box<AtomSnap>),
    /// A non-atom object: shown as its type path, `\ref` gives its id.
    Datum(Rc<str>, Rc<str>),
    /// A non-atom `/datum` with a text `name` var: behaves like text for
    /// interpolation and explicit articles, while `\ref` gives its datum id.
    NamedDatum(Text, Rc<str>),
    /// Null or deleted reference: prints nothing, `\ref` gives its id, and
    /// clears the pronoun referent after an article.
    Null(Rc<str>),
    /// A non-atom object carrying the gender its pronouns and indefinite articles take.
    Gendered(Box<GenderedArg>),
}

const _: () = assert!(std::mem::size_of::<Arg>() <= 40);

impl Arg {
    /// The argument as it is printed.
    fn shown(&self) -> &Arg {
        match self {
            Arg::Gendered(gendered) => &gendered.arg,
            _ => self,
        }
    }
}

#[derive(Clone)]
pub struct GenderedArg {
    pub arg: Arg,
    pub gender: Rc<str>,
}

/// What an embedded atom looked like when the string was built (BYOND also
/// captures the name at that point).
#[derive(Clone)]
pub struct AtomSnap {
    pub type_path: &'static str,
    pub name: Rc<str>,
    pub initial_name: Rc<str>,
    pub gender: Rc<str>,
    /// `\ref` form, `[0x...]`.
    pub id: crate::value::ObjId,
}

impl Text {
    /// BYOND 516.1689 falls back to Latin-1 for the entire result, including
    /// valid UTF-8 on either side of a broken sequence or a formatting pair.
    fn from_legacy_bytes(bytes: &[u8]) -> Self {
        let mut out = String::with_capacity(bytes.len());
        for (i, &byte) in bytes.iter().enumerate() {
            // In fallback mode each 0xff is tested separately. The second
            // byte of 0xff 0xff can itself begin another formatting pair.
            if byte == 0xff && matches!(bytes.get(i + 1), None | Some(1..=45 | 0xff)) {
                out.push(LEGACY_ESCAPE);
            } else {
                out.push(char::from(byte));
            }
        }
        Self::plain(&out)
    }

    /// Validate each regex capture or completed replacement as one string.
    /// A backreference may reassemble bytes split by a byte-indexed match.
    pub(crate) fn from_dm_bytes(bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => Self::plain(text),
            Err(_) => Self::from_legacy_bytes(bytes),
        }
    }

    pub(crate) fn from_encoded_bytes(bytes: &[u8]) -> Self {
        let mut i = match std::str::from_utf8(bytes) {
            Ok(text) => return Self::plain(text),
            Err(error) => error.valid_up_to(),
        };
        if bytes[i] != 0xff {
            return Self::from_legacy_bytes(bytes);
        }
        // URL and HTML decoding can introduce raw formatting pairs. Translate
        // complete pairs before validating UTF-8, keeping the original bytes
        // for fallback. A trailing unpaired 0xff also triggers fallback.
        let mut translated = bytes.to_vec();
        while i < bytes.len() {
            if bytes[i] != 0xff {
                i += 1;
                continue;
            }
            match bytes.get(i + 1) {
                Some(1..=45) => {}
                Some(0xff) => translated[i + 1] = LEGACY_ESCAPE as u8,
                _ => return Self::from_legacy_bytes(bytes),
            }
            translated[i] = LEGACY_ESCAPE as u8;
            i += 2;
        }
        match std::str::from_utf8(&translated) {
            Ok(text) => Self::plain(text),
            Err(_) => Self::from_legacy_bytes(bytes),
        }
    }

    pub fn plain(s: &str) -> Text {
        if s.is_empty() {
            return EMPTY_NODE.with(|n| Text(n.clone()));
        }
        if s.len() <= SHORT_INTERN_LIMIT {
            if let Some(hit) = SHORT_PLAIN_INTERN.with(|cell| {
                cell.try_borrow_mut().ok().and_then(|mut st| st.get_or_insert(s, None))
            }) {
                return hit;
            }
        }
        Text(Rc::new(Node::Plain { text: s.into(), hash: Cell::new(0), markers: Cell::new(u32::MAX) }))
    }

    pub fn plain_rc(text: Rc<str>) -> Text {
        if text.is_empty() {
            return EMPTY_NODE.with(|n| Text(n.clone()));
        }
        if text.len() <= SHORT_INTERN_LIMIT {
            if let Some(hit) = SHORT_PLAIN_INTERN.with(|cell| {
                cell.try_borrow_mut().ok().and_then(|mut st| st.get_or_insert(&text, Some(&text)))
            }) {
                return hit;
            }
        }
        Text(Rc::new(Node::Plain { text, hash: Cell::new(0), markers: Cell::new(u32::MAX) }))
    }

    #[inline]
    pub fn flat_ptr_eq(&self, other: &Rc<str>) -> bool {
        match &*self.0 {
            Node::Plain { text, .. } => Rc::ptr_eq(text, other),
            Node::Rich(rich, _) => match &**rich {
                RichNode::Interp { flat, .. } | RichNode::Concat { flat, .. } | RichNode::List { flat, .. } => {
                    flat.get().is_some_and(|f| Rc::ptr_eq(f, other))
                }
            },
        }
    }

    pub(crate) fn flattened(&self) -> Self {
        if self.is_rich() { Self::plain_rc(self.flat()) } else { self.clone() }
    }

    pub fn is_short_plain(&self) -> bool {
        matches!(&*self.0, Node::Plain { text, .. } if text.len() <= 64)
    }

    pub fn same_node(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn interp(tpl: Rc<Template>, args: Vec<Arg>) -> Text {
        Text(Rc::new(Node::Rich(Box::new(RichNode::Interp { tpl, args, flat: OnceCell::new(), hash: Cell::new(0) }), Cell::new(u32::MAX))))
    }

    pub fn concat(a: &Text, b: &Text) -> Text {
        let mut parts = Vec::new();
        for t in [a, b] {
            Self::append_concat_part(&mut parts, t.clone());
        }
        if parts.len() > CONCAT_PART_LIMIT {
            parts = Self::compact(parts);
        }
        Self::from_parts(parts)
    }

    /// Assemble one concatenation while preserving localized fragments.
    pub fn join(items: impl ExactSizeIterator<Item = Text>, separator: &Text) -> Text {
        let mut items = items;
        let count = items.len();
        let Some(first) = items.next() else { return Self::plain("") };
        if count == 1 {
            return first;
        }
        let empty_separator = matches!(&*separator.0, Node::Plain { text, .. } if text.is_empty());
        let mut parts = Vec::with_capacity(if empty_separator { count } else { count + count - 1 });
        Self::append_concat_part(&mut parts, first);
        for item in items {
            if !empty_separator {
                Self::append_concat_part(&mut parts, separator.clone());
            }
            Self::append_concat_part(&mut parts, item);
        }
        Self::from_parts(parts)
    }

    fn append_concat_part(parts: &mut Vec<Text>, text: Text) {
        match &*text.0 {
            // A long concatenation is kept as one part rather than copied.
            Node::Rich(rich, _) => match &**rich {
                RichNode::Concat { parts: inner, .. } if inner.len() <= CONCAT_PART_LIMIT => parts.extend(inner.iter().cloned()),
                _ => parts.push(text),
            },
            Node::Plain { text: s, .. } if s.is_empty() => {}
            _ => parts.push(text),
        }
    }

    fn from_parts(parts: Vec<Text>) -> Text {
        Text(Rc::new(Node::Rich(Box::new(RichNode::Concat { parts, flat: OnceCell::new(), hash: Cell::new(0) }), Cell::new(u32::MAX))))
    }

    /// Merge runs of plain parts into one string; rich parts stay as they are.
    fn compact(parts: Vec<Text>) -> Vec<Text> {
        let mut out: Vec<Text> = Vec::new();
        let mut run = String::new();
        for p in parts {
            match &*p.0 {
                Node::Plain { text: s, .. } => run.push_str(s),
                Node::Rich(rich, _) if matches!(&**rich, RichNode::Concat { parts: inner, .. } if inner.iter().all(|x| matches!(&*x.0, Node::Plain { .. }))) => {
                    run.push_str(p.as_str())
                }
                _ => {
                    if !run.is_empty() {
                        out.push(Text::plain(&std::mem::take(&mut run)));
                    }
                    out.push(p);
                }
            }
        }
        if !run.is_empty() {
            out.push(Text::plain(&run));
        }
        out
    }

    pub fn list(items: Vec<Arg>, or: bool) -> Text {
        Text(Rc::new(Node::Rich(Box::new(RichNode::List { items, or, flat: OnceCell::new(), hash: Cell::new(0) }), Cell::new(u32::MAX))))
    }

    pub fn is_rich(&self) -> bool {
        !matches!(&*self.0, Node::Plain { .. })
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        match &*self.0 {
            Node::Plain { text, .. } => text.is_empty(),
            _ => self.as_str().is_empty(),
        }
    }

    fn flat_concat(parts: &[Text]) -> Rc<str> {
        let mut out = String::new();
        for p in parts {
            out.push_str(p.as_str());
        }
        out.into()
    }

    fn flat_list(items: &[Arg], or: bool) -> Rc<str> {
        // Same output as tg's english_list() with default arguments.
        let mut out = String::new();
        if items.is_empty() {
            return "nothing".into();
        }
        for (i, item) in items.iter().enumerate() {
            if i != 0 {
                out.push_str(if i + 1 == items.len() {
                    if or { " or " } else { " and " }
                } else {
                    ", "
                });
            }
            match item.shown() {
                Arg::Atom(s) => out.push_str(&article_name(s, None, false)),
                Arg::Text(t) => out.push_str(t.as_str()),
                Arg::NamedDatum(t, _) => t.append_interpolated(&mut out),
                Arg::Num(n) => out.push_str(&fmt_num(*n)),
                Arg::Datum(r, _) => out.push_str(r),
                Arg::Null(_) | Arg::Gendered(_) => {}
            }
        }
        out.into()
    }

    /// Borrow the canonical English string without cloning `Rc<str>`.
    #[inline]
    pub fn as_str(&self) -> &str {
        match &*self.0 {
            Node::Plain { text, .. } => text,
            Node::Rich(rich, _) => match &**rich {
                RichNode::Interp { tpl, args, flat, .. } => flat.get_or_init(|| render_template_en(tpl, args).into()),
                RichNode::Concat { parts, flat, .. } => flat.get_or_init(|| Self::flat_concat(parts)),
                RichNode::List { items, or, flat, .. } => flat.get_or_init(|| Self::flat_list(items, *or)),
            },
        }
    }

    #[inline]
    fn marker_count(&self, s: &str) -> usize {
        let cached = match &*self.0 {
            Node::Plain { markers, .. } | Node::Rich(_, markers) => markers,
        };
        let n = cached.get();
        if n != u32::MAX { return n as usize; }
        // Both private-use code points start with 0xee.
        let n = if s.as_bytes().contains(&0xee) { s.matches([PROPER, IMPROPER]).count() } else { 0 };
        cached.set(u32::try_from(n).unwrap_or(u32::MAX));
        n
    }

    #[inline]
    pub(crate) fn dm_byte_len(&self) -> usize {
        let s = self.as_str();
        s.len() - self.marker_count(s)
    }

    /// Match raw name controls from a savefile or DM string literal. Keep
    /// the private-use representation available for articles and translation.
    pub(crate) fn indexed_text(&self) -> std::borrow::Cow<'_, str> {
        let s = self.as_str();
        let count = self.marker_count(s);
        if count == 0 { return std::borrow::Cow::Borrowed(s); }
        let mut out = String::with_capacity(s.len() - count);
        for ch in s.chars() {
            match ch {
                PROPER => out.push_str("\0\x15"),
                IMPROPER => out.push_str("\0\x16"),
                _ => out.push(ch),
            }
        }
        std::borrow::Cow::Owned(out)
    }

    /// Name controls survive concatenation but are consumed by interpolation.
    fn append_interpolated(&self, out: &mut String) {
        let s = self.as_str();
        if self.marker_count(s) == 0 {
            out.push_str(s);
        } else {
            out.extend(s.chars().filter(|&c| !matches!(c, PROPER | IMPROPER)));
        }
    }

    /// The canonical English string: what DM code observes.
    pub fn flat(&self) -> Rc<str> {
        match &*self.0 {
            Node::Plain { text, .. } => text.clone(),
            Node::Rich(rich, _) => match &**rich {
                RichNode::Interp { tpl, args, flat, .. } => flat.get_or_init(|| render_template_en(tpl, args).into()).clone(),
                RichNode::Concat { parts, flat, .. } => flat.get_or_init(|| Self::flat_concat(parts)).clone(),
                RichNode::List { items, or, flat, .. } => flat.get_or_init(|| Self::flat_list(items, *or)).clone(),
            },
        }
    }

    #[inline]
    fn cached_hash(&self) -> u64 {
        match &*self.0 {
            Node::Plain { hash, .. } => hash.get(),
            Node::Rich(rich, _) => match &**rich {
                RichNode::Interp { hash, .. }
                | RichNode::Concat { hash, .. }
                | RichNode::List { hash, .. } => hash.get(),
            },
        }
    }

    /// Return the lazily cached `u64` hash of this text without cloning `Rc<str>`.
    #[inline]
    pub fn hash_u64(&self) -> u64 {
        let cell = match &*self.0 {
            Node::Plain { hash, .. } => hash,
            Node::Rich(rich, _) => match &**rich {
                RichNode::Interp { hash, .. }
                | RichNode::Concat { hash, .. }
                | RichNode::List { hash, .. } => hash,
            },
        };
        let h = cell.get();
        if h != 0 {
            return h;
        }
        self.compute_and_cache_hash(cell)
    }

    #[cold]
    fn compute_and_cache_hash(&self, cell: &Cell<u64>) -> u64 {
        let h = compute_hash(self.as_str());
        cell.set(h);
        h
    }

    /// Return the flattened string together with its lazily cached hash.
    #[inline]
    pub fn flat_hashed(&self) -> HashedText {
        let (text, cell) = match &*self.0 {
            Node::Plain { text, hash, .. } => (text.clone(), hash),
            Node::Rich(rich, _) => match &**rich {
                RichNode::Interp { tpl, args, flat, hash } => {
                    (flat.get_or_init(|| render_template_en(tpl, args).into()).clone(), hash)
                }
                RichNode::Concat { parts, flat, hash } => (flat.get_or_init(|| Self::flat_concat(parts)).clone(), hash),
                RichNode::List { items, or, flat, hash } => (flat.get_or_init(|| Self::flat_list(items, *or)).clone(), hash),
            },
        };
        let mut h = cell.get();
        if h == 0 {
            h = compute_hash(&text);
            cell.set(h);
        }
        HashedText::from_rc(text, h)
    }

    /// DM text equality (`==`), using node/pointer/cached-hash fast paths.
    #[inline]
    pub fn dm_eq(&self, other: &Text) -> bool {
        if Rc::ptr_eq(&self.0, &other.0) {
            return true;
        }
        if let (Node::Plain { text: a, hash: ha, .. }, Node::Plain { text: b, hash: hb, .. }) =
            (&*self.0, &*other.0)
        {
            if a.len() != b.len() {
                return false;
            }
            if Rc::ptr_eq(a, b) {
                return true;
            }
            let ha = ha.get();
            let hb = hb.get();
            if ha != 0 && hb != 0 && ha != hb {
                return false;
            }
            return &**a == &**b;
        }
        let ha = self.cached_hash();
        let hb = other.cached_hash();
        if ha != 0 && hb != 0 && ha != hb {
            return false;
        }
        let a = self.as_str();
        let b = other.as_str();
        a.len() == b.len() && (std::ptr::eq(a.as_ptr(), b.as_ptr()) || a == b)
    }

    /// Render for a client. `None` catalog = English.
    pub fn render(&self, cat: Option<&Catalog>) -> String {
        let Some(cat) = cat else { return strip_markers(self.as_str()) };
        match &*self.0 {
            Node::Plain { text: s, .. } => match cat.text(s) {
                Some(t) => t.to_string(),
                None => strip_markers(s),
            },
            Node::Rich(rich, _) => match &**rich {
                RichNode::Interp { tpl, args, .. } => match cat.text(&tpl.key) {
                    Some(tr) => fill_translation(tr, args, cat),
                    // No translation for the frame: whole sentence stays English
                    // rather than a mixed-language patchwork.
                    None => strip_markers(self.as_str()),
                },
                RichNode::Concat { parts, .. } => parts.iter().map(|p| p.render(Some(cat))).collect(),
                RichNode::List { items, or, .. } => {
                    if items.is_empty() {
                        return cat.text("nothing").unwrap_or("nothing").to_string();
                    }
                    let parts: Vec<String> = items.iter().map(|a| render_arg(a, cat)).collect();
                    let last_sep = cat.text(if *or { "@list:or" } else { "@list:and" }).unwrap_or(if *or { "或" } else { "和" });
                    match parts.len() {
                        1 => parts[0].clone(),
                        n => format!("{}{}{}", parts[..n - 1].join("、"), last_sep, parts[n - 1]),
                    }
                }
            },
        }
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

// ---------------------------------------------------------------------------
// Literal parsing

const KNOWN_MACROS: &[&str] = &[
    "the", "The", "a", "A", "an", "An", "s", "he", "He", "she", "She", "his", "His", "him", "himself",
    "herself", "hers", "Hers", "proper", "improper", "th", "icon", "ref", "roman", "Roman", "b", "i", "u",
    "red", "blue", "green", "black", "white", "yellow", "font", "bold", "italic",
];

/// Parse one literal piece of a DM string (escapes still raw, as the
/// frontend lexer leaves them). Pushes segments and extends the key.
pub fn parse_literal(raw: &str, segs: &mut Vec<Seg>, key: &mut String) {
    let mut lit = String::new();
    let mut chars = raw.chars().peekable();
    let flush = |lit: &mut String, segs: &mut Vec<Seg>| {
        if !lit.is_empty() {
            segs.push(Seg::Lit(std::mem::take(lit)));
        }
    };
    while let Some(c) = chars.next() {
        if c != '\\' {
            lit.push(c);
            key.push(c);
            continue;
        }
        let Some(&n) = chars.peek() else { break };
        // \xNN, \uXXXX, and \UNNNNNN: a character by its code (BYOND 516).
        if matches!(n, 'u' | 'x' | 'U') {
            let len = match n { 'U' => 6, 'u' => 4, _ => 2 };
            let ahead: String = chars.clone().skip(1).take(len).collect();
            if ahead.len() == len && ahead.chars().all(|c| c.is_ascii_hexdigit()) {
                if let Some(ch) = u32::from_str_radix(&ahead, 16).ok().and_then(char::from_u32) {
                    for _ in 0..=len {
                        chars.next();
                    }
                    lit.push(ch);
                    key.push(ch);
                    continue;
                }
            }
        }
        if n.is_ascii_alphabetic() {
            let mut word = String::new();
            while let Some(&w) = chars.peek() {
                if w.is_ascii_alphabetic() {
                    word.push(w);
                    chars.next();
                } else {
                    break;
                }
            }
            // Longest known prefix wins (`\improper` vs `\i`, `\n` handled below).
            // `\nHello` lexes as one word: an escape followed by plain letters.
            if !KNOWN_MACROS.contains(&word.as_str()) && (word.starts_with('n') || word.starts_with('t')) {
                let ch = if word.starts_with('n') { '\n' } else { '\t' };
                lit.push(ch);
                key.push(ch);
                lit.push_str(&word[1..]);
                key.push_str(&word[1..]);
                continue;
            }
            let swallow_space = chars.peek() == Some(&' ');
            let mac = match word.as_str() {
                "the" | "The" => Some(Macro::The { cap: word == "The" }),
                "a" | "an" | "A" | "An" => Some(Macro::A { cap: word.starts_with('A') }),
                "s" => Some(Macro::S),
                "he" | "she" | "He" | "She" => Some(Macro::He { cap: word.starts_with(char::is_uppercase) }),
                "his" | "His" => Some(Macro::His { cap: word == "His" }),
                "him" => Some(Macro::Him),
                "himself" | "herself" => Some(Macro::Himself),
                "hers" | "Hers" => Some(Macro::Hers { cap: word == "Hers" }),
                "ref" => Some(Macro::Ref),
                "icon" => Some(Macro::Icon),
                "th" => Some(Macro::Th),
                "roman" | "Roman" => Some(Macro::Roman { cap: word == "Roman" }),
                _ => None,
            };
            match (mac, word.as_str()) {
                (Some(m), _) => {
                    flush(&mut lit, segs);
                    key.push('\\');
                    key.push_str(&word);
                    if swallow_space && matches!(m, Macro::The { .. } | Macro::A { .. }) {
                        chars.next();
                        key.push(' ');
                    }
                    segs.push(Seg::Macro(m));
                }
                (None, "improper") | (None, "proper") => {
                    let marker = if word == "improper" { IMPROPER } else { PROPER };
                    if swallow_space {
                        chars.next();
                    }
                    lit.push(marker);
                    key.push('\\');
                    key.push_str(&word);
                    key.push(' ');
                }
                (None, w) if KNOWN_MACROS.contains(&w) => {
                    // Formatting macros (\b, \red, ...) are dropped.
                    if swallow_space {
                        chars.next();
                    }
                }
                (None, w) => {
                    lit.push_str(w);
                    key.push_str(w);
                }
            }
            continue;
        }
        if n == '.' {
            let mut look = chars.clone();
            if look.next() == Some('.') && look.next() == Some('.') && look.next() == Some('.') {
                chars.next();
                chars.next();
                chars.next();
                lit.push(LEGACY_ESCAPE);
                lit.push('\x12');
                key.push_str("\\...");
                continue;
            }
        }
        chars.next();
        match n {
            ' ' => {}
            '\n' => {
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
            }
            '<' => {
                lit.push_str("&lt;");
                key.push_str("&lt;");
            }
            '>' => {
                lit.push_str("&gt;");
                key.push_str("&gt;");
            }
            other => {
                lit.push(other);
                key.push(other);
            }
        }
    }
    flush(&mut lit, segs);
}

/// Process a plain (non-interpolated) DM string literal.
pub fn parse_plain(raw: &str) -> String {
    let mut segs = Vec::new();
    let mut key = String::new();
    parse_literal(raw, &mut segs, &mut key);
    segs.into_iter()
        .filter_map(|s| match s {
            Seg::Lit(l) => Some(l),
            _ => None,
        })
        .collect()
}

/// Lower a parsed string literal without losing its raw/cooked distinction.
pub fn parse_string_literal(literal: &dm::ast::StringLiteral) -> String {
    if literal.is_raw() {
        literal.as_str().to_string()
    } else {
        parse_plain(literal.as_str())
    }
}

pub fn strip_markers(s: &str) -> String {
    let mut chars = s.chars();
    let mut out = String::with_capacity(s.len());
    while let Some(c) = chars.next() {
        if c == LEGACY_ESCAPE {
            if matches!(chars.as_str().as_bytes().first(), Some(0..=45)) {
                chars.next();
            }
        } else if c != IMPROPER && c != PROPER {
            out.push(c);
        }
    }
    out
}

/// (proper, display name without markers)
pub fn classify_name(name: &str) -> (bool, String) {
    if let Some(rest) = name.strip_prefix(IMPROPER) {
        return (false, strip_markers(rest));
    }
    if let Some(rest) = name.strip_prefix(PROPER) {
        return (true, strip_markers(rest));
    }
    let bare = strip_markers(name);
    // BYOND: improper only if the first character is a lowercase letter, i.e.
    // it has a distinct single-character uppercase form ("zoe", "ǅ", "ⅰ").
    // Names starting with an uncased letter (李雷, いろは), a digit,
    // punctuation, a space, "ß" or "ª", and empty names, are proper.
    let proper = !bare.chars().next().is_some_and(|c| {
        let mut up = c.to_uppercase();
        matches!((up.next(), up.next()), (Some(u), None) if u != c)
    });
    (proper, bare)
}

pub fn fmt_num(n: f32) -> String {
    if n.fract() == 0.0 && n.abs() <= 16_777_216.0 {
        return format!("{}", n as i64);
    }
    fmt_num_prec(n, 6)
}

/// BYOND number-to-text. Embedding (`fmt_num`) prints integers up to 2^24 in
/// full; otherwise, and always for `num2text(n, digits)`, C's `%.{prec}g`.
pub fn fmt_num_prec(n: f32, prec: usize) -> String {
    if n.is_nan() {
        return "nan".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "inf".into() } else { "-inf".into() };
    }
    // With six significant digits these exact integers never round or
    // switch to scientific notation. Both signs of zero render as "0".
    if prec == 6 && n.abs() < 1_000_000.0 {
        let whole = n as i32;
        if whole as f32 == n {
            return whole.to_string();
        }
    }
    fmt_g(n as f64, prec.clamp(1, MAX_DIGITS))
}

/// BYOND's significant-digit cap for `num2text(n, digits)`.
const MAX_DIGITS: usize = 100;

fn fmt_g(x: f64, prec: usize) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let exp = x.abs().log10().floor() as i32;
    // Rounding can bump the exponent (9.999995 -> 10.0000).
    let sci = format!("{:.*e}", prec - 1, x);
    let (mant, e) = sci.split_once('e').unwrap();
    let e: i32 = e.parse().unwrap_or(exp);
    if e < -4 || e >= prec as i32 {
        let mant = trim_zeros(mant);
        format!("{}e{}{:02}", mant, if e < 0 { '-' } else { '+' }, e.abs())
    } else {
        let decimals = (prec as i32 - 1 - e).max(0) as usize;
        trim_zeros(&format!("{:.*}", decimals, x)).to_string()
    }
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

// ---------------------------------------------------------------------------
// Rendering

/// Whether an object embedded at this point of a template starts a sentence,
/// which turns its implicit "the" into "The". BYOND decides this from the
/// template's literal text only: the start of the string and `.`/`!`/`?` begin
/// a sentence; spaces and quotes keep the state; any other character, and any
/// embedded value (even an empty string), ends it. HTML tags are skipped: `<`
/// saves the state and `>` restores it (a `>` without a `<` restores the
/// initial state).
struct SentenceStart {
    at_start: bool,
    in_tag: bool,
    saved: bool,
}

impl SentenceStart {
    fn new() -> Self {
        SentenceStart { at_start: true, in_tag: false, saved: true }
    }

    fn literal(&mut self, s: &str) {
        for c in s.chars() {
            if self.in_tag {
                if c == '>' {
                    self.in_tag = false;
                    self.at_start = self.saved;
                }
                continue;
            }
            match c {
                '<' => {
                    self.saved = self.at_start;
                    self.in_tag = true;
                }
                '>' => self.at_start = self.saved,
                '.' | '!' | '?' => self.at_start = true,
                ' ' | '\t' | '\n' | '\r' | '"' | '\'' => {}
                _ => self.at_start = false,
            }
        }
    }

    fn embedded(&mut self) {
        self.at_start = false;
    }

    fn capitalize(&self) -> bool {
        self.at_start && !self.in_tag
    }
}

fn render_template_en(tpl: &Template, args: &[Arg]) -> String {
    let mut out = String::new();
    let mut pending = PendingMacros::default();
    let mut referent: Option<&str> = None;
    // `\s` follows the last number printed as such, not `\th` or a number after an article.
    let mut last_num: Option<f32> = None;
    let mut sentence = SentenceStart::new();
    for (i, seg) in tpl.segs.iter().enumerate() {
        match seg {
            Seg::Lit(s) => {
                sentence.literal(s);
                out.push_str(s);
            }
            Seg::Macro(m @ (Macro::The { .. } | Macro::A { .. } | Macro::Ref | Macro::Icon | Macro::Roman { .. })) => {
                pending.push(*m);
            }
            Seg::Macro(Macro::Th) => {}
            Seg::Macro(Macro::S) => {
                if last_num != Some(1.0) {
                    out.push('s');
                }
            }
            Seg::Macro(m) => {
                if !matches!(m, Macro::He { cap: false }) {
                    sentence.embedded();
                }
                out.push_str(&referent.map(|gender| pronoun(*m, gender)).unwrap_or_default());
            }
            Seg::Arg(a) => {
                let at_start = sentence.capitalize();
                sentence.embedded();
                // `[expr]\th`: formats the preceding expression as an integer ordinal
                // (truncating floats toward zero, non-numbers as 0, negatives as "th").
                if matches!(tpl.segs.get(i + 1), Some(Seg::Macro(Macro::Th))) {
                    let _ = pending.take();
                    let n = match &args[*a] {
                        Arg::Num(x) => bits::whole32(*x),
                        _ => 0,
                    };
                    if n == i32::MAX {
                        out.push_str("umpteenth");
                        continue;
                    }
                    use std::fmt::Write;
                    let _ = write!(out, "{n}{}", ordinal_suffix_i64(n.into()));
                    continue;
                }
                let active = pending.take();
                if let Some(Macro::Roman { cap }) = active {
                    if let Arg::Num(x) = &args[*a] {
                        last_num = Some(*x);
                        if x.is_nan() {
                            out.push('-');
                        } else if x.abs() >= 10_000.0 {
                            out.push_str(&fmt_num(*x));
                        } else {
                            let n = *x as i64;
                            if n != 0 {
                                if n < 0 {
                                    out.push('-');
                                }
                                push_roman(&mut out, n.abs(), cap);
                            }
                        }
                    }
                    continue;
                }
                if active == Some(Macro::Icon) {
                    if let Arg::Text(t) = args[*a].shown() {
                        t.append_interpolated(&mut out);
                    }
                    continue;
                }
                if active == Some(Macro::Ref) {
                    out.push_str(&match args[*a].shown() {
                        Arg::Atom(s) => crate::interp::ref_string(s.id),
                        Arg::Datum(_, r) | Arg::NamedDatum(_, r) | Arg::Null(r) => r.to_string(),
                        Arg::Text(t) => crate::interp::text_ref_string(t.as_str()),
                        Arg::Num(n) => crate::interp::num_ref_string(*n),
                        Arg::Gendered(_) => String::new(),
                    });
                    continue;
                }
                referent = pronoun_referent(&args[*a], active.is_some_and(Macro::is_article), referent);
                let plural = matches!(&args[*a], Arg::Gendered(g) if &*g.gender == "plural");
                match args[*a].shown() {
                    Arg::Datum(shown, _) => out.push_str(shown),
                    Arg::Null(_) => {}
                    Arg::Atom(s) => out.push_str(&article_name(s, active, at_start)),
                    Arg::Text(t) | Arg::NamedDatum(t, _) => match active {
                        Some(art @ (Macro::The { .. } | Macro::A { .. })) => {
                            out.push_str(&article_text(t.as_str(), art, plural));
                        }
                        _ => t.append_interpolated(&mut out),
                    },
                    Arg::Num(n) => {
                        if matches!(active, Some(Macro::The { .. } | Macro::A { .. })) {
                            continue;
                        }
                        last_num = Some(*n);
                        out.push_str(&fmt_num(*n));
                    }
                    Arg::Gendered(_) => {}
                }
            }
        }
    }
    out
}

/// The gender later pronouns take. An article makes its value the referent, and null then leaves none.
fn pronoun_referent<'a>(arg: &'a Arg, articled: bool, current: Option<&'a str>) -> Option<&'a str> {
    match arg {
        Arg::Atom(s) => Some(&s.gender),
        Arg::Gendered(gendered) if articled => Some(&gendered.gender),
        _ if !articled => current,
        Arg::Null(_) => None,
        _ => Some("neuter"),
    }
}

fn article_name(s: &AtomSnap, article: Option<Macro>, at_start: bool) -> String {
    let (proper, bare) = classify_name(&s.name);
    if proper {
        return bare;
    }
    let plural = &*s.gender == "plural";
    let art = match article {
        Some(Macro::A { cap }) => {
            let word = if plural {
                "some"
            } else if bare.chars().next().is_some_and(|c| "aeiouAEIOU".contains(c)) {
                "an"
            } else {
                "a"
            };
            cap_if(word, cap)
        }
        // An explicit \the is never capitalized automatically.
        Some(Macro::The { cap }) => cap_if("the", cap),
        // Embedding an object without an article behaves like \the / \The.
        _ => cap_if("the", at_start),
    };
    format!("{art} {bare}")
}

fn article_text(text: &str, article: Macro, plural: bool) -> String {
    let (proper, bare) = classify_name(text);
    if proper || bare.is_empty() {
        return bare;
    }
    let art = match article {
        Macro::A { cap } => {
            let word = if plural {
                "some"
            } else if bare.chars().next().is_some_and(|c| "aeiouAEIOU".contains(c)) {
                "an"
            } else {
                "a"
            };
            cap_if(word, cap)
        }
        Macro::The { cap } => cap_if("the", cap),
        _ => return bare,
    };
    format!("{art} {bare}")
}

fn cap_if(w: &str, cap: bool) -> String {
    if !cap {
        return w.to_string();
    }
    let mut c = w.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn ordinal_suffix_i64(n: i64) -> &'static str {
    if n <= 0 {
        return "th";
    }
    match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    }
}

fn push_roman(out: &mut String, mut n: i64, cap: bool) {
    const TABLE: [(i64, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"),
        (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    for (v, s) in TABLE {
        while n >= v {
            if cap {
                out.push_str(s);
            } else {
                out.extend(s.bytes().map(|b| char::from(b.to_ascii_lowercase())));
            }
            n -= v;
        }
    }
}

fn pronoun(m: Macro, gender: &str) -> String {
    let (he, his, him, himself, hers) = match gender {
        "male" => ("he", "his", "him", "himself", "his"),
        "female" => ("she", "her", "her", "herself", "hers"),
        "plural" => ("they", "their", "them", "themselves", "theirs"),
        _ => ("it", "its", "it", "itself", "its"),
    };
    match m {
        Macro::He { cap } => cap_if(he, cap),
        Macro::His { cap } => cap_if(his, cap),
        Macro::Him => him.into(),
        Macro::Himself => himself.into(),
        Macro::Hers { cap } => cap_if(hers, cap),
        _ => String::new(),
    }
}

/// Fill a translated template. No articles, no plural `s` — those were English
/// grammar; the translation decides word order through `{n}`.
fn fill_translation(tr: &str, args: &[Arg], cat: &Catalog) -> String {
    let mut out = String::new();
    let mut rest = tr;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').and_then(|close| after[..close].parse::<usize>().ok().map(|n| (n, close))) {
            Some((n, close)) => {
                if let Some(a) = args.get(n) {
                    out.push_str(&render_arg(a, cat));
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn render_arg(a: &Arg, cat: &Catalog) -> String {
    match a.shown() {
        Arg::Text(t) | Arg::NamedDatum(t, _) => t.render(Some(cat)),
        Arg::Num(n) => fmt_num(*n),
        Arg::Datum(r, _) => r.to_string(),
        Arg::Atom(s) => cat.atom_name(s),
        Arg::Null(_) | Arg::Gendered(_) => String::new(),
    }
}

#[cfg(test)]
mod num2text_tests {
    use super::{fmt_g, fmt_num_prec};

    #[test]
    fn six_digit_integers_and_neighbors_match_general_formatting() {
        for n in [
            -1_000_000.0_f32, -999_999.0, -25.0, -0.0, 0.0, 1.0, 25.0, 123_456.0, 999_999.0,
            1_000_000.0, 1_234_567.0, 16_777_216.0, 0.125, -0.125, 999_999.5,
            f32::from_bits(1), f32::MAX,
        ] {
            for prec in [0, 1, 3, 5, 6, 7, 12] {
                assert_eq!(fmt_num_prec(n, prec), fmt_g(n.into(), prec.max(1)), "{n} p={prec}");
            }
        }
        assert_eq!(fmt_num_prec(f32::NAN, 6), "nan");
        assert_eq!(fmt_num_prec(f32::INFINITY, 6), "inf");
        assert_eq!(fmt_num_prec(f32::NEG_INFINITY, 6), "-inf");
    }
}

#[cfg(test)]
mod plural_macro_tests {
    use super::{render_template_en, Arg, AtomSnap, GenderedArg, Template, Text};
    use crate::value::ObjId;

    #[test]
    fn plural_follows_the_last_number_across_later_text() {
        let render = |tails: &[&str], args: &[Arg]| {
            render_template_en(&Template::new("", tails.iter().copied()), args)
        };
        let cat = || Arg::Text(Text::plain("cat"));
        assert_eq!(render(&[" ", "\\s"], &[Arg::Num(1.0), cat()]), "1 cat");
        assert_eq!(render(&[" ", "\\s"], &[Arg::Num(2.0), cat()]), "2 cats");
        assert_eq!(render(&["\\s"], &[cat()]), "cats");
        assert_eq!(render(&[" ", "\\s"], &[Arg::Num(1.0), Arg::Text(Text::plain("2"))]), "1 2");
        assert_eq!(render(&[" ", "\\th ", "\\s"], &[Arg::Num(1.0), Arg::Num(2.0), cat()]), "1 2nd cat");
        assert_eq!(render(&["\\th ", "\\s"], &[Arg::Num(1.0), cat()]), "1st cats");
    }

    #[test]
    fn pronouns_follow_the_last_atom_or_articled_value() {
        let render = |lead: &str, tails: &[&str], args: &[Arg]| {
            render_template_en(&Template::new(lead, tails.iter().copied()), args)
        };
        let atom = |name: &str, gender: &str, id: u32| {
            Arg::Atom(Box::new(AtomSnap {
                type_path: "/mob",
                name: name.into(),
                initial_name: name.into(),
                gender: gender.into(),
                id: ObjId(id),
            }))
        };
        let datum = |name: &str, gender: &str| {
            Arg::Gendered(Box::new(GenderedArg {
                arg: Arg::NamedDatum(Text::plain(name), "[0x2000001]".into()),
                gender: gender.into(),
            }))
        };
        let bob = || atom("Bob", "male", 1);
        let alice = || atom("Alice", "female", 2);
        let box_obj = || atom("box", "neuter", 3);
        let eve = || datum("Eve", "female");
        let gloves = || datum("gloves", "plural");
        let apple = || datum("apple", "plural");
        let null = || Arg::Null("[0x0]".into());
        let empty_non_null = || Arg::Datum("".into(), "[0x0]".into());

        assert_eq!(render("", &[" ", " \\he"], &[bob(), Arg::Num(2.0)]), "Bob 2 he");
        assert_eq!(render("", &[" ", " \\he"], &[bob(), eve()]), "Bob Eve he");
        assert_eq!(render("", &[" \\the ", " \\he"], &[bob(), eve()]), "Bob Eve she");
        assert_eq!(render("", &[" \\the ", " \\His"], &[bob(), Arg::Num(2.0)]), "Bob  Its");
        assert_eq!(render("", &[" \\the ", " \\he"], &[bob(), null()]), "Bob  ");
        assert_eq!(render("", &[" \\the ", " \\he"], &[bob(), empty_non_null()]), "Bob  it");
        assert_eq!(render("", &[" ", "\\th \\himself"], &[bob(), Arg::Num(2.0)]), "Bob 2nd himself");
        assert_eq!(render("", &[" \\he"], &[eve()]), "Eve ");

        // Plural non-atom datums take "some"/"Some" with \a/\A/\an/\An.
        assert_eq!(render("\\a ", &[""], &[gloves()]), "some gloves");
        assert_eq!(render("\\A ", &[""], &[gloves()]), "Some gloves");
        assert_eq!(render("\\an ", &[""], &[apple()]), "some apple");
        assert_eq!(render("\\An ", &[""], &[apple()]), "Some apple");
        assert_eq!(render("", &[" \\a ", " \\he"], &[bob(), gloves()]), "Bob some gloves they");
        assert!(Template::new("\\a ", [""].into_iter()).uses_gender());
        assert!(!Template::new("\\the ", [""].into_iter()).uses_gender());

        // Article outranks \icon/\ref/\roman, leaving lower-priority prefixes for later args.
        let tpl_art_icon = Template::new("", [" \\the \\icon", " \\he"].into_iter());
        assert!(!tpl_art_icon.is_icon_arg(1));
        assert_eq!(render_template_en(&tpl_art_icon, &[bob(), alice()]), "Bob Alice she");

        let tpl_art_icon_two = Template::new("", [" \\the \\icon", " ", " \\he"].into_iter());
        assert!(!tpl_art_icon_two.is_icon_arg(1));
        assert!(tpl_art_icon_two.is_icon_arg(2));
        assert_eq!(
            render_template_en(&tpl_art_icon_two, &[bob(), box_obj(), Arg::Text(Text::plain("<IMG>"))]),
            "Bob the box <IMG> it"
        );
        assert_eq!(render("", &[" \\the \\ref", " \\he"], &[bob(), alice()]), "Bob Alice she");
        assert_eq!(render("", &[" \\the \\roman", " \\he"], &[bob(), alice()]), "Bob Alice she");
        assert_eq!(render("", &[" \\the \\roman", " \\he"], &[bob(), Arg::Num(5.0)]), "Bob  it");

        // Lowercase \he/\she do not clear sentence-start capitalization.
        assert_eq!(render("", &[". \\he ", ""], &[Arg::Num(5.0), box_obj()]), "5.  The box");
        assert_eq!(render("", &[". \\she ", ""], &[alice(), box_obj()]), "Alice. she The box");
        assert_eq!(render("", &[". \\He ", ""], &[alice(), box_obj()]), "Alice. She the box");
        assert_eq!(render("", &[". \\his ", ""], &[alice(), box_obj()]), "Alice. her the box");
    }

    #[test]
    fn hash_u64_and_roman_non_finite() {
        let plain = Text::plain("hello_world");
        let rich = Text::concat(&Text::plain("hello_"), &Text::plain("world"));
        assert_eq!(plain.hash_u64(), plain.flat_hashed().hash);
        assert_eq!(rich.hash_u64(), plain.hash_u64());
        assert_eq!(rich.hash_u64(), rich.flat_hashed().hash);

        let render = |lead: &str, arg: f32| {
            render_template_en(&Template::new(lead, [""].into_iter()), &[Arg::Num(arg)])
        };
        assert_eq!(render("\\roman", f32::INFINITY), "inf");
        assert_eq!(render("\\roman", f32::NEG_INFINITY), "-inf");
        assert_eq!(render("\\roman", f32::NAN), "-");
        assert_eq!(render("\\Roman", f32::INFINITY), "inf");
        assert_eq!(render("\\Roman", f32::NEG_INFINITY), "-inf");
        assert_eq!(render("\\Roman", f32::NAN), "-");
    }

    #[test]
    fn fmt_num_prec_caps_at_byond_100_significant_digits() {
        let got = super::fmt_num_prec(1.4012985e-45, usize::MAX);
        assert_eq!(
            got,
            "1.401298464324817070923729583289916131280261941876515771757068283889791082685860601486638188362121582e-45"
        );
    }
}

#[cfg(test)]
mod byte_decoding_tests {
    use super::Text;

    #[test]
    fn regex_validates_the_completed_byte_string() {
        let input = "éA你".as_bytes();
        assert_eq!(Text::from_dm_bytes(&input[1..]).as_str(), "\u{a9}A\u{e4}\u{bd}\u{a0}");
        assert_eq!(Text::from_dm_bytes(input).as_str(), "éA你");
    }

    #[test]
    fn formatted_bytes_fall_back_as_one_string() {
        for (bytes, expected) in [
            (&b"\xc3\xa9\xff\x2d"[..], "é\0-"),
            (b"\xc3\xa9\xff\x2e", "\u{c3}\u{a9}\u{ff}."),
            (b"\xc3\xa9\xff", "\u{c3}\u{a9}\0"),
            (b"\xc3\xa9\xff\xff", "é\0\0"),
            (b"\xfe\xff\xff\xc3\xa9", "\u{fe}\0\u{ff}\u{c3}\u{a9}"),
            (b"\xc3\xa9\xff\x01\xfe", "\u{c3}\u{a9}\0\x01\u{fe}"),
        ] {
            assert_eq!(Text::from_encoded_bytes(bytes).as_str(), expected, "{bytes:x?}");
        }
    }
}
