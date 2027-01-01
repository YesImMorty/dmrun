use std::cell::RefCell;
use crate::fast::{HashMap, HashSet};
use std::rc::Rc;

use dm::objtree::NodeIndex;

use crate::text::Text;

/// Procedure names use one allocation for both the count and UTF-8 bytes.
#[repr(transparent)]
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SharedName(Rc<str>);

impl AsRef<str> for SharedName {
    fn as_ref(&self) -> &str { self.0.as_ref() }
}

impl std::borrow::Borrow<str> for SharedName {
    fn borrow(&self) -> &str { self.as_ref() }
}

impl std::ops::Deref for SharedName {
    type Target = str;
    fn deref(&self) -> &str { self.as_ref() }
}

impl std::fmt::Display for SharedName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.as_ref()) }
}

impl From<&str> for SharedName {
    fn from(name: &str) -> Self { Self(Rc::from(name)) }
}

impl From<String> for SharedName {
    fn from(name: String) -> Self { Self(Rc::from(name)) }
}

impl From<std::borrow::Cow<'_, str>> for SharedName {
    fn from(name: std::borrow::Cow<'_, str>) -> Self { Self(Rc::from(name.as_ref())) }
}

/// ResourceFile is embedded in every Value. A fat pointer here would
/// increase the VM's 16-byte value size. Keep common paths inline in the Rc.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResourceName(Rc<smallvec::SmallVec<[u8; 32]>>);

impl AsRef<str> for ResourceName {
    fn as_ref(&self) -> &str {
        // SAFETY: bytes come only from str and are immutable thereafter.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }
}

impl std::ops::Deref for ResourceName {
    type Target = str;
    fn deref(&self) -> &str { self.as_ref() }
}

impl std::borrow::Borrow<str> for ResourceName {
    fn borrow(&self) -> &str { self }
}

impl std::hash::Hash for ResourceName {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) { self.as_ref().hash(state); }
}

impl std::fmt::Debug for ResourceName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.as_ref().fmt(f) }
}

impl std::fmt::Display for ResourceName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self) }
}

impl From<&str> for ResourceName {
    fn from(path: &str) -> Self { Self(Rc::new(smallvec::SmallVec::from_slice(path.as_bytes()))) }
}

impl From<String> for ResourceName {
    fn from(path: String) -> Self { Self(Rc::new(smallvec::SmallVec::from_vec(path.into_bytes()))) }
}

impl From<std::borrow::Cow<'_, str>> for ResourceName {
    fn from(path: std::borrow::Cow<'_, str>) -> Self { Self::from(path.as_ref()) }
}

/// Cached entries keep their identity when passed to fcopy_rsc. A file()
/// handle with the same spelling still denotes the current filesystem file.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResourceFile {
    Cached(ResourceName),
    Filesystem(ResourceName),
}

impl<T: Into<ResourceName>> From<T> for ResourceFile {
    fn from(path: T) -> Self { Self::Filesystem(path.into()) }
}

impl ResourceFile {
    pub fn normalized(&self) -> Self {
        if !self.contains('\\') { return self.clone(); }
        let path = self.replace('\\', "/").into();
        match self {
            Self::Cached(_) => Self::Cached(path),
            Self::Filesystem(_) => Self::Filesystem(path),
        }
    }
}

// Keep DMRUN_TRACE resource arguments and return values readable by existing parsers.
impl std::fmt::Debug for ResourceFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Cached(path) | Self::Filesystem(path) => path.fmt(f) }
    }
}

impl AsRef<str> for ResourceFile {
    fn as_ref(&self) -> &str {
        match self { Self::Cached(path) | Self::Filesystem(path) => path }
    }
}

impl std::ops::Deref for ResourceFile {
    type Target = str;
    fn deref(&self) -> &str { self.as_ref() }
}

impl std::fmt::Display for ResourceFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self) }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct ObjId(pub u32);

const LIST_GEN_MASK: u32 = 0x3FFF_FFFF;
const LIST_FLAG_ATOM_VIEW: u32 = 1 << 31;
const LIST_FLAG_ITERATED_ONCE: u32 = 1 << 30;

/// Per-list cell storing the mutable `DmList` alongside inline GC refcounts so
/// list retain/release/mode checks avoid global hash-table lookups.
#[derive(Debug)]
pub struct ListCell {
    inner: RefCell<DmList>,
    /// Low 30 bits: GC census generation (`0` = unseen in current census).
    /// Bit 31: `LIST_FLAG_ATOM_VIEW` (`contents`/`vis_contents`/`vis_locs` proxy).
    /// Bit 30: `LIST_FLAG_ITERATED_ONCE` (list has been iterated at least once).
    gc_meta: std::cell::Cell<u32>,
    pub(crate) gc_stored: std::cell::Cell<u32>,
    pub(crate) gc_expr: std::cell::Cell<u32>,
}

impl ListCell {
    pub(crate) const MAX_GC_GEN: u32 = LIST_GEN_MASK;

    #[inline]
    pub fn new(list: DmList) -> Self {
        let flags = if list.is_atom_view() {
            LIST_FLAG_ATOM_VIEW
        } else {
            0
        };
        Self {
            inner: RefCell::new(list),
            gc_meta: std::cell::Cell::new(flags),
            gc_stored: std::cell::Cell::new(0),
            gc_expr: std::cell::Cell::new(0),
        }
    }

    #[inline]
    pub fn new_rc(list: DmList) -> ListRef {
        Rc::new(Self::new(list))
    }

    #[inline(always)]
    pub(crate) fn gc_gen(&self) -> u32 {
        self.gc_meta.get() & LIST_GEN_MASK
    }

    #[inline(always)]
    pub(crate) fn set_gc_gen(&self, gen: u32) {
        debug_assert!(gen <= LIST_GEN_MASK);
        self.gc_meta.set((self.gc_meta.get() & !LIST_GEN_MASK) | gen);
    }

    #[inline(always)]
    pub(crate) fn is_atom_view(&self) -> bool {
        (self.gc_meta.get() & LIST_FLAG_ATOM_VIEW) != 0
    }

    #[inline(always)]
    pub(crate) fn mark_atom_view(&self) {
        self.gc_meta.set(self.gc_meta.get() | LIST_FLAG_ATOM_VIEW);
    }

    #[inline(always)]
    pub(crate) fn iterated_once(&self) -> bool {
        (self.gc_meta.get() & LIST_FLAG_ITERATED_ONCE) != 0
    }

    #[inline(always)]
    pub(crate) fn mark_iterated_once(&self) {
        self.gc_meta.set(self.gc_meta.get() | LIST_FLAG_ITERATED_ONCE);
    }
}

impl std::ops::Deref for ListCell {
    type Target = RefCell<DmList>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

pub type ListRef = Rc<ListCell>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProcRef {
    pub ty: Option<NodeIndex>,
    pub name: SharedName,
    pub global: bool,
    pub idx: Option<usize>,
}

impl ProcRef {
    /// `/type/proc` or `/type/verb` as a whole, for typesof(). Both words are reserved, so no proc has them as its name.
    pub fn is_group(&self) -> bool {
        matches!(&*self.name, "proc" | "verb")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmptyListInitializer {
    Literal,
    Constructor,
}

/// A populated list initializer is an opaque, immutable value in DM. Its
/// identity includes the order and structure of its folded arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ListTemplate(pub(crate) Vec<ListToken>);

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum ListToken {
    List(usize),
    Constructor(usize),
    Association,
    Null,
    Number(u32),
    Text(String),
    Resource(String),
    Path(Vec<String>),
}

#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Num(f32),
    Text(Text),
    Ref(ObjId),
    /// src in a catch reached through an already deleted receiver.
    /// A copy stays falsy but is distinct from null on stock BYOND.
    DeletedSrc(ObjId),
    List(ListRef),
    Path(NodeIndex),
    Resource(ResourceFile),
    /// An icon value produced by arithmetic on a file icon, distinct from
    /// both a file resource and an /icon datum.
    Icon(ObjId),
    /// `world.log`
    WorldLog,
    /// The `global` pseudo-object.
    Global,
    /// `/type/proc/name`, `.proc/name`, `/proc/name`: (owner type or None for
    /// "resolve on the callee object" / global, name, is_global)
    ProcRef(Rc<ProcRef>),
    External(Rc<(String, String)>),
    /// `&x`: a pointer to a var, list element or a proc's local.
    Pointer(Rc<crate::interp::PointerTarget>),
    /// An instance field's empty list, pending its first read. Only VarStore
    /// may hold this marker. Each instance materializes its own identity.
    LazyEmptyList,
    /// The compile-time value returned by initial() for an empty-list field.
    EmptyListInitializer(EmptyListInitializer),
    ListTemplate(Rc<ListTemplate>),
    /// Opaque value visible while a global directly constructs an object.
    GlobalInitializer(u32),
}

const _: () = assert!(std::mem::size_of::<Value>() == 16);
const _: () = assert!(std::mem::size_of::<Option<Value>>() == 16);

/// Discover the compiled binary's exact `(tag_byte_offset, num_tag_value, f32_byte_offset)`
/// for `Value::Num(f32)` without enlarging `Value` beyond 16 bytes.
/// Verifies across every `Value` variant that `tag_byte_offset` is always initialized and
/// uniquely equals `num_tag_value` iff the value is `Value::Num`.
#[cfg(feature = "jit")]
pub(crate) fn value_num_jit_layout() -> Option<(usize, u8, usize)> {
    static CACHED: std::sync::OnceLock<Option<(usize, u8, usize)>> = std::sync::OnceLock::new();
    *CACHED.get_or_init(|| {
        fn sample_bytes(v: Value, fill: u8) -> [u8; 16] {
            let mut slot = std::mem::MaybeUninit::<Value>::uninit();
            let ptr = slot.as_mut_ptr().cast::<u8>();
            // SAFETY: `size_of::<Value>() == 16`; prefill raw bytes before writing `v`,
            // read via volatile to detect which bytes `ptr::write` actually initialized,
            // then drop `v` properly.
            unsafe {
                std::ptr::write_bytes(ptr, fill, 16);
                std::ptr::write(slot.as_mut_ptr(), v);
                let mut out = [0u8; 16];
                for (i, b) in out.iter_mut().enumerate() {
                    *b = std::ptr::read_volatile(ptr.add(i));
                }
                std::ptr::drop_in_place(slot.as_mut_ptr());
                out
            }
        }
        let probe_f32_off = {
            let v = Value::Num(1.25_f32);
            let Value::Num(ref n) = v else { return None };
            (n as *const f32 as usize).checked_sub(&v as *const Value as usize)?
        };
        if probe_f32_off + 4 > 16 || probe_f32_off % 4 != 0 {
            return None;
        }
        let make_nums = || {
            [
                Value::Num(0.0),
                Value::Num(-1.0),
                Value::Num(1.25),
                Value::Num(f32::from_bits(0xFFFF_FFFF)),
            ]
        };
        let make_others = || {
            vec![
                Value::Null,
                Value::Text(Text::plain("a")),
                Value::Ref(ObjId(0)),
                Value::Ref(ObjId(u32::MAX)),
                Value::DeletedSrc(ObjId(0)),
                Value::List(ListCell::new_rc(DmList::default())),
                Value::Path(NodeIndex::new(0)),
                Value::Resource(ResourceFile::Cached("a".into())),
                Value::Resource(ResourceFile::Filesystem("a".into())),
                Value::Icon(ObjId(0)),
                Value::WorldLog,
                Value::Global,
                Value::ProcRef(Rc::new(ProcRef { ty: None, name: "p".into(), global: true, idx: None })),
                Value::External(Rc::new(("l".into(), "f".into()))),
                Value::Pointer(Rc::new(crate::interp::PointerTarget {
                    place: crate::interp::Place::Void,
                    frame: 0,
                })),
                Value::LazyEmptyList,
                Value::EmptyListInitializer(EmptyListInitializer::Literal),
                Value::EmptyListInitializer(EmptyListInitializer::Constructor),
                Value::ListTemplate(Rc::default()),
                Value::GlobalInitializer(0),
            ]
        };
        let num_aa: Vec<[u8; 16]> = make_nums().into_iter().map(|v| sample_bytes(v, 0xAA)).collect();
        let num_55: Vec<[u8; 16]> = make_nums().into_iter().map(|v| sample_bytes(v, 0x55)).collect();
        let oth_aa: Vec<[u8; 16]> = make_others().into_iter().map(|v| sample_bytes(v, 0xAA)).collect();
        let oth_55: Vec<[u8; 16]> = make_others().into_iter().map(|v| sample_bytes(v, 0x55)).collect();
        for tag_off in 0..16 {
            if tag_off >= probe_f32_off && tag_off < probe_f32_off + 4 {
                continue;
            }
            // Must be initialized identically across 0xAA / 0x55 fills for all Num and non-Num samples.
            let num_tag = num_aa[0][tag_off];
            let nums_ok = num_aa.iter().zip(&num_55).all(|(a, b)| a[tag_off] == num_tag && b[tag_off] == num_tag);
            if !nums_ok {
                continue;
            }
            let others_ok = oth_aa.iter().zip(&oth_55).all(|(a, b)| a[tag_off] == b[tag_off] && a[tag_off] != num_tag);
            if !others_ok {
                continue;
            }
            // Verify f32 payload bytes round-trip cleanly at `probe_f32_off`.
            let test_bits = f32::from_le_bytes(num_aa[2][probe_f32_off..probe_f32_off + 4].try_into().ok()?);
            if test_bits.to_bits() != 1.25_f32.to_bits() {
                continue;
            }
            return Some((tag_off, num_tag, probe_f32_off));
        }
        None
    })
}

/// Verified raw layout and bit-templates for reading and writing `Value::Num(f32)`
/// (and `Value::Null`) directly from Cranelift JIT native code without enlarging `Value`.
#[cfg(feature = "jit")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ValueNumJitLayout {
    pub(crate) tag_off: usize,
    pub(crate) num_tag: u8,
    pub(crate) f32_off: usize,
    pub(crate) null_tag: Option<u8>,
    /// Exact 16-byte representation of `Value::Num(0.0)` with zeroed padding.
    pub(crate) num_zero_words: [u64; 2],
    /// Exact 16-byte representation of `Value::Null` with zeroed padding (if `null_tag` is unique).
    pub(crate) null_words: Option<[u64; 2]>,
}

#[cfg(feature = "jit")]
pub(crate) fn value_num_write_jit_layout() -> Option<ValueNumJitLayout> {
    static CACHED: std::sync::OnceLock<Option<ValueNumJitLayout>> = std::sync::OnceLock::new();
    *CACHED.get_or_init(|| {
        let (tag_off, num_tag, f32_off) = value_num_jit_layout()?;
        fn sample_bytes_zero_pad(v: Value) -> [u8; 16] {
            let mut slot = std::mem::MaybeUninit::<Value>::uninit();
            let ptr = slot.as_mut_ptr().cast::<u8>();
            // SAFETY: `size_of::<Value>() == 16`; zero-prefill so padding bytes are deterministic.
            unsafe {
                std::ptr::write_bytes(ptr, 0, 16);
                std::ptr::write(slot.as_mut_ptr(), v);
                let mut out = [0u8; 16];
                for (i, b) in out.iter_mut().enumerate() {
                    *b = std::ptr::read_volatile(ptr.add(i));
                }
                std::ptr::drop_in_place(slot.as_mut_ptr());
                out
            }
        }
        fn sample_tag(v: Value, fill: u8, off: usize) -> u8 {
            let mut slot = std::mem::MaybeUninit::<Value>::uninit();
            let ptr = slot.as_mut_ptr().cast::<u8>();
            unsafe {
                std::ptr::write_bytes(ptr, fill, 16);
                std::ptr::write(slot.as_mut_ptr(), v);
                let byte = std::ptr::read_volatile(ptr.add(off));
                std::ptr::drop_in_place(slot.as_mut_ptr());
                byte
            }
        }
        let num_bytes = sample_bytes_zero_pad(Value::Num(0.0));
        let num_zero_words = [
            u64::from_ne_bytes(num_bytes[0..8].try_into().ok()?),
            u64::from_ne_bytes(num_bytes[8..16].try_into().ok()?),
        ];
        // Verify reconstructing `Value::Num(x)` from `num_zero_words` + `f32_off` store round-trips cleanly.
        for sample in [0.0_f32, -0.0_f32, 1.25_f32, -42.5_f32, f32::INFINITY, f32::NAN] {
            let mut raw = [0u8; 16];
            raw[0..8].copy_from_slice(&num_zero_words[0].to_ne_bytes());
            raw[8..16].copy_from_slice(&num_zero_words[1].to_ne_bytes());
            raw[f32_off..f32_off + 4].copy_from_slice(&sample.to_ne_bytes());
            let reconstructed: Value = unsafe { std::ptr::read(raw.as_ptr().cast::<Value>()) };
            match reconstructed {
                Value::Num(n) if n.to_bits() == sample.to_bits() => {}
                _ => return None,
            }
        }

        let null_aa = sample_tag(Value::Null, 0xAA, tag_off);
        let null_55 = sample_tag(Value::Null, 0x55, tag_off);
        let null_tag = if null_aa == null_55 && null_aa != num_tag {
            let make_non_null = || {
                vec![
                    Value::Num(0.0),
                    Value::Num(1.25),
                    Value::Text(Text::plain("a")),
                    Value::Ref(ObjId(0)),
                    Value::Ref(ObjId(u32::MAX)),
                    Value::DeletedSrc(ObjId(0)),
                    Value::List(ListCell::new_rc(DmList::default())),
                    Value::Path(NodeIndex::new(0)),
                    Value::Resource(ResourceFile::Cached("a".into())),
                    Value::Resource(ResourceFile::Filesystem("a".into())),
                    Value::Icon(ObjId(0)),
                    Value::WorldLog,
                    Value::Global,
                    Value::ProcRef(Rc::new(ProcRef {
                        ty: None,
                        name: "p".into(),
                        global: true,
                        idx: None,
                    })),
                    Value::External(Rc::new(("l".into(), "f".into()))),
                    Value::Pointer(Rc::new(crate::interp::PointerTarget {
                        place: crate::interp::Place::Void,
                        frame: 0,
                    })),
                    Value::LazyEmptyList,
                    Value::EmptyListInitializer(EmptyListInitializer::Literal),
                    Value::EmptyListInitializer(EmptyListInitializer::Constructor),
                    Value::ListTemplate(Rc::default()),
                    Value::GlobalInitializer(0),
                ]
            };
            let distinct = make_non_null()
                .into_iter()
                .zip(make_non_null())
                .all(|(v1, v2)| {
                    let t1 = sample_tag(v1, 0xAA, tag_off);
                    let t2 = sample_tag(v2, 0x55, tag_off);
                    t1 == t2 && t1 != null_aa
                });
            distinct.then_some(null_aa)
        } else {
            None
        };

        let null_words = if null_tag.is_some() {
            let nb = sample_bytes_zero_pad(Value::Null);
            let words = [
                u64::from_ne_bytes(nb[0..8].try_into().ok()?),
                u64::from_ne_bytes(nb[8..16].try_into().ok()?),
            ];
            let mut raw = [0u8; 16];
            raw[0..8].copy_from_slice(&words[0].to_ne_bytes());
            raw[8..16].copy_from_slice(&words[1].to_ne_bytes());
            let reconstructed: Value = unsafe { std::ptr::read(raw.as_ptr().cast::<Value>()) };
            matches!(reconstructed, Value::Null).then_some(words)
        } else {
            None
        };

        Some(ValueNumJitLayout {
            tag_off,
            num_tag,
            f32_off,
            null_tag,
            num_zero_words,
            null_words,
        })
    })
}

/// Plain keys reuse their text node (and its cached hash). A rich key keeps
/// only its flattened string, so appearance and association indexes cannot
/// pin an interpolation tree after the original DM value is released.
#[derive(Clone, Debug)]
pub struct TextKey(Text);

impl TextKey {
    pub fn as_str(&self) -> &str { self.0.as_str() }

    pub(crate) fn as_text(&self) -> &Text {
        &self.0
    }
}

impl PartialEq for TextKey {
    fn eq(&self, other: &Self) -> bool { self.0.dm_eq(&other.0) }
}

impl Eq for TextKey {}

impl std::hash::Hash for TextKey {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u64(self.0.hash_u64());
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Key {
    Null,
    Num(u32),
    Text(TextKey),
    Ref(ObjId),
    DeletedSrc(ObjId),
    List(usize),
    Path(usize),
    Res(ResourceFile),
    Icon(ObjId),
    /// A proc path: owner type (none for global procs), name, global marker.
    Proc(Rc<ProcRef>),
    External(usize),
    Log,
    Global,
    LazyEmptyList,
    EmptyListInitializer(EmptyListInitializer),
    ListTemplate(Rc<ListTemplate>),
    GlobalInitializer(u32),
}

const _: () = assert!(std::mem::size_of::<Key>() == 16);

/// Borrowed view of a DM associative key so `Associations` reads, overwrites,
/// and removals avoid cloning `Text`/`Rc` keys.
#[derive(Clone, Copy)]
pub(crate) enum KeyRef<'a> {
    Null,
    Num(u32),
    Text(&'a Text),
    Ref(ObjId),
    DeletedSrc(ObjId),
    List(usize),
    Path(usize),
    Res(&'a ResourceFile),
    Icon(ObjId),
    Proc(&'a ProcRef),
    External(usize),
    Log,
    Global,
    LazyEmptyList,
    EmptyListInitializer(EmptyListInitializer),
    ListTemplate(&'a ListTemplate),
    GlobalInitializer(u32),
}

impl<'a> KeyRef<'a> {
    #[inline]
    pub(crate) fn from_value(v: &'a Value) -> Self {
        match v {
            Value::Null => Self::Null,
            Value::LazyEmptyList => Self::LazyEmptyList,
            Value::EmptyListInitializer(init) => Self::EmptyListInitializer(*init),
            Value::ListTemplate(t) => Self::ListTemplate(t),
            Value::GlobalInitializer(id) => Self::GlobalInitializer(*id),
            Value::Num(n) => Self::Num(num_key_bits(*n)),
            Value::Text(t) => Self::Text(t),
            Value::Ref(r) => Self::Ref(*r),
            Value::DeletedSrc(r) => Self::DeletedSrc(*r),
            Value::List(l) => Self::List(Rc::as_ptr(l) as usize),
            Value::Path(p) => Self::Path(p.index()),
            Value::Resource(r) => Self::Res(r),
            Value::Icon(id) => Self::Icon(*id),
            Value::WorldLog => Self::Log,
            Value::Global => Self::Global,
            Value::ProcRef(p) => Self::Proc(p),
            Value::External(r) => Self::External(Rc::as_ptr(r) as usize),
            Value::Pointer(p) => Self::List(Rc::as_ptr(p) as *const u8 as usize | 1),
        }
    }
}

impl Key {
    #[inline]
    pub(crate) fn as_key_ref(&self) -> KeyRef<'_> {
        match self {
            Key::Null => KeyRef::Null,
            Key::Num(n) => KeyRef::Num(*n),
            Key::Text(t) => KeyRef::Text(t.as_text()),
            Key::Ref(r) => KeyRef::Ref(*r),
            Key::DeletedSrc(r) => KeyRef::DeletedSrc(*r),
            Key::List(l) => KeyRef::List(*l),
            Key::Path(p) => KeyRef::Path(*p),
            Key::Res(r) => KeyRef::Res(r),
            Key::Icon(id) => KeyRef::Icon(*id),
            Key::Proc(p) => KeyRef::Proc(p),
            Key::External(r) => KeyRef::External(*r),
            Key::Log => KeyRef::Log,
            Key::Global => KeyRef::Global,
            Key::LazyEmptyList => KeyRef::LazyEmptyList,
            Key::EmptyListInitializer(init) => KeyRef::EmptyListInitializer(*init),
            Key::ListTemplate(t) => KeyRef::ListTemplate(t),
            Key::GlobalInitializer(id) => KeyRef::GlobalInitializer(*id),
        }
    }
}

impl PartialEq for KeyRef<'_> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::Null, Self::Null)
            | (Self::Log, Self::Log)
            | (Self::Global, Self::Global)
            | (Self::LazyEmptyList, Self::LazyEmptyList) => true,
            (Self::Num(a), Self::Num(b)) => a == b,
            (Self::Text(a), Self::Text(b)) => a.dm_eq(b),
            (Self::Ref(a), Self::Ref(b))
            | (Self::DeletedSrc(a), Self::DeletedSrc(b))
            | (Self::Icon(a), Self::Icon(b)) => a == b,
            (Self::List(a), Self::List(b))
            | (Self::Path(a), Self::Path(b))
            | (Self::External(a), Self::External(b)) => a == b,
            (Self::Res(a), Self::Res(b)) => a == b,
            (Self::Proc(a), Self::Proc(b)) => std::ptr::eq(a, b) || a == b,
            (Self::EmptyListInitializer(a), Self::EmptyListInitializer(b)) => a == b,
            (Self::ListTemplate(a), Self::ListTemplate(b)) => a == b,
            (Self::GlobalInitializer(a), Self::GlobalInitializer(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for KeyRef<'_> {}

impl std::hash::Hash for KeyRef<'_> {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Self::Null => state.write_u8(0),
            Self::Num(n) => {
                state.write_u8(1);
                state.write_u32(*n);
            }
            Self::Text(t) => {
                state.write_u8(2);
                state.write_u64(t.hash_u64());
            }
            Self::Ref(id) => {
                state.write_u8(3);
                state.write_u32(id.0);
            }
            Self::DeletedSrc(id) => {
                state.write_u8(4);
                state.write_u32(id.0);
            }
            Self::List(p) => {
                state.write_u8(5);
                state.write_usize(*p);
            }
            Self::Path(p) => {
                state.write_u8(6);
                state.write_usize(*p);
            }
            Self::Res(r) => {
                state.write_u8(7);
                r.hash(state);
            }
            Self::Icon(id) => {
                state.write_u8(8);
                state.write_u32(id.0);
            }
            Self::Proc(p) => {
                state.write_u8(9);
                p.hash(state);
            }
            Self::External(p) => {
                state.write_u8(10);
                state.write_usize(*p);
            }
            Self::Log => state.write_u8(11),
            Self::Global => state.write_u8(12),
            Self::LazyEmptyList => state.write_u8(13),
            Self::EmptyListInitializer(init) => {
                state.write_u8(14);
                init.hash(state);
            }
            Self::GlobalInitializer(id) => {
                state.write_u8(15);
                id.hash(state);
            }
            Self::ListTemplate(t) => {
                state.write_u8(16);
                t.hash(state);
            }
        }
    }
}

impl std::hash::Hash for Key {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_key_ref().hash(state);
    }
}

impl Key {
    #[inline(always)]
    fn eq_key_ref(&self, kr: KeyRef<'_>) -> bool {
        match (self, kr) {
            (Key::Text(a), KeyRef::Text(b)) => a.as_text().dm_eq(b),
            (Key::Ref(a), KeyRef::Ref(b)) => *a == b,
            (Key::Num(a), KeyRef::Num(b)) => *a == b,
            (Key::Path(a), KeyRef::Path(b)) => *a == b,
            _ => self.as_key_ref() == kr,
        }
    }
}

const ASSOC_HASH_MIX: u64 = 0x9e37_79b9_7f4a_7c15;

#[inline(always)]
fn finalize_assoc_hash(h: u64) -> u64 {
    let h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let h = h ^ (h >> 27);
    if h == 0 { 1 } else { h }
}

#[inline]
fn hash_key_ref(kr: KeyRef<'_>) -> u64 {
    match kr {
        KeyRef::Text(t) => t.hash_u64(),
        KeyRef::Ref(id) => finalize_assoc_hash((u64::from(id.0) << 4) | 3),
        KeyRef::Num(n) => finalize_assoc_hash((u64::from(n) << 4) | 1),
        KeyRef::Path(p) => finalize_assoc_hash(((p as u64) << 4) | 6),
        KeyRef::Null => finalize_assoc_hash(0x10),
        KeyRef::DeletedSrc(id) => finalize_assoc_hash((u64::from(id.0) << 4) | 4),
        KeyRef::List(p) => finalize_assoc_hash((p as u64).rotate_right(3) ^ 5u64.wrapping_mul(ASSOC_HASH_MIX)),
        KeyRef::Icon(id) => finalize_assoc_hash((u64::from(id.0) << 4) | 8),
        KeyRef::External(p) => finalize_assoc_hash((p as u64).rotate_right(3) ^ 10u64.wrapping_mul(ASSOC_HASH_MIX)),
        KeyRef::Log => finalize_assoc_hash(0x1b),
        KeyRef::Global => finalize_assoc_hash(0x1c),
        KeyRef::LazyEmptyList => finalize_assoc_hash(0x1d),
        KeyRef::EmptyListInitializer(init) => finalize_assoc_hash(0x20 + init as u64),
        KeyRef::GlobalInitializer(id) => finalize_assoc_hash(0x22 + u64::from(id)),
        KeyRef::Res(_) | KeyRef::Proc(_) | KeyRef::ListTemplate(_) => hash_key_ref_cold(kr),
    }
}

#[cold]
fn hash_key_ref_cold(kr: KeyRef<'_>) -> u64 {
    use std::hash::{BuildHasher, Hash, Hasher};
    const STATE: foldhash::fast::FixedState = foldhash::fast::FixedState::with_seed(ASSOC_HASH_MIX);
    let mut h = STATE.build_hasher();
    kr.hash(&mut h);
    let v = h.finish();
    if v == 0 { 1 } else { v }
}

/// Flat hash-tagged open-addressed association table with zero-vtable borrowed
/// lookups (`KeyRef`), cached `Text::hash_u64()`, and tombstone-free backward-shift deletion.
#[derive(Clone, Debug)]
struct AssocTable {
    hashes: Box<[u64]>,
    entries: Box<[(Key, Value)]>,
    len: usize,
}

impl AssocTable {
    fn with_capacity(min_entries: usize) -> Self {
        let cap = ((min_entries * 10) / 7 + 1).next_power_of_two().max(16);
        Self {
            hashes: vec![0u64; cap].into_boxed_slice(),
            entries: vec![(Key::Null, Value::Null); cap].into_boxed_slice(),
            len: 0,
        }
    }

    #[inline]
    fn len(&self) -> usize {
        self.len
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    fn capacity(&self) -> usize {
        self.hashes.len()
    }

    #[inline]
    fn get_key_ref(&self, kr: KeyRef<'_>) -> Option<&Value> {
        let h = hash_key_ref(kr);
        let mask = self.hashes.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            // SAFETY: `self.hashes.len()` is a power of two and equals `self.entries.len()`.
            let sh = unsafe { *self.hashes.get_unchecked(idx) };
            if sh == 0 {
                return None;
            }
            if sh == h {
                let (ek, ev) = unsafe { self.entries.get_unchecked(idx) };
                if ek.eq_key_ref(kr) {
                    return Some(ev);
                }
            }
            idx = (idx + 1) & mask;
        }
    }

    #[inline]
    fn get_mut_key_ref(&mut self, kr: KeyRef<'_>) -> Option<&mut Value> {
        let h = hash_key_ref(kr);
        let mask = self.hashes.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            // SAFETY: `self.hashes.len()` is a power of two and equals `self.entries.len()`.
            let sh = unsafe { *self.hashes.get_unchecked(idx) };
            if sh == 0 {
                return None;
            }
            if sh == h {
                let matched = unsafe { self.entries.get_unchecked(idx).0.eq_key_ref(kr) };
                if matched {
                    return Some(unsafe { &mut self.entries.get_unchecked_mut(idx).1 });
                }
            }
            idx = (idx + 1) & mask;
        }
    }

    #[inline]
    fn replace_existing(&mut self, kr: KeyRef<'_>, v: Value) -> Result<Value, Value> {
        let h = hash_key_ref(kr);
        let mask = self.hashes.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            // SAFETY: `self.hashes.len()` is a power of two and equals `self.entries.len()`.
            let sh = unsafe { *self.hashes.get_unchecked(idx) };
            if sh == 0 {
                return Err(v);
            }
            if sh == h {
                let (ek, ev) = unsafe { self.entries.get_unchecked_mut(idx) };
                if ek.eq_key_ref(kr) {
                    return Ok(std::mem::replace(ev, v));
                }
            }
            idx = (idx + 1) & mask;
        }
    }

    #[inline]
    fn upsert_value(&mut self, key: &Value, value: Value) -> Option<Value> {
        let kr = KeyRef::from_value(key);
        let h = hash_key_ref(kr);
        let mask = self.hashes.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            // SAFETY: `self.hashes.len()` is a power of two and equals `self.entries.len()`.
            let sh = unsafe { *self.hashes.get_unchecked(idx) };
            if sh == 0 {
                let owned_key = key.key();
                if (self.len + 1) * 10 >= self.hashes.len() * 7 {
                    self.grow();
                    self.insert_prehashed(h, owned_key, value);
                } else {
                    unsafe {
                        *self.hashes.get_unchecked_mut(idx) = h;
                        *self.entries.get_unchecked_mut(idx) = (owned_key, value);
                    }
                    self.len += 1;
                }
                return None;
            }
            if sh == h {
                let (ek, ev) = unsafe { self.entries.get_unchecked_mut(idx) };
                if ek.eq_key_ref(kr) {
                    return Some(std::mem::replace(ev, value));
                }
            }
            idx = (idx + 1) & mask;
        }
    }

    fn insert(&mut self, key: Key, value: Value) -> Option<Value> {
        if (self.len + 1) * 10 >= self.hashes.len() * 7 {
            self.grow();
        }
        let h = hash_key_ref(key.as_key_ref());
        let mask = self.hashes.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            let sh = self.hashes[idx];
            if sh == 0 {
                self.hashes[idx] = h;
                self.entries[idx] = (key, value);
                self.len += 1;
                return None;
            }
            if sh == h && self.entries[idx].0 == key {
                return Some(std::mem::replace(&mut self.entries[idx].1, value));
            }
            idx = (idx + 1) & mask;
        }
    }

    fn insert_prehashed(&mut self, h: u64, key: Key, value: Value) {
        let mask = self.hashes.len() - 1;
        let mut idx = (h as usize) & mask;
        while self.hashes[idx] != 0 {
            idx = (idx + 1) & mask;
        }
        self.hashes[idx] = h;
        self.entries[idx] = (key, value);
        self.len += 1;
    }

    #[cold]
    fn grow(&mut self) {
        let new_cap = (self.hashes.len() * 2).max(16);
        let mut next = Self {
            hashes: vec![0u64; new_cap].into_boxed_slice(),
            entries: vec![(Key::Null, Value::Null); new_cap].into_boxed_slice(),
            len: 0,
        };
        for (i, &h) in self.hashes.iter().enumerate() {
            if h != 0 {
                let (k, v) = std::mem::replace(&mut self.entries[i], (Key::Null, Value::Null));
                next.insert_prehashed(h, k, v);
            }
        }
        *self = next;
    }

    fn remove_key_ref(&mut self, kr: KeyRef<'_>) -> Option<Value> {
        let h = hash_key_ref(kr);
        let mask = self.hashes.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            let sh = self.hashes[idx];
            if sh == 0 {
                return None;
            }
            if sh == h && self.entries[idx].0.eq_key_ref(kr) {
                let removed = std::mem::replace(&mut self.entries[idx], (Key::Null, Value::Null)).1;
                self.len -= 1;
                let mut hole = idx;
                let mut next = (hole + 1) & mask;
                loop {
                    let nh = self.hashes[next];
                    if nh == 0 {
                        self.hashes[hole] = 0;
                        break;
                    }
                    let ideal = (nh as usize) & mask;
                    let dist_next = next.wrapping_sub(ideal) & mask;
                    let dist_hole = hole.wrapping_sub(ideal) & mask;
                    if dist_hole < dist_next {
                        self.hashes[hole] = nh;
                        self.entries[hole] = std::mem::replace(&mut self.entries[next], (Key::Null, Value::Null));
                        hole = next;
                    }
                    next = (next + 1) & mask;
                }
                return Some(removed);
            }
            idx = (idx + 1) & mask;
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&Key, &Value)> {
        self.hashes
            .iter()
            .zip(self.entries.iter())
            .filter_map(|(&h, (k, v))| (h != 0).then_some((k, v)))
    }
}

/// Pre-indexed key set for `datum.vars`, `list.vars`, and `global.vars`
/// proxies so `"k" in O.vars` is O(1) without cloning names or scanning.
#[derive(Debug)]
pub struct VarsKeyIndex {
    items: Rc<[Value]>,
    /// Open-addressed hash table: `(text_hash_u64, item_index)`. `0` hash = empty.
    slots: Box<[(u64, u32)]>,
}

impl VarsKeyIndex {
    pub fn new(items: Vec<Value>) -> Self {
        let cap = (items.len() * 2).next_power_of_two().max(8);
        let mask = cap - 1;
        let mut slots = vec![(0u64, 0u32); cap].into_boxed_slice();
        for (idx, item) in items.iter().enumerate() {
            if let Value::Text(t) = item {
                let h = t.hash_u64();
                let mut pos = (h as usize) & mask;
                while slots[pos].0 != 0 {
                    pos = (pos + 1) & mask;
                }
                slots[pos] = (h, idx as u32);
            }
        }
        Self {
            items: Rc::from(items),
            slots,
        }
    }

    #[inline]
    pub fn items(&self) -> &[Value] {
        &self.items
    }

    #[inline]
    pub fn items_rc(&self) -> Rc<[Value]> {
        self.items.clone()
    }

    #[inline]
    pub fn contains_text(&self, needle: &Text) -> bool {
        let h = needle.hash_u64();
        let mask = self.slots.len() - 1;
        let mut pos = (h as usize) & mask;
        loop {
            let (sh, idx) = self.slots[pos];
            if sh == 0 {
                return false;
            }
            if sh == h {
                if let Value::Text(t) = &self.items[idx as usize] {
                    if t.same_node(needle) || t.dm_eq(needle) {
                        return true;
                    }
                }
            }
            pos = (pos + 1) & mask;
        }
    }
}

#[derive(Default, Debug)]
pub struct DmList {
    storage: ListStorage,
}

#[derive(Default, Debug)]
pub struct ListStorage {
    pub items: smallvec::SmallVec<[Value; 1]>,
    pub assoc: Associations,
    properties: Option<Box<ListProperties>>,
}

/// Most lists only need their items and associations. Allocate the flags and
/// owner ID together for live views, argument lists and alists.
#[derive(Debug)]
pub struct ListProperties {
    /// `alist()`: numbers index by key, not position.
    pub alist: bool,
    /// True if this `/alist` may contain `Value::Ref(_)` keys that need dead-ref pruning.
    pub has_ref_keys: bool,
    /// A live view of global variables.
    pub global_vars: bool,
    owner_kind: ListOwner,
    has_args_of: bool,
    other_owners_mask: u16,
    owner_id: u32,
    /// Last `Vm::obj_del_epoch` at which this `/alist` was confirmed free of dead `Value::Ref` keys.
    pub pruned_del_epoch: u64,
    numeric_sum: Option<f32>,
    view_watchers: Option<Box<ListWatchers>>,
    iter_snap: Option<(Rc<[Value]>, bool)>,
    live_iter_snap: Option<std::rc::Weak<LiveIterDetach>>,
    extra: Option<Box<ListSpecial>>,
}

/// Shared Copy-on-Write detach handle held by active plain-list iterators in `vm_exec`.
/// On the first mutation to the list while an iterator is live, `DmList` snapshots
/// `items` once into `snap` and flips `detached = true`. When no mutation occurs,
/// zero snapshot allocation or element cloning happens.
#[derive(Debug, Default)]
pub(crate) struct LiveIterDetach {
    detached: std::cell::Cell<bool>,
    snap: RefCell<Option<Rc<[Value]>>>,
}

impl LiveIterDetach {
    #[inline(always)]
    pub(crate) fn is_detached(&self) -> bool {
        self.detached.get()
    }

    #[inline]
    pub(crate) fn take_snap(&self) -> Option<Rc<[Value]>> {
        self.snap.borrow().clone()
    }

    #[cold]
    fn detach_with(&self, items: &[Value]) {
        let mut guard = self.snap.borrow_mut();
        if guard.is_none() {
            *guard = Some(Rc::from(items));
            self.detached.set(true);
        }
    }
}

impl Default for ListProperties {
    fn default() -> Self {
        Self {
            alist: false,
            // Conservative default so raw `lm.alist = true` on a populated list
            // cannot skip dead-ref pruning until explicitly pruned or initialized.
            has_ref_keys: true,
            global_vars: false,
            owner_kind: ListOwner::None,
            has_args_of: false,
            other_owners_mask: 0,
            owner_id: 0,
            pruned_del_epoch: 0,
            numeric_sum: None,
            view_watchers: None,
            iter_snap: None,
            live_iter_snap: None,
            extra: None,
        }
    }
}

/// A proof can depend on several aliased lists. Any mutable access invalidates
/// the whole proof, including native edits to the item vector. A dead list
/// invalidates its proofs as well. Ordinary lists allocate no watcher state.
#[derive(Debug, Default)]
struct ListWatchers(Vec<std::rc::Weak<std::cell::Cell<bool>>>, smallvec::SmallVec<[ObjId; 2]>);

impl Drop for ListWatchers {
    fn drop(&mut self) {
        for watcher in self.0.drain(..).filter_map(|w| w.upgrade()) {
            watcher.set(false);
        }
        self.1.drain(..).for_each(crate::interp::note_changed);
    }
}

impl DmList {
    pub fn type_path(&self) -> &'static str {
        if self.alist { "/alist" } else { "/list" }
    }

    fn uncached_values_sum(&self) -> f32 {
        let entries = match self.assoc.0.as_deref() {
            None => return std::iter::empty::<f32>().sum(),
            Some(AssocStorage::One(entry)) => std::slice::from_ref(entry),
            Some(AssocStorage::Small(entries)) => entries.as_slice(),
            Some(AssocStorage::Table(_) | AssocStorage::Membership(_)) => {
                let mut seen = HashSet::default();
                return self.items.iter().filter_map(|item| {
                    let key = item.key();
                    let Value::Num(n) = self.assoc.get(&key)? else { return None };
                    seen.insert(key).then_some(*n)
                }).sum();
            }
        };
        const _: () = assert!(Associations::SMALL_LIMIT <= u8::BITS as usize);
        let mut seen = 0u8;
        self.items.iter().filter_map(|item| {
            let kr = KeyRef::from_value(item);
            let i = entries.iter().position(|(k, _)| k.as_key_ref() == kr)?;
            let bit = 1u8 << i;
            if seen & bit != 0 { return None; }
            seen |= bit;
            match entries[i].1 { Value::Num(n) => Some(n), _ => None }
        }).sum()
    }

    pub(crate) fn watch_items(&mut self, valid: &Rc<std::cell::Cell<bool>>) {
        let props = self.storage.properties.get_or_insert_with(Default::default);
        let watchers = &mut props.view_watchers.get_or_insert_with(Default::default).0;
        if watchers.len() == watchers.capacity() {
            watchers.retain(|w| w.upgrade().is_some_and(|v| v.get()));
        }
        watchers.push(Rc::downgrade(valid));
    }

    /// The next change to the list counts as a change to `owner`.
    /// False when too many share the list to be told one by one.
    pub(crate) fn watch_owner(&mut self, owner: ObjId) -> bool {
        const MAX_OWNERS: usize = 16;
        let props = self.storage.properties.get_or_insert_with(Default::default);
        let owners = &mut props.view_watchers.get_or_insert_with(Default::default).1;
        if owners.contains(&owner) { return true; }
        if owners.len() == MAX_OWNERS { return false; }
        owners.push(owner);
        true
    }

    pub(crate) fn entries_mut(&mut self) -> (&mut smallvec::SmallVec<[Value; 1]>, &mut Associations) {
        let storage = std::ops::DerefMut::deref_mut(self);
        (&mut storage.items, &mut storage.assoc)
    }

    /// Mutable access to `ListStorage` that clears view/sum/iter caches while
    /// preserving `/alist` dead-ref tracking (`has_ref_keys`, `pruned_del_epoch`).
    /// Callers must maintain `has_ref_keys` / `pruned_del_epoch` if inserting new keys.
    #[inline]
    fn storage_mut_keep_alist(&mut self) -> &mut ListStorage {
        if let Some(props) = &mut self.storage.properties {
            if let Some(weak) = props.live_iter_snap.take() {
                if let Some(handle) = weak.upgrade() {
                    handle.detach_with(&self.storage.items);
                }
            }
            props.view_watchers = None;
            props.numeric_sum = None;
            props.iter_snap = None;
        }
        &mut self.storage
    }

    /// Push one value onto a plain list in-place, invalidating caches/watchers/live-iters
    /// if `properties` is present. Returns `Err(val)` untouched for alists or hooked proxies.
    #[inline(always)]
    pub(crate) fn try_push_plain(&mut self, val: Value) -> Result<(), Value> {
        if self.storage.properties.is_none() {
            self.storage.items.push(val);
            return Ok(());
        }
        if !self.is_plain() {
            return Err(val);
        }
        self.items.push(val);
        Ok(())
    }

    /// Attach a Copy-on-Write live-iterator handle without disturbing `view_watchers`,
    /// `numeric_sum`, or `iter_snap`. Multiple nested loops share one detach handle.
    #[inline]
    pub(crate) fn attach_live_iter(&mut self) -> Rc<LiveIterDetach> {
        let props = self.storage.properties.get_or_insert_with(Default::default);
        if let Some(existing) = props.live_iter_snap.as_ref().and_then(|w| w.upgrade()) {
            return existing;
        }
        let handle = Rc::new(LiveIterDetach::default());
        props.live_iter_snap = Some(Rc::downgrade(&handle));
        handle
    }

    /// Move `items` out into a `Vec<Value>` for read-only Cranelift JIT access without
    /// disturbing `view_watchers`, `numeric_sum`, `iter_snap`, or `live_iter_snap`.
    /// Returns `Some((vec, assoc_is_empty))` if plain, or `None` for alists / hooked lists.
    #[cfg(feature = "jit")]
    #[inline]
    pub(crate) fn jit_take_items_for_read(&mut self) -> Option<(Vec<Value>, bool)> {
        if !self.is_plain() {
            return None;
        }
        let assoc_empty = self.storage.assoc.is_empty();
        let vec = std::mem::take(&mut self.storage.items).into_vec();
        Some((vec, assoc_empty))
    }

    /// Move `items` out into a `Vec<Value>` for mutating Cranelift JIT access, firing
    /// `DerefMut` invalidation (`view_watchers`, `numeric_sum`, `iter_snap`, `live_iter_snap`)
    /// BEFORE taking ownership of `items`.
    #[cfg(feature = "jit")]
    #[inline]
    pub(crate) fn jit_take_items_for_write(&mut self) -> Option<(Vec<Value>, bool)> {
        if !self.is_plain() {
            return None;
        }
        let storage = std::ops::DerefMut::deref_mut(self);
        let assoc_empty = storage.assoc.is_empty();
        let vec = std::mem::take(&mut storage.items).into_vec();
        Some((vec, assoc_empty))
    }

    /// Restore a checked-out `Vec<Value>` back into `items` without disturbing `properties`.
    #[cfg(feature = "jit")]
    #[inline]
    pub(crate) fn jit_restore_items_raw(&mut self, vec: Vec<Value>) {
        self.storage.items = smallvec::SmallVec::from_vec(vec);
    }

    #[inline]
    pub(crate) fn init_alist(&mut self, has_ref_keys: bool, pruned_del_epoch: u64) {
        let props = self.storage.properties.get_or_insert_with(Default::default);
        props.alist = true;
        props.has_ref_keys = has_ref_keys;
        props.pruned_del_epoch = pruned_del_epoch;
    }

    /// Record the result of a dead-ref check without invalidating view/iter/sum caches.
    #[inline]
    pub(crate) fn mark_alist_pruned(&mut self, has_ref_keys: bool, del_epoch: u64) {
        if let Some(props) = &mut self.storage.properties {
            props.has_ref_keys = has_ref_keys;
            props.pruned_del_epoch = del_epoch;
        }
    }

    #[inline]
    pub(crate) fn clear_alist_if_empty(&mut self, del_epoch: u64) {
        if self.storage.items.is_empty() {
            if let Some(props) = &mut self.storage.properties {
                if props.alist {
                    props.has_ref_keys = false;
                    props.pruned_del_epoch = del_epoch;
                }
            }
        }
    }

    #[inline]
    pub(crate) fn cached_iter_snap_ref(&self) -> Option<&(Rc<[Value]>, bool)> {
        self.storage.properties.as_deref().and_then(|p| p.iter_snap.as_ref())
    }

    /// Snapshot iteration order into a shared slice cached on this list until
    /// its next mutation, without disturbing `view_watchers` or `numeric_sum`.
    pub(crate) fn cache_iter_snap(&mut self) -> (Rc<[Value]>, bool) {
        if let Some(cached) = self.storage.properties.as_deref().and_then(|p| p.iter_snap.as_ref()) {
            return cached.clone();
        }
        let snap: Rc<[Value]> = if !self.storage.alist {
            Rc::from(self.storage.items.as_slice())
        } else {
            Rc::from(self.iter_order())
        };
        let has_gc = snap.iter().any(Value::is_gc);
        self.storage
            .properties
            .get_or_insert_with(Default::default)
            .iter_snap = Some((snap.clone(), has_gc));
        (snap, has_gc)
    }

    pub(crate) fn iter_order_into(&self, out: &mut Vec<Value>) {
        out.extend(self.items.iter().cloned());
        if self.alist {
            out.sort_by(alist_key_cmp);
        }
    }
}

impl std::ops::Deref for DmList {
    type Target = ListStorage;
    fn deref(&self) -> &Self::Target { &self.storage }
}

impl std::ops::DerefMut for DmList {
    fn deref_mut(&mut self) -> &mut Self::Target {
        if let Some(props) = &mut self.storage.properties {
            if let Some(weak) = props.live_iter_snap.take() {
                if let Some(handle) = weak.upgrade() {
                    handle.detach_with(&self.storage.items);
                }
            }
            props.view_watchers = None;
            props.numeric_sum = None;
            props.iter_snap = None;
            if props.alist {
                props.has_ref_keys = true;
                props.pruned_del_epoch = 0;
            }
        }
        &mut self.storage
    }
}

impl std::ops::Deref for ListStorage {
    type Target = ListProperties;

    fn deref(&self) -> &Self::Target {
        const PLAIN: &ListProperties = &ListProperties {
            alist: false,
            has_ref_keys: false,
            global_vars: false,
            owner_kind: ListOwner::None,
            has_args_of: false,
            other_owners_mask: 0,
            owner_id: 0,
            pruned_del_epoch: 0,
            numeric_sum: None,
            view_watchers: None,
            iter_snap: None,
            live_iter_snap: None,
            extra: None,
        };
        self.properties.as_deref().unwrap_or(PLAIN)
    }
}

impl std::ops::DerefMut for ListStorage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.properties.get_or_insert_with(Default::default)
    }
}

/// Allocate on first insertion. Copies can share the table until either list writes.
#[derive(Default, Debug, Clone)]
pub struct Associations(Option<Rc<AssocStorage>>);

#[derive(Clone, Debug)]
enum AssocStorage {
    One((Key, Value)),
    Small(Vec<(Key, Value)>),
    Table(Box<AssocTable>),
    Membership(Box<Membership>),
}

/// Type and object membership lists often map every key to the same number.
/// Keep the original item order in DmList. Only the lookup index is compact.
#[derive(Clone, Debug)]
struct Membership {
    objects: bool,
    keys: HashSet<u32>,
    value: Value,
}

impl Membership {
    fn index(objects: bool, key: &Key) -> Option<u32> {
        Self::index_ref(objects, key.as_key_ref())
    }

    #[inline]
    fn index_ref(objects: bool, key: KeyRef<'_>) -> Option<u32> {
        match (objects, key) {
            (true, KeyRef::Ref(id)) => Some(id.0),
            (false, KeyRef::Path(i)) => u32::try_from(i).ok(),
            _ => None,
        }
    }

    fn same_scalar(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
            (Value::Null, Value::Null) => true,
            _ => false,
        }
    }

    fn from_pairs(pairs: &[(Key, Value)], key: &Key, value: &Value) -> Option<Self> {
        let objects = matches!(key, Key::Ref(_));
        let index = Self::index(objects, key)?;
        if !pairs.iter().all(|(k, v)| Self::index(objects, k).is_some() && Self::same_scalar(v, value)) {
            return None;
        }
        let mut keys = HashSet::with_capacity_and_hasher(pairs.len() + 1, Default::default());
        keys.extend(pairs.iter().map(|(k, _)| Self::index(objects, k).unwrap()));
        keys.insert(index);
        Some(Self { objects, keys, value: value.clone() })
    }

    fn expand(&self) -> AssocTable {
        let mut table = AssocTable::with_capacity(self.keys.len() + 1);
        for &i in &self.keys {
            let key = if self.objects { Key::Ref(ObjId(i)) } else { Key::Path(i as usize) };
            table.insert(key, self.value.clone());
        }
        table
    }
}

impl Associations {
    const SMALL_LIMIT: usize = 8;

    pub fn get(&self, key: &Key) -> Option<&Value> {
        self.get_key_ref(key.as_key_ref())
    }

    #[inline]
    pub fn get_value(&self, k: &Value) -> Option<&Value> {
        self.get_key_ref(KeyRef::from_value(k))
    }

    #[inline]
    fn get_key_ref(&self, key: KeyRef<'_>) -> Option<&Value> {
        match self.0.as_deref()? {
            AssocStorage::One((k, v)) => (k.as_key_ref() == key).then_some(v),
            AssocStorage::Small(entries) => entries.iter().find(|(k, _)| k.as_key_ref() == key).map(|(_, v)| v),
            AssocStorage::Table(map) => map.get_key_ref(key),
            AssocStorage::Membership(set) => set.keys.contains(&Membership::index_ref(set.objects, key)?).then_some(&set.value),
        }
    }

    pub fn contains_key(&self, key: &Key) -> bool { self.get(key).is_some() }

    #[inline]
    pub fn contains_value(&self, k: &Value) -> bool { self.get_value(k).is_some() }

    /// Overwrite an existing association value without cloning `Key` / `Rc` nodes.
    /// Returns `Ok(old)` if `k` already existed, or `Err(v)` untouched if `k` is absent.
    #[inline]
    pub fn replace_existing(&mut self, k: &Value, v: Value) -> Result<Value, Value> {
        let Some(shared) = &self.0 else {
            return Err(v);
        };
        let kr = KeyRef::from_value(k);
        // Avoid cloning a shared table when the key is absent.
        if Rc::strong_count(shared) > 1 && self.get_key_ref(kr).is_none() {
            return Err(v);
        }
        let storage = Rc::make_mut(self.0.as_mut().unwrap());
        match storage {
            AssocStorage::One((ek, ev)) => {
                if ek.as_key_ref() == kr {
                    Ok(std::mem::replace(ev, v))
                } else {
                    Err(v)
                }
            }
            AssocStorage::Small(entries) => {
                if let Some((_, ev)) = entries.iter_mut().find(|(ek, _)| ek.as_key_ref() == kr) {
                    Ok(std::mem::replace(ev, v))
                } else {
                    Err(v)
                }
            }
            AssocStorage::Table(map) => map.replace_existing(kr, v),
            AssocStorage::Membership(set) => {
                let Some(i) = Membership::index_ref(set.objects, kr) else {
                    return Err(v);
                };
                if !set.keys.contains(&i) {
                    return Err(v);
                }
                if Membership::same_scalar(&set.value, &v) {
                    return Ok(set.value.clone());
                }
                let mut map = set.expand();
                let old = map.insert(k.key(), v).unwrap();
                *storage = AssocStorage::Table(Box::new(map));
                Ok(old)
            }
        }
    }

    /// Single-lookup in-place numeric update for an existing `Value::Num` association.
    /// Returns `Some(new_val)` on hit, leaving storage untouched (`None`) on miss,
    /// non-`Num`, or uniform `Membership` storage.
    #[inline]
    pub fn try_update_num_existing(&mut self, k: &Value, op: impl FnOnce(f32) -> f32) -> Option<f32> {
        let shared = self.0.as_ref()?;
        let kr = KeyRef::from_value(k);
        if Rc::strong_count(shared) > 1 {
            if !matches!(self.get_key_ref(kr), Some(Value::Num(_))) {
                return None;
            }
        } else if matches!(shared.as_ref(), AssocStorage::Membership(_)) {
            return None;
        }
        match Rc::make_mut(self.0.as_mut().unwrap()) {
            AssocStorage::One((ek, ev)) => {
                if ek.as_key_ref() == kr {
                    if let Value::Num(n) = ev {
                        let next = op(*n);
                        *n = next;
                        return Some(next);
                    }
                }
                None
            }
            AssocStorage::Small(entries) => {
                for (ek, ev) in entries.iter_mut() {
                    if ek.as_key_ref() == kr {
                        if let Value::Num(n) = ev {
                            let next = op(*n);
                            *n = next;
                            return Some(next);
                        }
                        return None;
                    }
                }
                None
            }
            AssocStorage::Table(map) => {
                if let Some(Value::Num(n)) = map.get_mut_key_ref(kr) {
                    let next = op(*n);
                    *n = next;
                    return Some(next);
                }
                None
            }
            AssocStorage::Membership(_) => None,
        }
    }

    pub fn remove_value(&mut self, k: &Value) -> Option<Value> {
        self.remove_key_ref(KeyRef::from_value(k))
    }

    fn remove_key_ref(&mut self, key: KeyRef<'_>) -> Option<Value> {
        let shared = self.0.as_mut()?;
        if let AssocStorage::One((k, _)) = shared.as_ref() {
            if k.as_key_ref() != key { return None; }
            let AssocStorage::One((_, v)) = Rc::unwrap_or_clone(self.0.take().unwrap()) else { unreachable!() };
            return Some(v);
        }
        // A missing key in a shared copy is a read; avoid copying the entire table.
        if Rc::strong_count(shared) > 1 && self.get_key_ref(key).is_none() { return None; }
        let (removed, empty) = match Rc::make_mut(self.0.as_mut().unwrap()) {
            AssocStorage::Small(v) => {
                let pos = v.iter().position(|(k, _)| k.as_key_ref() == key)?;
                (v.swap_remove(pos).1, v.is_empty())
            }
            AssocStorage::Table(map) => (map.remove_key_ref(key)?, map.is_empty()),
            AssocStorage::Membership(set) => {
                let removed = Membership::index_ref(set.objects, key)
                    .filter(|i| set.keys.remove(i)).map(|_| set.value.clone());
                (removed?, set.keys.is_empty())
            }
            AssocStorage::One(_) => unreachable!(),
        };
        if empty { self.0 = None; }
        Some(removed)
    }

    pub fn is_empty(&self) -> bool { self.0.is_none() }

    pub fn len(&self) -> usize {
        match self.0.as_deref() {
            None => 0,
            Some(AssocStorage::One(_)) => 1,
            Some(AssocStorage::Small(v)) => v.len(),
            Some(AssocStorage::Table(map)) => map.len(),
            Some(AssocStorage::Membership(set)) => set.keys.len(),
        }
    }

    /// Single-probe upsert by borrowed `&Value` key: overwrites in place without cloning
    /// `Key`/`TextKey` on hit, or inserts directly at the empty slot found on miss.
    #[inline]
    pub fn upsert_value(&mut self, k: &Value, v: Value) -> Option<Value> {
        let Some(shared) = &mut self.0 else {
            self.0 = Some(Rc::new(AssocStorage::One((k.key(), v))));
            return None;
        };
        let kr = KeyRef::from_value(k);
        // Avoid cloning a shared Membership when writing the same scalar to an existing key.
        if Rc::strong_count(shared) > 1 {
            if let AssocStorage::Membership(set) = shared.as_ref() {
                if let Some(i) = Membership::index_ref(set.objects, kr) {
                    if set.keys.contains(&i) && Membership::same_scalar(&set.value, &v) {
                        return Some(set.value.clone());
                    }
                }
            }
        }
        let storage = Rc::make_mut(shared);
        match storage {
            AssocStorage::One((ek, ev)) => {
                if ek.eq_key_ref(kr) {
                    return Some(std::mem::replace(ev, v));
                }
                let first = std::mem::replace(storage, AssocStorage::Small(Vec::new()));
                let AssocStorage::One(first) = first else { unreachable!() };
                *storage = AssocStorage::Small(vec![first, (k.key(), v)]);
            }
            AssocStorage::Small(entries) => {
                if let Some((_, old)) = entries.iter_mut().find(|(ek, _)| ek.eq_key_ref(kr)) {
                    return Some(std::mem::replace(old, v));
                }
                let owned_key = k.key();
                if entries.len() < Self::SMALL_LIMIT {
                    if matches!(entries.len(), 4 | 6) && entries.len() == entries.capacity() {
                        entries.reserve_exact(2);
                    }
                    entries.push((owned_key, v));
                } else if let Some(set) = Membership::from_pairs(entries, &owned_key, &v) {
                    *storage = AssocStorage::Membership(Box::new(set));
                } else {
                    let mut map = AssocTable::with_capacity(entries.len() + 1);
                    for (ek, ev) in entries.drain(..) {
                        map.insert(ek, ev);
                    }
                    map.insert(owned_key, v);
                    *storage = AssocStorage::Table(Box::new(map));
                }
            }
            AssocStorage::Table(map) => return map.upsert_value(k, v),
            AssocStorage::Membership(set) => {
                if let Some(i) = Membership::index_ref(set.objects, kr) {
                    if Membership::same_scalar(&set.value, &v) {
                        return (!set.keys.insert(i)).then(|| set.value.clone());
                    }
                }
                let mut map = set.expand();
                let old = map.upsert_value(k, v);
                *storage = AssocStorage::Table(Box::new(map));
                return old;
            }
        }
        None
    }

    pub fn insert(&mut self, key: Key, value: Value) -> Option<Value> {
        let Some(shared) = &mut self.0 else {
            self.0 = Some(Rc::new(AssocStorage::One((key, value))));
            return None;
        };
        let storage = Rc::make_mut(shared);
        match storage {
            AssocStorage::One((k, v)) if *k == key => return Some(std::mem::replace(v, value)),
            AssocStorage::One(_) => {
                let first = std::mem::replace(storage, AssocStorage::Small(Vec::new()));
                let AssocStorage::One(first) = first else { unreachable!() };
                *storage = AssocStorage::Small(vec![first, (key, value)]);
            }
            AssocStorage::Small(entries) => {
                if let Some((_, old)) = entries.iter_mut().find(|(k, _)| k == &key) {
                    return Some(std::mem::replace(old, value));
                }
                if entries.len() < Self::SMALL_LIMIT {
                    if matches!(entries.len(), 4 | 6) && entries.len() == entries.capacity() {
                        entries.reserve_exact(2);
                    }
                    entries.push((key, value));
                } else if let Some(set) = Membership::from_pairs(entries, &key, &value) {
                    *storage = AssocStorage::Membership(Box::new(set));
                } else {
                    let mut map = AssocTable::with_capacity(entries.len() + 1);
                    for (ek, ev) in entries.drain(..) {
                        map.insert(ek, ev);
                    }
                    map.insert(key, value);
                    *storage = AssocStorage::Table(Box::new(map));
                }
            }
            AssocStorage::Table(map) => return map.insert(key, value),
            AssocStorage::Membership(set) => {
                if let Some(i) = Membership::index(set.objects, &key) {
                    if Membership::same_scalar(&set.value, &value) {
                        return (!set.keys.insert(i)).then(|| set.value.clone());
                    }
                }
                let mut map = set.expand();
                let old = map.insert(key, value);
                *storage = AssocStorage::Table(Box::new(map));
                return old;
            }
        }
        None
    }

    pub fn remove(&mut self, key: &Key) -> Option<Value> {
        self.remove_key_ref(key.as_key_ref())
    }

    pub fn values(&self) -> impl Iterator<Item = &Value> {
        let repeated = match self.0.as_deref() {
            Some(AssocStorage::Membership(set)) => Some(std::iter::repeat_n(&set.value, set.keys.len())),
            _ => None,
        };
        self.stored_pairs().map(|(_, v)| v).chain(repeated.into_iter().flatten())
    }

    pub(crate) fn stored_pairs(&self) -> impl Iterator<Item = (&Key, &Value)> {
        let (entries, table): (&[(Key, Value)], _) = match self.0.as_deref() {
            None => (&[], None),
            Some(AssocStorage::One(pair)) => (std::slice::from_ref(pair), None),
            Some(AssocStorage::Small(entries)) => (entries, None),
            Some(AssocStorage::Table(map)) => (&[], Some(map.as_ref())),
            Some(AssocStorage::Membership(_)) => (&[], None),
        };
        entries.iter().map(|(k, v)| (k, v)).chain(table.into_iter().flat_map(AssocTable::iter))
    }

    pub fn clear(&mut self) { self.0 = None; }

    pub(crate) fn heap_identity(&self) -> Option<usize> {
        self.0.as_ref().map(|storage| Rc::as_ptr(storage) as usize)
    }

    /// Includes the shared Rc allocation and any storage it owns.
    pub fn approx_heap_bytes(&self) -> usize {
        self.0.as_ref().map_or(0, |storage| {
            let pair = std::mem::size_of::<(Key, Value)>();
            2 * std::mem::size_of::<usize>() + std::mem::size_of::<AssocStorage>() + match storage.as_ref() {
                AssocStorage::One(_) => 0,
                AssocStorage::Small(entries) => entries.capacity() * pair,
                AssocStorage::Table(map) => std::mem::size_of_val(&**map) + map.capacity() * (pair + 8),
                AssocStorage::Membership(set) => std::mem::size_of_val(&**set) + set.keys.capacity() * 5,
            }
        })
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum ListOwner {
    Appearances,
    Filters,
    Contents,
    VisContents,
    VisLocs,
    ClientScreen,
    ClientImages,
    Vars,
    Savedir,
    Verbs,
    #[default]
    None,
}

#[derive(Default, Debug)]
struct ListSpecial {
    vars_keys: Option<Rc<VarsKeyIndex>>,
    args_of: Option<u64>,
    list_vars_of: Option<ListRef>,
    tag: Option<Text>,
    other_owners: [Option<ObjId>; ListOwner::None as usize],
}

impl ListSpecial {
    #[inline]
    fn has_hooks(&self) -> bool {
        self.args_of.is_some()
            || self.list_vars_of.is_some()
            || self.other_owners.iter().any(Option::is_some)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClientList {
    Screen,
    Images,
}

impl Value {
    pub fn cached_resource(path: impl Into<ResourceName>) -> Self {
        Self::Resource(ResourceFile::Cached(path.into()))
    }

    pub fn str(s: &str) -> Value {
        Value::Text(Text::plain(s))
    }

    pub fn bool(b: bool) -> Value {
        Value::Num(if b { 1.0 } else { 0.0 })
    }

    pub fn list(items: Vec<Value>) -> Value {
        Value::List(ListCell::new_rc(DmList { storage: ListStorage { items: items.into(), ..Default::default() } }))
    }

    #[inline]
    pub fn proc_ref(ty: Option<NodeIndex>, name: impl Into<SharedName>, global: bool) -> Value {
        Value::ProcRef(Rc::new(ProcRef { ty, name: name.into(), global, idx: None }))
    }

    #[inline]
    pub fn proc_ref_at(ty: Option<NodeIndex>, name: impl Into<SharedName>, global: bool, idx: Option<usize>) -> Value {
        Value::ProcRef(Rc::new(ProcRef { ty, name: name.into(), global, idx }))
    }

    #[inline(always)]
    pub fn is_gc(&self) -> bool {
        matches!(self, Value::Ref(_) | Value::Icon(_) | Value::List(_) | Value::Pointer(_))
    }

    pub fn key(&self) -> Key {
        match self {
            Value::Null => Key::Null,
            Value::LazyEmptyList => Key::LazyEmptyList,
            Value::EmptyListInitializer(init) => Key::EmptyListInitializer(*init),
            Value::ListTemplate(t) => Key::ListTemplate(t.clone()),
            Value::GlobalInitializer(id) => Key::GlobalInitializer(*id),
            Value::Num(n) => Key::Num(num_key_bits(*n)),
            Value::Text(t) => Key::Text(TextKey(t.flattened())),
            Value::Ref(r) => Key::Ref(*r),
            Value::DeletedSrc(r) => Key::DeletedSrc(*r),
            Value::List(l) => Key::List(Rc::as_ptr(l) as usize),
            Value::Path(p) => Key::Path(p.index()),
            Value::Resource(r) => Key::Res(r.clone()),
            Value::Icon(id) => Key::Icon(*id),
            Value::WorldLog => Key::Log,
            Value::Global => Key::Global,
            Value::ProcRef(p) => Key::Proc(p.clone()),
            Value::External(r) => Key::External(Rc::as_ptr(r) as usize),
            // Pointers compare by identity.
            Value::Pointer(p) => Key::List(Rc::as_ptr(p) as *const u8 as usize | 1),
        }
    }

    /// Sum numeric associations in positional order, counting a repeated key
    /// only once. Small association tables need just one bit per table slot.
    pub(crate) fn values_sum(&self) -> f32 {
        let Value::List(list) = self else { return 0.0 };
        let borrowed = list.borrow();
        if let Some(sum) = borrowed.numeric_sum { return sum; }
        let sum = borrowed.uncached_values_sum();
        if borrowed.items.len() > 1 && !borrowed.assoc.is_empty() {
            drop(borrowed);
            if let Ok(mut list) = list.try_borrow_mut() {
                list.storage.properties.get_or_insert_with(Default::default).numeric_sum = Some(sum);
            }
        }
        sum
    }

    #[inline(always)]
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null | Value::DeletedSrc(_) => false,
            Value::Num(n) => *n != 0.0,
            Value::Text(t) => !t.is_empty(),
            _ => true,
        }
    }

    #[inline(always)]
    pub fn as_num(&self) -> Option<f32> {
        match self {
            Value::Num(n) => Some(*n),
            Value::Null => Some(0.0),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn as_ref(&self) -> Option<ObjId> {
        match self {
            Value::Ref(r) => Some(*r),
            _ => None,
        }
    }

    /// DM `==`. Text compares by canonical English, so translation can never
    /// change program behaviour.
    #[inline]
    pub fn dm_eq(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::Null, Value::Null) => true,
            (Value::EmptyListInitializer(a), Value::EmptyListInitializer(b)) => a == b,
            (Value::ListTemplate(a), Value::ListTemplate(b)) => a == b,
            (Value::GlobalInitializer(a), Value::GlobalInitializer(b)) => a == b,
            (Value::Num(a), Value::Num(b)) => a == b,
            (Value::Text(a), Value::Text(b)) => a.dm_eq(b),
            (Value::Ref(a), Value::Ref(b)) | (Value::DeletedSrc(a), Value::DeletedSrc(b)) => a == b,
            (Value::List(a), Value::List(b)) => Rc::ptr_eq(a, b),
            (Value::Path(a), Value::Path(b)) => a == b,
            (Value::Resource(a), Value::Resource(b)) => a == b,
            (Value::Icon(a), Value::Icon(b)) => a == b,
            (Value::WorldLog, Value::WorldLog) | (Value::Global, Value::Global) => true,
            (Value::External(a), Value::External(b)) => Rc::ptr_eq(a, b),
            (Value::ProcRef(a), Value::ProcRef(b)) => Rc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }

    /// Element equality for list membership (`in`) and multiset operations
    /// (`-`, `&`, `|`, `^`, `Remove`, `RemoveAll`). Matches `dm_eq` except
    /// that `NaN` values match identical float bit patterns (and `-0.0`
    /// matches `+0.0`), agreeing with BYOND 516 and `equality_key`.
    #[inline]
    pub fn list_eq(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::Num(a), Value::Num(b)) => num_key_bits(*a) == num_key_bits(*b),
            _ => self.dm_eq(o),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::LazyEmptyList => unreachable!("unmaterialized instance field"),
            Value::EmptyListInitializer(_) | Value::ListTemplate(_) | Value::GlobalInitializer(_) => "initializer",
            Value::Num(_) => "num",
            Value::Text(_) => "text",
            Value::Ref(_) => "ref",
            Value::DeletedSrc(_) => "",
            Value::List(_) => "list",
            Value::Path(_) => "path",
            Value::Resource(_) => "resource",
            Value::Icon(_) => "icon",
            Value::WorldLog => "world.log",
            Value::Global => "global",
            Value::ProcRef(..) => "proc",
            Value::Pointer(_) => "pointer",
            Value::External(_) => "external",
        }
    }
}

// Optional capacity audit of the same lists visited by the heap census.
// Accumulates across censuses and emits once on normal thread shutdown.
#[derive(Default)]
struct ListHistogram {
    lengths: [u64; 6],
    capacities: [u64; 6],
    spare_slots: [u64; 6],
}

impl Drop for ListHistogram {
    fn drop(&mut self) {
        eprintln!("[list-histogram] bins=0,1,2,3,4,5+ lengths={:?} capacities={:?} spare_slots_by_length={:?}",
            self.lengths, self.capacities, self.spare_slots);
    }
}

thread_local! {
    static HISTOGRAM: RefCell<Option<ListHistogram>> = RefCell::new(
        crate::settings::env_var_os("DMRUN_LIST_HISTOGRAM").map(|_| ListHistogram::default())
    );
}

impl DmList {
    pub(crate) fn approx_heap_bytes(&self) -> usize {
        HISTOGRAM.with_borrow_mut(|hist| {
            if let Some(hist) = hist {
                let (len, cap) = (self.items.len(), self.items.capacity());
                hist.lengths[len.min(5)] += 1;
                hist.capacities[cap.min(5)] += 1;
                hist.spare_slots[len.min(5)] += (cap - len) as u64;
            }
        });
        usize::from(self.items.spilled()) * self.items.capacity() * std::mem::size_of::<Value>()
            + self.properties.as_deref().map_or(0, std::mem::size_of_val)
            + self.extra.as_deref().map_or(0, std::mem::size_of_val)
    }

    #[inline(always)]
    pub fn is_plain(&self) -> bool {
        let Some(p) = self.storage.properties.as_deref() else {
            return true;
        };
        !p.alist && !self.has_index_hooks()
    }

    /// True if this is a hook-free `/alist` confirmed free of dead `Value::Ref`
    /// keys at `del_epoch` (either it has no ref keys at all, or it was already
    /// pruned at `del_epoch`).
    #[inline(always)]
    pub fn is_clean_alist(&self, del_epoch: u64) -> bool {
        let Some(p) = self.storage.properties.as_deref() else {
            return false;
        };
        p.alist
            && !self.has_index_hooks()
            && (!p.has_ref_keys || p.pruned_del_epoch == del_epoch)
    }

    #[inline(always)]
    pub fn has_index_hooks(&self) -> bool {
        let Some(p) = self.storage.properties.as_deref() else {
            return false;
        };
        p.owner_kind != ListOwner::None
            || p.global_vars
            || p.has_args_of
            || p.other_owners_mask != 0
            || p.extra.as_deref().is_some_and(ListSpecial::has_hooks)
    }

    #[inline(always)]
    pub fn view_owner(&self) -> Option<ObjId> {
        let p = self.storage.properties.as_deref()?;
        if matches!(
            p.owner_kind,
            ListOwner::Contents
                | ListOwner::VisContents
                | ListOwner::VisLocs
                | ListOwner::Vars
                | ListOwner::Appearances
                | ListOwner::Verbs
                | ListOwner::Savedir
        ) {
            return Some(ObjId(p.owner_id));
        }
        if p.other_owners_mask == 0 {
            return None;
        }
        self.contents_of()
            .or_else(|| self.vis_contents_of())
            .or_else(|| self.vis_locs_of())
            .or_else(|| self.vars_of())
            .or_else(|| self.appearances())
            .or_else(|| self.verbs_of())
            .or_else(|| self.savedir_of())
    }

    #[inline(always)]
    pub fn is_atom_view(&self) -> bool {
        self.view_owner().is_some()
    }

    #[inline(always)]
    fn owner(&self, kind: ListOwner) -> Option<ObjId> {
        let p = self.storage.properties.as_deref()?;
        if p.owner_kind == kind {
            Some(ObjId(p.owner_id))
        } else if (p.other_owners_mask & (1u16 << (kind as usize))) != 0 {
            p.extra.as_ref().and_then(|e| e.other_owners[kind as usize])
        } else {
            None
        }
    }

    fn set_owner(&mut self, kind: ListOwner, id: ObjId) {
        if self.owner_kind == ListOwner::None || self.owner_kind == kind {
            self.owner_kind = kind;
            self.owner_id = id.0;
        } else {
            self.other_owners_mask |= 1u16 << (kind as usize);
            self.extra.get_or_insert_with(Default::default).other_owners[kind as usize] = Some(id);
        }
    }

    pub fn appearances(&self) -> Option<ObjId> { self.owner(ListOwner::Appearances) }
    pub fn set_appearances(&mut self, id: ObjId) { self.set_owner(ListOwner::Appearances, id); }
    pub fn filters_of(&self) -> Option<ObjId> { self.owner(ListOwner::Filters) }
    pub fn set_filters_of(&mut self, id: ObjId) { self.set_owner(ListOwner::Filters, id); }
    pub fn contents_of(&self) -> Option<ObjId> { self.owner(ListOwner::Contents) }
    pub fn set_contents_of(&mut self, id: ObjId) { self.set_owner(ListOwner::Contents, id); }
    pub fn vis_contents_of(&self) -> Option<ObjId> { self.owner(ListOwner::VisContents) }
    pub fn set_vis_contents_of(&mut self, id: ObjId) { self.set_owner(ListOwner::VisContents, id); }
    pub fn vis_locs_of(&self) -> Option<ObjId> { self.owner(ListOwner::VisLocs) }
    pub fn set_vis_locs_of(&mut self, id: ObjId) { self.set_owner(ListOwner::VisLocs, id); }
    pub(crate) fn client_list(&self) -> Option<ClientList> {
        if self.owner(ListOwner::ClientScreen).is_some() {
            Some(ClientList::Screen)
        } else if self.owner(ListOwner::ClientImages).is_some() {
            Some(ClientList::Images)
        } else {
            None
        }
    }
    pub(crate) fn set_client_list(&mut self, id: ObjId, kind: ClientList) {
        self.set_owner(match kind {
            ClientList::Screen => ListOwner::ClientScreen,
            ClientList::Images => ListOwner::ClientImages,
        }, id);
    }
    pub fn vars_of(&self) -> Option<ObjId> { self.owner(ListOwner::Vars) }
    pub fn set_vars_of(&mut self, id: ObjId) { self.set_owner(ListOwner::Vars, id); }
    pub fn savedir_of(&self) -> Option<ObjId> { self.owner(ListOwner::Savedir) }
    pub fn set_savedir_of(&mut self, id: ObjId) { self.set_owner(ListOwner::Savedir, id); }
    pub fn verbs_of(&self) -> Option<ObjId> { self.owner(ListOwner::Verbs) }
    pub fn set_verbs_of(&mut self, id: ObjId) { self.set_owner(ListOwner::Verbs, id); }
    #[inline(always)]
    pub fn args_of(&self) -> Option<u64> {
        let p = self.storage.properties.as_deref()?;
        if !p.has_args_of {
            return None;
        }
        p.extra.as_ref().and_then(|e| e.args_of)
    }
    pub fn set_args_of(&mut self, frame: u64) {
        self.has_args_of = true;
        self.extra.get_or_insert_with(Default::default).args_of = Some(frame);
    }
    pub fn tag(&self) -> Option<&Text> { self.extra.as_ref().and_then(|e| e.tag.as_ref()) }
    pub fn set_tag(&mut self, tag: Option<Text>) {
        if tag.is_none() && self.storage.properties.as_deref().and_then(|p| p.extra.as_deref()).is_none() {
            return;
        }
        self.storage
            .properties
            .get_or_insert_with(Default::default)
            .extra
            .get_or_insert_with(Default::default)
            .tag = tag;
    }
    pub fn list_vars_of(&self) -> Option<&ListRef> {
        self.extra.as_ref().and_then(|e| e.list_vars_of.as_ref())
    }
    pub fn set_list_vars_of(&mut self, target: ListRef) {
        self.extra.get_or_insert_with(Default::default).list_vars_of = Some(target);
    }
    #[inline]
    pub fn is_vars_proxy(&self) -> bool {
        self.vars_of().is_some() || self.global_vars || self.list_vars_of().is_some()
    }
    #[inline]
    pub(crate) fn vars_keys(&self) -> Option<&Rc<VarsKeyIndex>> {
        self.extra.as_ref().and_then(|e| e.vars_keys.as_ref())
    }
    pub(crate) fn init_vars_keys(&mut self, keys: Rc<VarsKeyIndex>) {
        self.storage.items.clear();
        self.storage.items.extend(keys.items().iter().cloned());
        let props = self.storage.properties.get_or_insert_with(Default::default);
        props.iter_snap = Some((keys.items_rc(), false));
        props.extra.get_or_insert_with(Default::default).vars_keys = Some(keys);
    }

    /// Returns true if this `/alist` holds any key referencing a dead object.
    #[inline]
    pub fn has_dead_refs(&self, is_alive: impl Fn(ObjId) -> bool) -> bool {
        self.alist
            && self
                .storage
                .items
                .iter()
                .any(|v| matches!(v, Value::Ref(id) if !is_alive(*id)))
    }

    /// Remove `/alist` entries whose key is a deleted `ObjId`, collecting any
    /// removed GC items/associations so the caller can release them after dropping `RefMut`.
    pub fn prune_dead_refs(
        &mut self,
        is_alive: impl Fn(ObjId) -> bool,
        removed: Option<&mut Vec<Value>>,
    ) -> usize {
        self.prune_dead_refs_with_epoch(is_alive, 0, removed)
    }

    pub(crate) fn prune_dead_refs_with_epoch(
        &mut self,
        is_alive: impl Fn(ObjId) -> bool,
        del_epoch: u64,
        mut removed: Option<&mut Vec<Value>>,
    ) -> usize {
        if !self.storage.alist {
            return 0;
        }
        let mut any_ref = false;
        let mut any_dead = false;
        for v in &self.storage.items {
            if let Value::Ref(id) = v {
                any_ref = true;
                if !is_alive(*id) {
                    any_dead = true;
                    break;
                }
            }
        }
        if !any_dead {
            self.mark_alist_pruned(any_ref, del_epoch);
            return 0;
        }
        let storage = self.storage_mut_keep_alist();
        let before = storage.items.len();
        let has_assoc = !storage.assoc.is_empty();
        let mut remaining_ref = false;
        storage.items.retain(|item| {
            if let Value::Ref(id) = item {
                if !is_alive(*id) {
                    let old = if has_assoc { storage.assoc.remove_value(item) } else { None };
                    if let Some(out) = removed.as_deref_mut() {
                        out.push(item.clone());
                        if let Some(val) = old {
                            if val.is_gc() {
                                out.push(val);
                            }
                        }
                    }
                    return false;
                }
                remaining_ref = true;
            }
            true
        });
        let pruned = before - storage.items.len();
        if let Some(props) = &mut storage.properties {
            props.has_ref_keys = remaining_ref;
            props.pruned_del_epoch = del_epoch;
        }
        pruned
    }

    /// Live length of the list, excluding deleted object keys in an `/alist`.
    #[inline]
    pub fn live_len(&self, is_alive: impl Fn(ObjId) -> bool) -> usize {
        if !self.alist {
            return self.storage.items.len();
        }
        self.storage
            .items
            .iter()
            .filter(|v| !matches!(v, Value::Ref(id) if !is_alive(*id)))
            .count()
    }

    /// Live iteration order, excluding deleted object keys in an `/alist`.
    pub fn live_iter_order(&self, is_alive: impl Fn(ObjId) -> bool) -> Vec<Value> {
        if !self.alist {
            return self.storage.items.to_vec();
        }
        let mut v: Vec<Value> = self
            .storage
            .items
            .iter()
            .filter(|v| !matches!(v, Value::Ref(id) if !is_alive(*id)))
            .cloned()
            .collect();
        v.sort_by(alist_key_cmp);
        v
    }

    /// Iteration order. BYOND enumerates an alist's keys sorted (null, then
    /// text, then other non-numeric values, then numbers); a normal list in
    /// insertion order.
    pub fn iter_order(&self) -> Vec<Value> {
        if !self.alist {
            return self.items.to_vec();
        }
        let mut v = self.items.to_vec();
        v.sort_by(alist_key_cmp);
        v
    }

    /// Zero-allocation associative lookup for plain lists and alists.
    #[inline]
    pub fn get_plain_assoc(&self, key: &Value) -> Option<&Value> {
        self.assoc.get_value(key)
    }

    /// Plain indexed assignment. A stored null still counts as a replacement.
    /// Single-probe upsert with O(1) insert fast-path when every item is already in `assoc`
    /// (`assoc.len() == items.len()` — e.g. empty or assoc-only lists like `typecacheof()`).
    #[inline]
    pub(crate) fn put_plain_assoc(&mut self, key: &Value, value: Value, retain_key: impl FnOnce()) -> Option<Value> {
        debug_assert!(self.is_plain() && matches!(key, Value::Text(_) | Value::Ref(_) | Value::Path(_) | Value::Null));
        let (items, assoc) = self.entries_mut();
        let full_index = assoc.len() == items.len();
        match assoc.upsert_value(key, value) {
            Some(old) => Some(old),
            None => {
                // For a new association only, skip the O(n) linear scan whenever every item
                // was already indexed in `assoc` (so `key` cannot have been positional).
                if full_index || !items.iter().any(|item| item.dm_eq(key)) {
                    retain_key();
                    items.push(key.clone());
                }
                None
            }
        }
    }

    /// Associative assignment on an `/alist` (or plain list via `Place::ListIdx`),
    /// preserving `/alist` dead-ref tracking when non-ref keys are inserted or updated.
    #[inline]
    pub(crate) fn put_alist_assoc(
        &mut self,
        key: &Value,
        value: Value,
        key_is_live: bool,
        retain_key: impl FnOnce(),
    ) -> Option<Value> {
        let storage = self.storage_mut_keep_alist();
        let full_index = !matches!(key, Value::Pointer(_)) && storage.assoc.len() == storage.items.len();
        match storage.assoc.upsert_value(key, value) {
            Some(old) => Some(old),
            None => {
                let known = !full_index && {
                    let items = &storage.items;
                    match key {
                        Value::Ref(id) => items.iter().any(|i| matches!(i, Value::Ref(x) if x == id)),
                        Value::Num(n) => {
                            let bits = num_key_bits(*n);
                            items.iter().any(|i| matches!(i, Value::Num(x) if num_key_bits(*x) == bits))
                        }
                        Value::Null => items.iter().any(|i| matches!(i, Value::Null)),
                        Value::Path(p) => items.iter().any(|i| matches!(i, Value::Path(x) if x == p)),
                        _ => items.iter().any(|i| i.list_eq(key)),
                    }
                };
                if !known {
                    retain_key();
                    storage.items.push(key.clone());
                    if matches!(key, Value::Ref(_)) {
                        if let Some(props) = &mut storage.properties {
                            if props.alist {
                                props.has_ref_keys = true;
                                if !key_is_live {
                                    props.pruned_del_epoch = 0;
                                }
                            }
                        }
                    }
                }
                None
            }
        }
    }

    /// Single-lookup in-place numeric update on an existing association value
    /// (used by `Op::IndexCompound` for plain lists and clean alists).
    #[inline]
    pub(crate) fn try_update_assoc_num(&mut self, key: &Value, op: impl FnOnce(f32) -> f32) -> Option<f32> {
        let next = self.storage.assoc.try_update_num_existing(key, op)?;
        if let Some(props) = &mut self.storage.properties {
            props.view_watchers = None;
            props.numeric_sum = None;
            props.iter_snap = None;
        }
        Some(next)
    }

    /// Push a new item+assoc entry onto an `/alist` (or plain list) without dirtying
    /// `/alist` dead-ref tracking when the key is not a `Value::Ref`.
    #[inline]
    pub(crate) fn push_alist_entry_unchecked(
        &mut self,
        key: Value,
        assoc_value: Value,
        key_is_live: bool,
    ) -> Option<Value> {
        let is_ref = matches!(key, Value::Ref(_));
        let storage = self.storage_mut_keep_alist();
        let old = storage.assoc.insert(key.key(), assoc_value);
        storage.items.push(key);
        if is_ref {
            if let Some(props) = &mut storage.properties {
                if props.alist {
                    props.has_ref_keys = true;
                    if !key_is_live {
                        props.pruned_del_epoch = 0;
                    }
                }
            }
        }
        old
    }

    pub fn contains(&self, v: &Value) -> bool {
        if let Some(vars_keys) = self.vars_keys() {
            return match v {
                Value::Text(t) => vars_keys.contains_text(t),
                _ => false,
            };
        }
        if !self.assoc.is_empty() && !matches!(v, Value::Pointer(_)) {
            if self.assoc.contains_value(v) {
                return true;
            }
            // Every item has an association, so the assoc map is a full index.
            if self.fully_indexed() {
                return false;
            }
        }
        match v {
            Value::Ref(id) => self.items.iter().any(|i| matches!(i, Value::Ref(x) if x == id)),
            Value::Num(n) => {
                let bits = num_key_bits(*n);
                self.items.iter().any(|i| matches!(i, Value::Num(x) if num_key_bits(*x) == bits))
            }
            Value::Null => self.items.iter().any(|i| matches!(i, Value::Null)),
            Value::Path(p) => self.items.iter().any(|i| matches!(i, Value::Path(x) if x == p)),
            _ => self.items.iter().any(|i| i.list_eq(v)),
        }
    }

    pub fn find(&self, v: &Value) -> usize {
        self.items.iter().position(|i| i.dm_eq(v)).map_or(0, |p| p + 1)
    }

    pub fn remove_one(&mut self, v: &Value) -> bool {
        self.remove_one_collecting(v, None)
    }

    pub fn remove_one_collecting(&mut self, v: &Value, removed: Option<&mut Vec<Value>>) -> bool {
        // DM removes the *last* matching element.
        let pos = match v {
            Value::Ref(id) => self.items.iter().rposition(|i| matches!(i, Value::Ref(x) if x == id)),
            Value::Num(n) => {
                let bits = num_key_bits(*n);
                self.items.iter().rposition(|i| matches!(i, Value::Num(x) if num_key_bits(*x) == bits))
            }
            Value::Null => self.items.iter().rposition(|i| matches!(i, Value::Null)),
            Value::Path(p) => self.items.iter().rposition(|i| matches!(i, Value::Path(x) if x == p)),
            _ => self.items.iter().rposition(|i| i.list_eq(v)),
        };
        if let Some(p) = pos {
            self.remove_at(p, removed);
        }
        pos.is_some()
    }

    /// `L ^ x` drops the first copy of a plain value, unlike `L - x` and `L ^ list(x)`.
    /// Plain lists match like `Find()` (`dm_eq`, so `NaN` does not match);
    /// `/alist` looks up the key directly (`list_eq`).
    pub(crate) fn remove_first_collecting(&mut self, v: &Value, removed: Option<&mut Vec<Value>>) -> bool {
        let pos = if self.alist {
            self.items.iter().position(|i| i.list_eq(v))
        } else {
            self.items.iter().position(|i| i.dm_eq(v))
        };
        if let Some(p) = pos {
            self.remove_at(p, removed);
        }
        pos.is_some()
    }

    /// Losing one copy of a repeated key drops its association.
    fn remove_at(&mut self, pos: usize, mut removed: Option<&mut Vec<Value>>) {
        let storage = self.storage_mut_keep_alist();
        let item = storage.items.remove(pos);
        let assoc = if storage.assoc.is_empty() { None } else { storage.assoc.remove_value(&item) };
        if storage.items.is_empty() {
            if let Some(props) = &mut storage.properties {
                if props.alist {
                    props.has_ref_keys = false;
                }
            }
        }
        if let Some(out) = removed.as_deref_mut() {
            if item.is_gc() { out.push(item); }
            out.extend(assoc.filter(Value::is_gc));
        }
    }

    /// `L & other`: keeps one copy per matching copy in `other`, earliest first.
    pub(crate) fn intersection(&self, other: &[Value]) -> DmList {
        let mut out = DmList::default();
        let is_alist = self.alist;
        let paired = pair_off(&self.items, other, false);
        let entries = || self.items.iter().zip(&paired);
        let mut has_refs = false;
        for (item, &keep) in entries() {
            if keep {
                if is_alist && matches!(item, Value::Ref(_)) {
                    has_refs = true;
                }
                out.storage.items.push(item.clone());
            }
        }
        if is_alist {
            for (item, _) in entries().filter(|(_, &keep)| keep) {
                let value = self.assoc.get_value(item).cloned().unwrap_or(Value::Null);
                out.storage.assoc.insert(item.key(), value);
            }
            out.init_alist(has_refs, self.pruned_del_epoch);
        } else if !self.assoc.is_empty() {
            for (item, _) in entries().filter(|(_, &keep)| keep) {
                if let Some(value) = self.assoc.get_value(item) {
                    out.storage.assoc.insert(item.key(), value.clone());
                }
            }
            if !self.fully_indexed() {
                for (item, _) in entries().filter(|(_, &keep)| !keep) {
                    if out.storage.assoc.is_empty() { break; }
                    out.storage.assoc.remove_value(item);
                }
            }
        }
        out
    }

    /// `L ^ other`: symmetric difference constructed directly without copying `self`
    /// or building a temporary `shared` removal buffer.
    pub(crate) fn sym_diff(&self, other: &DmList) -> DmList {
        let is_alist = self.alist;
        let mut out = DmList::default();
        // Zero-alloc fast path when both lists hold identical keys in identical order.
        if self.items.len() == other.items.len()
            && self.items.iter().zip(&other.items).all(|(a, b)| a.list_eq(b))
        {
            if is_alist {
                out.init_alist(false, self.pruned_del_epoch);
            }
            return out;
        }
        let distinct = self.fully_indexed() && other.fully_indexed();
        let mut has_refs = false;
        let mut right_ref_added = false;
        if distinct {
            for item in &self.items {
                if !other.contains(item) {
                    if is_alist && matches!(item, Value::Ref(_)) {
                        has_refs = true;
                    }
                    if let Some(v) = self.assoc.get_value(item) {
                        out.storage.assoc.insert(item.key(), v.clone());
                    } else if is_alist {
                        out.storage.assoc.insert(item.key(), Value::Null);
                    }
                    out.storage.items.push(item.clone());
                }
            }
            for item in &other.items {
                if !self.contains(item) {
                    if is_alist && out.contains(item) {
                        continue;
                    }
                    if is_alist && matches!(item, Value::Ref(_)) {
                        has_refs = true;
                        right_ref_added = true;
                    }
                    if let Some(v) = other.assoc.get_value(item) {
                        out.storage.assoc.insert(item.key(), v.clone());
                    } else if is_alist {
                        out.storage.assoc.insert(item.key(), Value::Null);
                    }
                    out.storage.items.push(item.clone());
                }
            }
        } else {
            let left_paired = pair_off(&self.items, &other.items, true);
            let right_missing = self.missing_from(&other.items, false);
            let left_has_assoc = !self.assoc.is_empty();
            let left_full = self.fully_indexed();
            for (item, &paired) in self.items.iter().zip(&left_paired) {
                if !paired {
                    if is_alist && matches!(item, Value::Ref(_)) {
                        has_refs = true;
                    }
                    out.storage.items.push(item.clone());
                    if left_has_assoc {
                        if let Some(v) = self.assoc.get_value(item) {
                            out.storage.assoc.insert(item.key(), v.clone());
                        } else if is_alist {
                            out.storage.assoc.insert(item.key(), Value::Null);
                        }
                    } else if is_alist {
                        out.storage.assoc.insert(item.key(), Value::Null);
                    }
                }
            }
            // Losing one copy of a repeated key drops its association (unless fully indexed).
            if left_has_assoc && !left_full {
                for (item, &paired) in self.items.iter().zip(&left_paired) {
                    if paired {
                        if out.storage.assoc.is_empty() { break; }
                        out.storage.assoc.remove_value(item);
                    }
                }
            }
            if is_alist {
                out.init_alist(has_refs, 0);
            }
            let right_has_assoc = !other.assoc.is_empty();
            for (item, &missing) in other.items.iter().zip(&right_missing) {
                if !missing {
                    continue;
                }
                if is_alist && out.contains(item) {
                    continue;
                }
                if is_alist && matches!(item, Value::Ref(_)) {
                    has_refs = true;
                    right_ref_added = true;
                }
                let assoc_val = if right_has_assoc && !self.contains(item) {
                    other.assoc.get_value(item).cloned()
                } else {
                    None
                };
                if let Some(v) = assoc_val {
                    out.storage.assoc.insert(item.key(), v);
                } else if is_alist {
                    out.storage.assoc.insert(item.key(), Value::Null);
                }
                out.storage.items.push(item.clone());
            }
        }
        if is_alist {
            let epoch = if !has_refs || !right_ref_added {
                self.pruned_del_epoch
            } else {
                0
            };
            out.init_alist(has_refs, epoch);
        }
        out
    }

    /// In-place `intersection`.
    pub(crate) fn retain_common(&mut self, other: &[Value], removed: Option<&mut Vec<Value>>) {
        let paired = pair_off(&self.items, other, false);
        self.retain_flagged(&paired, true, removed);
    }

    /// Every item has its own association, so none of them repeats.
    pub(crate) fn fully_indexed(&self) -> bool { self.assoc.len() == self.items.len() }

    /// Marks the values `|` and `^` append: the copies this list does not
    /// already have, where its own copies pair with the last ones in `values`.
    /// `distinct`: both sides are `fully_indexed`.
    pub(crate) fn missing_from(&self, values: &[Value], distinct: bool) -> PairFlags {
        if distinct {
            return values.iter().map(|v| !self.contains(v)).collect();
        }
        if self.fully_indexed() {
            if values.len() <= PAIR_SCAN_LIMIT {
                return values.iter().enumerate()
                    .map(|(i, v)| !self.contains(v) || values[i + 1..].iter().any(|later| later.list_eq(v))).collect();
            }
            let mut seen = HashSet::with_capacity_and_hasher(values.len().min(self.items.len()), Default::default());
            let mut missing: PairFlags = values.iter().rev().map(|v| {
                let Some(key) = equality_key(v) else { return true };
                !(self.assoc.contains_key(&key) && seen.insert(key))
            }).collect();
            missing.reverse();
            return missing;
        }
        pair_off(values, &self.items, true).into_iter().map(|paired| !paired).collect()
    }

    /// `L += L` / `L.Add(L)`: snapshot a list operand that may be the target itself.
    pub fn detach(target: &ListRef, v: &Value) -> Value {
        match v {
            Value::List(o) if std::rc::Rc::ptr_eq(target, o) => {
                Value::List(ListCell::new_rc(o.borrow().copy()))
            }
            other => other.clone(),
        }
    }

    pub fn add_all(&mut self, v: &Value) {
        self.add_all_collecting(v, None, None);
    }

    /// Append all items (and associated values) from `v`, optionally recording
    /// newly inserted values and any previous association values overwritten.
    pub fn add_all_collecting(
        &mut self,
        v: &Value,
        retained: Option<&mut Vec<Value>>,
        replaced: Option<&mut Vec<Value>>,
    ) {
        self.append::<false>(v, retained, replaced);
    }

    pub(crate) fn add_all_gc(&mut self, v: &Value, retained: &mut Vec<Value>, replaced: &mut Vec<Value>) {
        self.append::<true>(v, Some(retained), Some(replaced));
    }

    fn append<const GC_ONLY: bool>(
        &mut self, v: &Value, mut retained: Option<&mut Vec<Value>>, mut replaced: Option<&mut Vec<Value>>,
    ) {
        let is_alist = self.alist;
        match v {
            Value::List(l) => {
                let other = l.borrow();
                if is_alist {
                    let mut added_ref = false;
                    for item in &other.items {
                        if self.contains(item) {
                            continue;
                        }
                        if matches!(item, Value::Ref(_)) {
                            added_ref = true;
                        }
                        let assoc_val = other.assoc.get_value(item).cloned();
                        if !GC_ONLY || item.is_gc() {
                            if let Some(ret) = &mut retained { ret.push(item.clone()); }
                        }
                        if let Some(a) = &assoc_val {
                            if !GC_ONLY || a.is_gc() {
                                if let Some(ret) = &mut retained { ret.push(a.clone()); }
                            }
                        }
                        let storage = self.storage_mut_keep_alist();
                        storage.items.push(item.clone());
                        if let Some(old) = storage.assoc.insert(item.key(), assoc_val.unwrap_or(Value::Null)) {
                            if !GC_ONLY || old.is_gc() {
                                if let Some(rep) = &mut replaced { rep.push(old); }
                            }
                        }
                    }
                    if added_ref {
                        if let Some(props) = &mut self.storage.properties {
                            props.has_ref_keys = true;
                            props.pruned_del_epoch = 0;
                        }
                    }
                    return;
                }

                if other.assoc.is_empty() {
                    if let Some(ref mut ret) = retained {
                        ret.extend(other.items.iter().filter(|v| !GC_ONLY || v.is_gc()).cloned());
                    }
                    self.items.extend(other.items.iter().cloned());
                } else {
                    for item in &other.items {
                        self.items.push(item.clone());
                        if !GC_ONLY || item.is_gc() {
                            if let Some(ret) = &mut retained { ret.push(item.clone()); }
                        }
                        if let Some(a) = other.assoc.get_value(item) {
                            if !GC_ONLY || a.is_gc() {
                                if let Some(ret) = &mut retained { ret.push(a.clone()); }
                            }
                            if let Some(old) = self.assoc.insert(item.key(), a.clone()) {
                                if !GC_ONLY || old.is_gc() {
                                    if let Some(rep) = &mut replaced { rep.push(old); }
                                }
                            }
                        }
                    }
                }
            }
            other => {
                if is_alist {
                    if self.contains(other) {
                        return;
                    }
                    if !GC_ONLY || other.is_gc() {
                        if let Some(ret) = &mut retained { ret.push(other.clone()); }
                    }
                    let is_ref = matches!(other, Value::Ref(_));
                    let storage = self.storage_mut_keep_alist();
                    storage.assoc.insert(other.key(), Value::Null);
                    storage.items.push(other.clone());
                    if is_ref {
                        if let Some(props) = &mut storage.properties {
                            props.has_ref_keys = true;
                            props.pruned_del_epoch = 0;
                        }
                    }
                    return;
                }
                if !GC_ONLY || other.is_gc() {
                    if let Some(ret) = &mut retained { ret.push(other.clone()); }
                }
                self.items.push(other.clone());
            }
        }
    }

    pub fn remove_all(&mut self, v: &Value) {
        self.remove_all_collecting(v, None);
    }

    pub fn remove_all_collecting(&mut self, v: &Value, removed: Option<&mut Vec<Value>>) {
        match v {
            Value::List(l) => {
                let other = l.borrow().items.to_vec();
                self.remove_all_slice(&other, removed);
            }
            other => {
                if let Some(out) = removed {
                    self.remove_one_collecting(other, Some(out));
                } else {
                    self.remove_one(other);
                }
            }
        }
    }

    /// Removes the last copy of each of `items`, returns whether there was any.
    pub fn remove_all_slice(&mut self, items: &[Value], mut removed: Option<&mut Vec<Value>>) -> bool {
        let len = self.items.len();
        if items.len() < 4 || items.len().saturating_mul(len) <= 1600 {
            for item in items {
                self.remove_one_collecting(item, removed.as_deref_mut());
            }
        } else {
            let paired = pair_off(&self.items, items, true);
            self.retain_flagged(&paired, false, removed);
        }
        self.items.len() < len
    }

    /// Keeps the items whose flag equals `keep`. Losing one copy of a repeated key drops its association.
    fn retain_flagged(&mut self, flags: &[bool], keep: bool, mut removed: Option<&mut Vec<Value>>) {
        if flags.iter().all(|&flag| flag == keep) { return; }
        let storage = self.storage_mut_keep_alist();
        let mut flags = flags.iter();
        storage.items.retain(|item| {
            if *flags.next().unwrap() == keep { return true; }
            let old = if storage.assoc.is_empty() { None } else { storage.assoc.remove_value(item) };
            if let Some(out) = removed.as_deref_mut() {
                let item = std::mem::replace(item, Value::Null);
                out.extend([Some(item), old].into_iter().flatten().filter(Value::is_gc));
            }
            false
        });
        if storage.items.is_empty() {
            if let Some(props) = &mut storage.properties {
                if props.alist {
                    props.has_ref_keys = false;
                }
            }
        }
    }

    pub fn copy(&self) -> DmList {
        let items = if self.items.len() > 1 {
            smallvec::SmallVec::from_vec(self.items.to_vec())
        } else {
            self.items.clone()
        };
        let mut copy = DmList { storage: ListStorage { items, assoc: self.assoc.clone(), ..Default::default() } };
        if self.alist {
            copy.init_alist(self.has_ref_keys, self.pruned_del_epoch);
        }
        copy
    }
}

/// Canonical float bits for list keys and multiset equality: `-0.0` and
/// `+0.0` share `0`, while all other bit patterns (including `NaN`) stay intact.
#[inline]
pub(crate) fn num_key_bits(n: f32) -> u32 {
    if n == 0.0 { 0 } else { n.to_bits() }
}

const PAIR_SCAN_LIMIT: usize = 8;
type PairFlags = smallvec::SmallVec<[bool; 32]>;

/// Marks the `items` that pair one for one with equal values in `other`.
fn pair_off(items: &[Value], other: &[Value], from_end: bool) -> PairFlags {
    let mut paired: PairFlags = smallvec::smallvec![false; items.len()];
    let order = (0..items.len()).map(|n| if from_end { items.len() - 1 - n } else { n });
    let pairs = items.len().saturating_mul(other.len());
    let use_scan = items.len().min(other.len()) <= PAIR_SCAN_LIMIT
        || pairs <= 400
        || (pairs <= 1024 && !items.iter().any(|v| matches!(v, Value::Text(_))));
    if use_scan {
        let mut used: PairFlags = smallvec::smallvec![false; other.len()];
        let mut left = other.len();
        for i in order {
            if left == 0 { break; }
            if let Some(pos) = find_unused(&items[i], other, &used) {
                used[pos] = true;
                paired[i] = true;
                left -= 1;
            }
        }
        return paired;
    }
    if other.iter().all(|v| matches!(v, Value::Ref(_))) {
        pair_by_key(items, other, order, &mut paired, |v| if let Value::Ref(id) = v { Some(*id) } else { None });
    } else {
        pair_by_key(items, other, order, &mut paired, equality_key);
    }
    paired
}

fn pair_by_key<K: std::hash::Hash + Eq>(
    items: &[Value], other: &[Value], order: impl Iterator<Item = usize>, paired: &mut [bool], key: impl Fn(&Value) -> Option<K>,
) {
    let mut left: HashMap<K, usize> = HashMap::with_capacity_and_hasher(other.len(), Default::default());
    for key in other.iter().filter_map(&key) {
        *left.entry(key).or_default() += 1;
    }
    for i in order {
        if let Some(count) = key(&items[i]).and_then(|key| left.get_mut(&key)).filter(|count| **count > 0) {
            *count -= 1;
            paired[i] = true;
        }
    }
}

fn find_unused(v: &Value, other: &[Value], used: &[bool]) -> Option<usize> {
    #[inline(always)]
    fn first(other: &[Value], used: &[bool], same: impl Fn(&Value) -> bool) -> Option<usize> {
        other.iter().zip(used).position(|(o, &used)| same(o) && !used)
    }
    match v {
        Value::Ref(id) => first(other, used, |o| matches!(o, Value::Ref(x) if x == id)),
        Value::Num(n) => {
            let bits = num_key_bits(*n);
            first(other, used, |o| matches!(o, Value::Num(x) if num_key_bits(*x) == bits))
        }
        Value::Path(p) => first(other, used, |o| matches!(o, Value::Path(x) if x == p)),
        _ => first(other, used, |o| o.list_eq(v)),
    }
}

/// Agrees with `list_eq`: zeroes share a key, NaNs match by float bit pattern,
/// and values unequal to themselves have none.
fn equality_key(v: &Value) -> Option<Key> {
    match v {
        Value::Pointer(_) => None,
        v => Some(v.key()),
    }
}

#[cfg(test)]
mod compact_list_tests {
    use super::*;

    #[test]
    fn plain_assoc_matches_interpreter_order_retention_and_replacement() {
        let mut actual = DmList::default();
        actual.items.extend([Value::str("ab"), Value::Num(9.0), Value::str("ab")]);
        let mut reference = actual.copy();
        let mut writes = vec![
            (Value::Text(Text::concat(&Text::plain("a"), &Text::plain("b"))), Value::Null),
            (Value::str("ab"), Value::Ref(ObjId(2))),
            (Value::str("new"), Value::Num(3.0)),
        ];
        for id in (1..=12).chain(1..=12) {
            writes.push((Value::Ref(ObjId(id)), Value::Num(id as f32)));
        }
        for (key, value) in writes {
            let before = actual.copy();
            let previous = before.assoc.get(&key.key()).cloned();
            let known = reference.contains(&key);
            if !known {
                reference.items.push(key.clone());
            }
            let expected = reference.assoc.insert(key.key(), value.clone());
            let watcher = Rc::new(std::cell::Cell::new(true));
            actual.watch_items(&watcher);
            let mut retained = false;
            let old = actual.put_plain_assoc(&key, value.clone(), || retained = true);
            assert!(!watcher.get());
            assert_eq!(retained, !known);
            assert_eq!(actual.items.len(), reference.items.len());
            assert!(actual.items.iter().zip(&reference.items).all(|(a, b)| a.dm_eq(b)));
            assert_eq!(actual.assoc.len(), reference.assoc.len());
            assert!(actual.assoc.get(&key.key()).unwrap().dm_eq(&value));
            for prior in [old.as_ref(), previous.as_ref(), before.assoc.get(&key.key())] {
                assert_eq!(prior.is_some(), expected.is_some());
                if let Some(prior) = prior {
                    assert!(prior.dm_eq(expected.as_ref().unwrap()));
                }
            }
        }
    }

    #[test]
    fn set_operations_pair_copies_one_for_one_on_scan_and_hash_paths() {
        let nums = |values: &[f32]| -> Vec<Value> { values.iter().copied().map(Value::Num).collect() };
        let read = |list: &DmList| -> Vec<f32> { list.items.iter().map(|v| v.as_num().unwrap()).collect() };
        let mut list = DmList::default();
        list.items.extend(nums(&[2.0, 1.0, 2.0, 3.0, 1.0, 2.0]));
        list.assoc.insert(Key::Null, Value::Null);
        // The padding pushes the right side past the scan limit without matching anything.
        let padding: Vec<f32> = (10..20).map(|n| n as f32).chain([f32::NAN]).collect();
        for pad in [&[][..], &padding] {
            let with = |values: &[f32]| nums(&[pad, values].concat());
            assert_eq!(read(&list.intersection(&with(&[1.0, 2.0]))), [2.0, 1.0]);
            assert_eq!(read(&list.intersection(&with(&[2.0; 5]))), [2.0; 3]);
            let mut kept = list.copy();
            kept.retain_common(&with(&[1.0, 2.0]), None);
            assert_eq!(read(&kept), [2.0, 1.0]);
            let missing = list.missing_from(&with(&[5.0, 2.0, 2.0, 1.0, 2.0, 2.0]), false);
            assert!(missing[..pad.len()].iter().all(|&m| m));
            assert_eq!(missing[pad.len()..], [true, true, false, false, false, false]);
        }
        let indexed = |range: std::ops::Range<i32>| {
            let mut list = DmList::default();
            for n in range {
                let key = Value::str(&n.to_string());
                list.assoc.insert(key.key(), Value::Num(n as f32));
                list.items.push(key);
            }
            list
        };
        for size in [4, 40] {
            let (left, right) = (indexed(0..size), indexed(size / 2..size * 2));
            let missing = left.missing_from(&right.items, true);
            assert_eq!(missing, left.missing_from(&right.items, false));
            assert_eq!(missing.iter().filter(|&&m| !m).count() as i32, size / 2);
            assert_eq!(left.intersection(&right.items).assoc.len() as i32, size / 2);
        }
        let mut signed = DmList::default();
        signed.items.push(Value::Num(-0.0));
        assert_eq!(signed.intersection(&nums(&[0.0; 9])).items.len(), 1);
    }

    #[test]
    fn bulk_removal_equals_removal_one_by_one() {
        let value = |n: usize| match n % 7 {
            0 => Value::Null,
            1 => Value::Num((n % 9) as f32),
            2 => Value::str(&format!("{}", n % 11)),
            3 => Value::Ref(ObjId((n % 13) as u32)),
            4 => Value::Num(if n % 4 == 0 { 0.0 } else { -0.0 }),
            5 => Value::Num(f32::NAN),
            _ => Value::Num(-f32::NAN),
        };
        let read = |list: &DmList| -> Vec<String> { list.items.iter().map(|item| format!("{:?}", item.key())).collect() };
        for (len, count) in [(3, 40), (40, 3), (9, 5), (60, 90), (200, 70)] {
            let mut list = DmList::default();
            list.items.extend((0..len).map(|n| value(n * 7)));
            for n in (0..len).step_by(2) { list.assoc.insert(value(n * 7).key(), Value::Ref(ObjId(99))); }
            let batch: Vec<Value> = (0..count).map(|n| value(n * 5 + 1)).collect();
            let (mut bulk, mut single) = (list.copy(), list.copy());
            let (mut from_bulk, mut from_single) = (Vec::new(), Vec::new());
            let any = bulk.remove_all_slice(&batch, Some(&mut from_bulk));
            for item in &batch { single.remove_one_collecting(item, Some(&mut from_single)); }
            assert_eq!(read(&bulk), read(&single));
            assert_eq!(any, bulk.items.len() < len);
            assert_eq!((bulk.assoc.len(), from_bulk.len()), (single.assoc.len(), from_single.len()));
        }
        // NaN matches identical float bit patterns and leaves distinct NaN bits alone.
        for pad_len in [0usize, 50] {
            let mut list = DmList::default();
            list.items.extend([Value::Num(f32::NAN), Value::Num(-f32::NAN), Value::Num(f32::NAN)]);
            list.items.extend((0..pad_len).map(|n| Value::Num((n + 10) as f32)));
            let mut batch = vec![Value::Num(f32::NAN), Value::Num(f32::NAN)];
            batch.extend((0..pad_len).map(|n| Value::Num((n + 1000) as f32)));
            assert!(list.remove_all_slice(&batch, None));
            assert_eq!(list.items.len(), 1 + pad_len);
            assert_eq!(list.items[0].as_num().unwrap().to_bits(), (-f32::NAN).to_bits());
        }
    }

    #[test]
    fn signed_zero_and_nan_match_consistently_on_fully_indexed_lists() {
        assert_eq!(Value::Num(-0.0).key(), Value::Num(0.0).key());
        assert_ne!(Value::Num(f32::NAN).key(), Value::Num(-f32::NAN).key());

        let mut indexed = DmList::default();
        indexed.alist = true;
        indexed.items.push(Value::Num(-0.0));
        indexed.assoc.insert(Value::Num(-0.0).key(), Value::str("neg"));
        indexed.items.push(Value::Num(f32::NAN));
        indexed.assoc.insert(Value::Num(f32::NAN).key(), Value::str("nan"));
        for i in 1..=12 {
            let k = Value::str(&format!("k{i}"));
            indexed.assoc.insert(k.key(), Value::Num(i as f32));
            indexed.items.push(k);
        }
        assert!(indexed.fully_indexed());
        assert!(indexed.contains(&Value::Num(0.0)));
        assert!(indexed.contains(&Value::Num(f32::NAN)));
        assert!(!indexed.contains(&Value::Num(-f32::NAN)));

        // Both distinct and non-distinct (small and large) missing_from agree on -0.0 and NaN.
        let mut right = DmList::default();
        right.alist = true;
        right.items.push(Value::Num(0.0));
        right.assoc.insert(Value::Num(0.0).key(), Value::str("pos"));
        right.items.push(Value::Num(f32::NAN));
        right.assoc.insert(Value::Num(f32::NAN).key(), Value::str("nan2"));
        for i in 1..=12 {
            let k = Value::str(&format!("k{i}"));
            right.assoc.insert(k.key(), Value::Num(-(i as f32)));
            right.items.push(k);
        }
        let missing_distinct = indexed.missing_from(&right.items, true);
        let missing_general = indexed.missing_from(&right.items, false);
        assert_eq!(missing_distinct, missing_general);
        assert!(missing_distinct.iter().all(|&m| !m));

        // XOR on fully_indexed lists cancels both -0.0 and NaN cleanly (no split-brain).
        let mut xored = indexed.copy();
        assert!(xored.remove_all_slice(&right.items, None));
        assert!(xored.items.is_empty());
        assert!(xored.assoc.is_empty());

        // Duplicate 0.0 / -0.0 and duplicate NaN in non-distinct RHS (both <= 8 and > 8).
        for pad in [0usize, 10] {
            let mut rhs = vec![Value::Num(0.0), Value::Num(-0.0), Value::Num(f32::NAN), Value::Num(f32::NAN)];
            rhs.extend((0..pad).map(|i| Value::str(&format!("extra{i}"))));
            let missing = indexed.missing_from(&rhs, false);
            assert_eq!(&missing[..4], &[true, false, true, false]);
            assert!(missing[4..].iter().all(|&m| m));
        }

        // Scalar XOR (`remove_first_collecting`): alist matches NaN, plain list does not.
        let mut alist_copy = indexed.copy();
        assert!(alist_copy.remove_first_collecting(&Value::Num(f32::NAN), None));
        assert!(!alist_copy.contains(&Value::Num(f32::NAN)));
        let mut plain = DmList::default();
        plain.items.extend([Value::Num(f32::NAN), Value::Num(-0.0)]);
        assert!(!plain.remove_first_collecting(&Value::Num(f32::NAN), None));
        assert!(plain.remove_first_collecting(&Value::Num(0.0), None));
        assert_eq!(plain.items.len(), 1);
    }

    #[test]
    fn pair_off_distinguishes_deleted_src_from_ref_and_global_from_world_log() {
        assert_ne!(Value::Ref(ObjId(7)).key(), Value::DeletedSrc(ObjId(7)).key());
        assert_ne!(Value::WorldLog.key(), Value::Global.key());

        for pad in [0usize, 40] {
            let mut left = DmList::default();
            left.items.extend([Value::Ref(ObjId(7)), Value::WorldLog]);
            left.items.extend((0..pad).map(|i| Value::Num((i + 1) as f32)));

            let mut other = vec![Value::DeletedSrc(ObjId(7)), Value::Global];
            other.extend((0..pad).map(|i| Value::Num((i + 1000) as f32)));

            assert!(left.intersection(&other).items.is_empty());
            let mut copy = left.copy();
            assert!(!copy.remove_all_slice(&other, None));
            assert_eq!(copy.items.len(), left.items.len());

            // Exact same variant matches on both scan and hash paths.
            let mut same = vec![Value::DeletedSrc(ObjId(7)), Value::Global];
            same.extend((0..pad).map(|i| Value::Num((i + 2000) as f32)));
            let mut ds_list = DmList::default();
            ds_list.items.extend([Value::DeletedSrc(ObjId(7)), Value::Global]);
            ds_list.items.extend((0..pad).map(|i| Value::Num((i + 3000) as f32)));
            assert_eq!(ds_list.intersection(&same).items.len(), 2);
            assert!(ds_list.remove_all_slice(&same, None));
            assert_eq!(ds_list.items.len(), pad);
        }
    }

    #[test]
    fn dropping_one_copy_of_a_repeated_key_drops_its_association() {
        let mut list = DmList::default();
        list.items.extend([Value::str("a"), Value::str("b"), Value::str("a")]);
        list.assoc.insert(Value::str("a").key(), Value::Ref(ObjId(5)));
        list.assoc.insert(Value::str("b").key(), Value::Num(2.0));
        assert_eq!(list.intersection(&[Value::str("a")]).assoc.len(), 0);
        assert_eq!(list.intersection(&[Value::str("a"), Value::str("a")]).assoc.len(), 1);
        for remove in [DmList::remove_one_collecting, DmList::remove_first_collecting] {
            let mut copy = list.copy();
            let mut removed = Vec::new();
            assert!(remove(&mut copy, &Value::str("a"), Some(&mut removed)));
            assert_eq!(copy.assoc.len(), 1);
            assert!(matches!(removed[..], [Value::Ref(ObjId(5))]));
        }
        let mut objects = DmList::default();
        objects.items.extend((0..10).map(|i| Value::Ref(ObjId(i % 5))));
        for i in 0..5 { objects.assoc.insert(Key::Ref(ObjId(i)), Value::Num(1.0)); }
        let batch: Vec<Value> = (0..4).map(|i| Value::Ref(ObjId(i))).collect();
        objects.remove_all_slice(&batch, None);
        assert_eq!((objects.items.len(), objects.assoc.len()), (6, 1));
    }

    #[test]
    fn values_sum_follows_item_and_association_edits_through_aliases() {
        let value = Value::list(vec![Value::Num(1.0), Value::Num(1.0), Value::Num(2.0)]);
        let Value::List(alias) = &value else { unreachable!() };
        alias.borrow_mut().assoc.insert(Value::Num(1.0).key(), Value::Num(3.0));
        alias.borrow_mut().assoc.insert(Value::Num(2.0).key(), Value::Num(4.0));
        assert_eq!(value.values_sum(), 7.0);
        alias.borrow_mut().items.pop();
        assert_eq!(value.values_sum(), 3.0);
        alias.borrow_mut().assoc.insert(Value::Num(1.0).key(), Value::Num(2.0));
        assert_eq!(value.values_sum(), 2.0);
    }

    #[test]
    fn membership_copies_detach_on_removal_and_mixed_values() {
        let mut assoc = Associations::default();
        for i in 0..12 { assoc.insert(Key::Path(i), Value::Num(0.0)); }
        let mut copy = assoc.clone();
        assert!(copy.remove(&Key::Ref(ObjId(2))).is_none());
        assert!(copy.remove(&Key::Path(2)).is_some());
        copy.insert(Key::Path(3), Value::Num(-0.0));
        copy.insert(Key::Ref(ObjId(4)), Value::str("mixed"));
        assert_eq!(assoc.len(), 12);
        assert_eq!(assoc.get(&Key::Path(3)).unwrap().as_num().unwrap().to_bits(), 0);
        assert_eq!(copy.get(&Key::Path(3)).unwrap().as_num().unwrap().to_bits(), (-0.0f32).to_bits());
        assert!(copy.get(&Key::Path(2)).is_none());
        assert_eq!(copy.values().count(), 12);
    }

    #[test]
    fn associations_detach_across_promotion_removal_and_clear() {
        let mut map = Associations::default();
        map.insert(Key::Null, Value::Num(1.0));
        let singleton = map.clone();
        for i in 1..Associations::SMALL_LIMIT {
            map.insert(Key::Num(i as u32), Value::Null);
        }
        let small = map.clone();
        map.insert(Key::Log, Value::WorldLog);
        let large = map.clone();
        assert_eq!(map.remove(&Key::Null).unwrap().as_num(), Some(1.0));
        assert_eq!(map.insert(Key::Log, Value::Null).unwrap().type_name(), "world.log");
        map.clear();
        assert_eq!(map.values().count(), 0);
        assert_eq!(singleton.len(), 1);
        assert_eq!(small.len(), Associations::SMALL_LIMIT);
        assert!(!small.contains_key(&Key::Log));
        assert!(large.contains_key(&Key::Null));
        assert!(matches!(large.get(&Key::Log), Some(Value::WorldLog)));
    }

    #[test]
    fn plain_and_interpolated_text_use_the_same_association_key() {
        let plain = Value::str("ab").key();
        let rich = Text::concat(&Text::plain("a"), &Text::plain("b"));
        assert!(rich.is_rich());
        let rich = Value::Text(rich).key();
        let mut map = HashMap::default();
        map.insert(plain.clone(), 1);
        assert_eq!(map.insert(rich, 2), Some(1));
        assert_eq!(map.get(&plain), Some(&2));
    }

    #[test]
    fn attached_lists_preserve_multiple_owners_and_detach_on_copy() {
        let mut list = DmList::default();
        list.set_appearances(ObjId(7));
        list.set_contents_of(ObjId(0));
        list.set_args_of(u64::MAX);
        list.set_appearances(ObjId(9));
        assert_eq!(list.appearances(), Some(ObjId(9)));
        assert_eq!(list.contents_of(), Some(ObjId(0)));
        assert_eq!(list.args_of(), Some(u64::MAX));
        assert!(list.copy().is_plain());
    }

    #[test]
    fn alist_iter_order_is_a_strict_total_order_on_large_mixed_keys() {
        let mut list = DmList::default();
        list.alist = true;
        // >25 mixed keys across Null, Text, Path, and finite/non-finite Num
        // so driftsort exercises its non-smallsort paths without panicking.
        for i in (0..26).rev() {
            let label = format!("k{:02}", i);
            list.items.push(Value::str(&label));
            if i == 13 {
                list.items.push(Value::Null);
            }
            if i == 7 {
                list.items.push(Value::Path(NodeIndex::new(3)));
            }
            if i == 19 {
                list.items.push(Value::Path(NodeIndex::new(1)));
            }
        }
        for n in [f32::INFINITY, f32::NAN, 10.0, -0.0, 0.0, -5.0, f32::NEG_INFINITY, -f32::NAN] {
            list.items.push(Value::Num(n));
        }

        let ordered = list.iter_order();
        let mut into = Vec::new();
        list.iter_order_into(&mut into);
        assert_eq!(ordered.len(), into.len());
        for (a, b) in ordered.iter().zip(&into) {
            assert_eq!(alist_key_cmp(a, b), std::cmp::Ordering::Equal);
        }

        // Verify Null < Text (sorted) < Path (stable order preserved) < Num (total_cmp).
        assert!(matches!(ordered[0], Value::Null));
        for i in 0..26 {
            let expected = format!("k{:02}", i);
            assert!(matches!(&ordered[1 + i], Value::Text(t) if t.as_str() == expected));
        }
        assert!(matches!(ordered[27], Value::Path(p) if p == NodeIndex::new(1)));
        assert!(matches!(ordered[28], Value::Path(p) if p == NodeIndex::new(3)));
        let nums: Vec<f32> = ordered[29..].iter().map(|v| match v {
            Value::Num(n) => *n,
            other => panic!("expected Num, got {other:?}"),
        }).collect();
        assert!(nums[0].is_nan() && nums[0].is_sign_negative());
        assert_eq!(nums[1], f32::NEG_INFINITY);
        assert_eq!(nums[2], -5.0);
        assert_eq!(nums[3].to_bits(), (-0.0f32).to_bits());
        assert_eq!(nums[4].to_bits(), 0.0f32.to_bits());
        assert_eq!(nums[5], 10.0);
        assert_eq!(nums[6], f32::INFINITY);
        assert!(nums[7].is_nan() && nums[7].is_sign_positive());
    }

    #[test]
    fn borrowed_assoc_lookup_replace_and_alist_dead_pruning() {
        // Test get_value, replace_existing, and remove_value across One -> Small -> Table and CoW copies.
        let mut assoc = Associations::default();
        let k0 = Value::str("k0");
        assert!(assoc.replace_existing(&k0, Value::Num(1.0)).is_err());
        assoc.insert(k0.key(), Value::Num(1.0));
        assert_eq!(assoc.get_value(&k0).and_then(Value::as_num), Some(1.0));
        assert_eq!(assoc.replace_existing(&k0, Value::Num(2.0)).unwrap().as_num(), Some(1.0));
        let cow_one = assoc.clone();
        assert!(assoc.replace_existing(&Value::str("missing"), Value::Num(9.0)).is_err());
        assert_eq!(cow_one.get_value(&k0).and_then(Value::as_num), Some(2.0));

        // Grow to Table (> SMALL_LIMIT) and verify rich-text borrowed lookup/overwrite/remove.
        for i in 1..=12 {
            assoc.insert(Value::str(&format!("k{i}")).key(), Value::Num(i as f32));
        }
        let rich = Value::Text(Text::concat(&Text::plain("k"), &Text::plain("10")));
        assert_eq!(assoc.get_value(&rich).and_then(Value::as_num), Some(10.0));
        assert_eq!(assoc.replace_existing(&rich, Value::Num(100.0)).unwrap().as_num(), Some(10.0));
        assert_eq!(assoc.get_value(&Value::str("k10")).and_then(Value::as_num), Some(100.0));
        assert_eq!(assoc.remove_value(&rich).and_then(|v| v.as_num()), Some(100.0));
        assert!(assoc.get_value(&Value::str("k10")).is_none());

        // VarsKeyIndex O(1) text membership.
        let idx = VarsKeyIndex::new(vec![Value::str("name"), Value::str("loc"), Value::str("vars")]);
        assert!(idx.contains_text(&Text::plain("name")));
        assert!(idx.contains_text(&Text::concat(&Text::plain("na"), &Text::plain("me"))));
        assert!(!idx.contains_text(&Text::plain("missing")));

        // D-07: is_atom_view covers vars, overlays/underlays, verbs.
        for setup in [
            |l: &mut DmList| l.set_vars_of(ObjId(1)),
            |l: &mut DmList| l.set_appearances(ObjId(2)),
            |l: &mut DmList| l.set_verbs_of(ObjId(3)),
        ] {
            let mut l = DmList::default();
            setup(&mut l);
            assert!(l.is_atom_view());
            let cell = ListCell::new(l);
            assert!(cell.is_atom_view());
        }

        // D-08: alist dead-ObjId pruning.
        let mut al = DmList::default();
        al.alist = true;
        al.items.extend([Value::Num(1.0), Value::Ref(ObjId(5)), Value::Ref(ObjId(6))]);
        al.assoc.insert(Value::Num(1.0).key(), Value::str("one"));
        al.assoc.insert(Key::Ref(ObjId(5)), Value::Ref(ObjId(99)));
        al.assoc.insert(Key::Ref(ObjId(6)), Value::str("alive"));
        let is_alive = |id: ObjId| id != ObjId(5);
        assert!(al.has_dead_refs(is_alive));
        assert_eq!(al.live_len(is_alive), 2);
        assert_eq!(al.live_iter_order(is_alive).len(), 2);
        let mut removed = Vec::new();
        assert_eq!(al.prune_dead_refs(is_alive, Some(&mut removed)), 1);
        assert_eq!(al.items.len(), 2);
        assert!(al.assoc.get_value(&Value::Ref(ObjId(5))).is_none());
        assert_eq!(removed.len(), 2);
    }

    #[test]
    fn alist_key_only_append_uses_membership_and_tracks_ref_keys_and_sym_diff() {
        // Key-only append on an alist inserts Value::Null into assoc so it stays fully_indexed()
        // and uses AssocStorage::Membership for ObjId keys.
        let mut al = DmList::default();
        al.init_alist(false, 1);
        assert!(al.is_clean_alist(1));
        for i in 1..=32u32 {
            al.add_all(&Value::Ref(ObjId(i)));
            al.add_all(&Value::Ref(ObjId(i))); // dedup
        }
        assert_eq!(al.items.len(), 32);
        assert!(al.fully_indexed());
        assert!(al.has_ref_keys);
        assert!(matches!(al.assoc.0.as_deref(), Some(AssocStorage::Membership(_))));
        assert!(al.contains(&Value::Ref(ObjId(17))));
        assert!(!al.contains(&Value::Ref(ObjId(999))));

        // Pruning at epoch 5 keeps has_ref_keys = true while live refs remain,
        // and resets has_ref_keys = false once all refs are pruned.
        assert_eq!(al.prune_dead_refs_with_epoch(|id| id.0 <= 20, 5, None), 12);
        assert_eq!(al.items.len(), 20);
        assert!(al.has_ref_keys);
        assert!(al.is_clean_alist(5));
        assert!(!al.is_clean_alist(6));
        assert_eq!(al.prune_dead_refs_with_epoch(|_| false, 6, None), 20);
        assert_eq!(al.items.len(), 0);
        assert!(!al.has_ref_keys);
        assert!(al.is_clean_alist(999));

        // String-keyed alist stays has_ref_keys = false across updates & try_update_assoc_num.
        let mut str_al = DmList::default();
        str_al.init_alist(false, 1);
        str_al.put_alist_assoc(&Value::str("hp"), Value::Num(10.0), true, || {});
        assert!(!str_al.has_ref_keys);
        assert!(str_al.is_clean_alist(42));
        assert_eq!(str_al.try_update_assoc_num(&Value::str("hp"), |n| n + 5.0), Some(15.0));
        assert_eq!(str_al.get_plain_assoc(&Value::str("hp")).and_then(Value::as_num), Some(15.0));
        assert!(!str_al.has_ref_keys);
        assert!(str_al.is_clean_alist(42));

        // sym_diff identical fast path + non-identical direct construction.
        let mut a = DmList::default();
        a.items.extend([Value::str("a"), Value::str("b"), Value::str("a")]);
        a.assoc.insert(Value::str("a").key(), Value::Num(1.0));
        a.assoc.insert(Value::str("b").key(), Value::Num(2.0));
        assert!(a.sym_diff(&a).items.is_empty());

        let mut b = DmList::default();
        b.items.extend([Value::str("a"), Value::str("c")]);
        b.assoc.insert(Value::str("c").key(), Value::Num(3.0));
        let diff = a.sym_diff(&b);
        assert_eq!(diff.items.len(), 3);
        assert!(diff.items[0].dm_eq(&Value::str("a")));
        assert!(diff.items[1].dm_eq(&Value::str("b")));
        assert!(diff.items[2].dm_eq(&Value::str("c")));
        // Losing one copy of "a" drops "a"'s association; "b" and "c" keep theirs.
        assert!(diff.assoc.get_value(&Value::str("a")).is_none());
        assert_eq!(diff.assoc.get_value(&Value::str("b")).and_then(Value::as_num), Some(2.0));
        assert_eq!(diff.assoc.get_value(&Value::str("c")).and_then(Value::as_num), Some(3.0));
    }

    #[test]
    fn assoc_upsert_and_live_iter_detach_and_watchers() {
        // 1. Single-probe upsert across None -> One -> Small -> Membership -> Table + CoW copies.
        let mut l = DmList::default();
        assert!(l.fully_indexed());
        for i in 1..=20usize {
            let mut retained = false;
            assert!(l.put_plain_assoc(&Value::Path(NodeIndex::new(i)), Value::Num(1.0), || retained = true).is_none());
            assert!(retained);
        }
        assert!(l.fully_indexed());
        assert!(matches!(l.assoc.0.as_deref(), Some(AssocStorage::Membership(_))));
        // Overwrite existing Membership entry with same scalar -> retains membership and returns old.
        let mut retained = false;
        let old = l.put_plain_assoc(&Value::Path(NodeIndex::new(5)), Value::Num(1.0), || retained = true);
        assert!(!retained);
        assert_eq!(old.and_then(|v| v.as_num()), Some(1.0));
        assert_eq!(l.items.len(), 20);
        // CoW clone preserves shared Membership on same-scalar write and detaches on differing value.
        let copy = l.copy();
        let old2 = l.put_plain_assoc(&Value::Path(NodeIndex::new(5)), Value::Num(99.0), || {});
        assert_eq!(old2.and_then(|v| v.as_num()), Some(1.0));
        assert_eq!(l.get_plain_assoc(&Value::Path(NodeIndex::new(5))).and_then(Value::as_num), Some(99.0));
        assert_eq!(copy.get_plain_assoc(&Value::Path(NodeIndex::new(5))).and_then(Value::as_num), Some(1.0));
        // Null key support + mixed positional key detection after plain push.
        assert!(l.put_plain_assoc(&Value::Null, Value::Num(7.0), || {}).is_none());
        assert!(l.fully_indexed());
        assert!(l.try_push_plain(Value::str("pos")).is_ok());
        assert!(!l.fully_indexed());
        let mut ret_pos = false;
        assert!(l.put_plain_assoc(&Value::str("pos"), Value::Num(42.0), || ret_pos = true).is_none());
        assert!(!ret_pos, "positional key must not be duplicated when later associated");
        assert!(l.fully_indexed());

        // 1b. Assoc-only O(1) fast-path & edge cases: Cut, Swap, numeric overwrite, duplicates, recovery.
        let mut tc = DmList::default();
        assert!(tc.fully_indexed());
        for i in 1..=64usize {
            let mut retained = false;
            assert!(tc.put_plain_assoc(&Value::Path(NodeIndex::new(i)), Value::Num(1.0), || retained = true).is_none());
            assert!(retained);
            assert!(tc.fully_indexed());
        }
        assert_eq!(tc.items.len(), 64);
        assert_eq!(tc.assoc.len(), 64);
        // Swap preserves full_index and keys.
        tc.items.swap(0, 63);
        assert!(tc.fully_indexed());
        let mut retained = false;
        assert_eq!(tc.put_plain_assoc(&Value::Path(NodeIndex::new(1)), Value::Num(1.0), || retained = true).and_then(|v| v.as_num()), Some(1.0));
        assert!(!retained);
        assert_eq!(tc.items.len(), 64);
        // Cut removes key & its assoc while preserving full_index.
        let cut_key = tc.items.remove(0);
        tc.assoc.remove_value(&cut_key);
        assert!(tc.fully_indexed());
        assert_eq!(tc.items.len(), 63);
        // Re-inserting cut key pushes it back in O(1) without duplicating.
        let mut retained = false;
        assert!(tc.put_plain_assoc(&cut_key, Value::Num(1.0), || retained = true).is_none());
        assert!(retained);
        assert_eq!(tc.items.len(), 64);
        assert!(tc.fully_indexed());
        // Numeric overwrite (like L[1] = "z") clears old key's assoc, dropping full_index until "z" is associated.
        let old_slot0 = std::mem::replace(&mut tc.items[0], Value::str("z"));
        tc.assoc.remove_value(&old_slot0);
        assert!(!tc.fully_indexed());
        let mut retained = false;
        assert!(tc.put_plain_assoc(&Value::str("z"), Value::Num(7.0), || retained = true).is_none());
        assert!(!retained, "existing positional item must not be duplicated");
        assert_eq!(tc.items.len(), 64);
        assert!(tc.fully_indexed(), "associating the lone positional item restores full_index");
        // Duplicate positional keys drop full_index and never duplicate further on assoc write.
        let mut dup = DmList::default();
        dup.items.extend([Value::str("a"), Value::str("a")]);
        assert!(!dup.fully_indexed());
        let mut retained = false;
        assert!(dup.put_plain_assoc(&Value::str("a"), Value::Num(5.0), || retained = true).is_none());
        assert!(!retained);
        assert_eq!(dup.items.len(), 2);
        assert!(!dup.fully_indexed());
        assert_eq!(dup.get_plain_assoc(&Value::str("a")).and_then(Value::as_num), Some(5.0));

        // 2. LiveIterDetach CoW behavior and watcher preservation/invalidation.
        let mut plain = DmList::default();
        for i in 1..=10 {
            assert!(plain.try_push_plain(Value::Num(i as f32)).is_ok());
        }
        let valid = Rc::new(std::cell::Cell::new(true));
        plain.watch_items(&valid);
        let h1 = plain.attach_live_iter();
        let h2 = plain.attach_live_iter();
        assert!(Rc::ptr_eq(&h1, &h2), "nested iterators share one detach handle");
        assert!(valid.get(), "attach_live_iter must preserve view_watchers");
        assert!(!h1.is_detached());
        // Mutating via try_push_plain triggers DerefMut -> invalidates watcher AND detaches snapshot!
        assert!(plain.try_push_plain(Value::Num(99.0)).is_ok());
        assert!(!valid.get(), "mutation must invalidate view_watchers");
        assert!(h1.is_detached());
        let snap = h1.take_snap().unwrap();
        assert_eq!(snap.len(), 10);
        assert_eq!(snap[9].as_num(), Some(10.0));
        assert_eq!(plain.items.len(), 11);

        // 3. Non-plain lists reject try_push_plain without mutating.
        let mut al = DmList::default();
        al.init_alist(false, 1);
        assert!(al.try_push_plain(Value::Num(1.0)).is_err());
        assert!(al.items.is_empty());

        #[cfg(feature = "jit")]
        {
            // Verify ValueNumJitLayout round-trips and JIT read/write checkout watcher semantics.
            let layout = value_num_write_jit_layout().expect("expected verified JIT value layout");
            for sample in [0.0_f32, -0.0_f32, 1.0_f32, -123.5_f32, f32::INFINITY, f32::NAN] {
                let words = layout.num_zero_words;
                let mut raw = [0u8; 16];
                raw[0..8].copy_from_slice(&words[0].to_ne_bytes());
                raw[8..16].copy_from_slice(&words[1].to_ne_bytes());
                raw[layout.f32_off..layout.f32_off + 4].copy_from_slice(&sample.to_ne_bytes());
                let v: Value = unsafe { std::ptr::read(raw.as_ptr().cast::<Value>()) };
                assert!(matches!(v, Value::Num(n) if n.to_bits() == sample.to_bits()));
                assert_eq!(raw[layout.tag_off], layout.num_tag);
            }
            if let Some(nw) = layout.null_words {
                let mut raw = [0u8; 16];
                raw[0..8].copy_from_slice(&nw[0].to_ne_bytes());
                raw[8..16].copy_from_slice(&nw[1].to_ne_bytes());
                let v: Value = unsafe { std::ptr::read(raw.as_ptr().cast::<Value>()) };
                assert!(matches!(v, Value::Null));
            }
            let mut watched = DmList::default();
            watched.items.extend([Value::Num(1.0), Value::Num(2.0)]);
            let w_ok = Rc::new(std::cell::Cell::new(true));
            watched.watch_items(&w_ok);
            let (vec, assoc_empty) = watched.jit_take_items_for_read().unwrap();
            assert!(assoc_empty);
            assert_eq!(vec.len(), 2);
            watched.jit_restore_items_raw(vec);
            assert!(w_ok.get(), "read checkout + restore must preserve view_watchers");
            let (mut vec2, _) = watched.jit_take_items_for_write().unwrap();
            assert!(!w_ok.get(), "write checkout must invalidate view_watchers");
            vec2.push(Value::Num(3.0));
            watched.jit_restore_items_raw(vec2);
            assert_eq!(watched.items.len(), 3);
        }
    }
}

fn alist_key_cmp(a: &Value, b: &Value) -> std::cmp::Ordering {
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Null => 0,
            Value::Text(_) => 1,
            Value::Num(_) => 3,
            _ => 2,
        }
    }
    rank(a).cmp(&rank(b)).then_with(|| match (a, b) {
        (Value::Text(x), Value::Text(y)) => x.as_str().cmp(y.as_str()),
        (Value::Num(x), Value::Num(y)) => x.total_cmp(y),
        _ => std::cmp::Ordering::Equal,
    })
}
