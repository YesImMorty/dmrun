//! Compact interned symbols for DM variable, proc, and global names.

use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Sym(pub u32);

macro_rules! define_syms {
    ($($konst:ident => $text:literal),* $(,)?) => {
        pub mod sym {
            use super::Sym;
            #[allow(non_camel_case_types)]
            #[repr(u32)]
            enum Idx { $($konst),* }
            $(pub const $konst: Sym = Sym(Idx::$konst as u32);)*
            pub(super) const BUILTINS: &[&str] = &[$($text),*];
        }
    };
}

define_syms! {
    ICON => "icon",
    ICON_STATE => "icon_state",
    LAYER => "layer",
    PLANE => "plane",
    DIR => "dir",
    COLOR => "color",
    ALPHA => "alpha",
    PIXEL_X => "pixel_x",
    PIXEL_Y => "pixel_y",
    PIXEL_W => "pixel_w",
    PIXEL_Z => "pixel_z",
    NAME => "name",
    DESC => "desc",
    APPEARANCE_FLAGS => "appearance_flags",
    BLEND_MODE => "blend_mode",
    INVISIBILITY => "invisibility",
    TRANSFORM => "transform",
    MAPTEXT => "maptext",
    MAPTEXT_WIDTH => "maptext_width",
    MAPTEXT_HEIGHT => "maptext_height",
    MAPTEXT_X => "maptext_x",
    MAPTEXT_Y => "maptext_y",
    RENDER_SOURCE => "render_source",
    RENDER_TARGET => "render_target",
    MOUSE_OPACITY => "mouse_opacity",
    SCREEN_LOC => "screen_loc",
    VIS_FLAGS => "vis_flags",
    GENDER => "gender",
    SUFFIX => "suffix",
    OVERLAYS => "overlays",
    UNDERLAYS => "underlays",

    TYPE => "type",
    PARENT_TYPE => "parent_type",
    LOC => "loc",
    LOCS => "locs",
    CONTENTS => "contents",
    VARS => "vars",
    X => "x",
    Y => "y",
    Z => "z",
    PIXLOC => "pixloc",
    APPEARANCE => "appearance",
    FILTERS => "filters",
    SCREEN => "screen",
    IMAGES => "images",
    VERBS => "verbs",
    VIS_CONTENTS => "vis_contents",
    VIS_LOCS => "vis_locs",
    SEE_INVISIBLE => "see_invisible",
    STATPANEL => "statpanel",
    TAG => "tag",
    KEY => "key",
    CKEY => "ckey",
    MOB => "mob",
    CLIENT => "client",
    WORLD => "world",
    GLOBAL => "global",
    PROC => "proc",

    TIME => "time",
    MAXX => "maxx",
    MAXY => "maxy",
    MAXZ => "maxz",
    LOG => "log",
    CPU => "cpu",
    TICK_USAGE => "tick_usage",
    FPS => "fps",
    TICK_LAG => "tick_lag",
    VIEW => "view",
    AREA => "area",
    TURF => "turf",
    ICON_SIZE => "icon_size",
    MAP_FORMAT => "map_format",
    REALTIME => "realtime",
    TIMEOFDAY => "timeofday",
    SYSTEM_TYPE => "system_type",
    TIMEZONE => "timezone",
    PROCESS => "process",
    PORT => "port",
    REACHABLE => "reachable",
    PARAMS => "params",
    MAP_CPU => "map_cpu",
    CONNECTION => "connection",
    ADDRESS => "address",
    COMPUTER_ID => "computer_id",
    BYOND_VERSION => "byond_version",
    BYOND_BUILD => "byond_build",
    PERSPECTIVE => "perspective",
    EYE => "eye",

    PARTICLES => "particles",
    OVERRIDE => "override",
    OPACITY => "opacity",
    SIGHT => "sight",
    GLIDE_SIZE => "glide_size",
    STEP_X => "step_x",
    STEP_Y => "step_y",
    LEN => "len",
    SIZE => "size",
    CALLER => "caller",
    CALLEE => "callee",
    DENSITY => "density",
    BOUND_X => "bound_x",
    BOUND_Y => "bound_y",
    BOUND_WIDTH => "bound_width",
    BOUND_HEIGHT => "bound_height",

    SRC => "src",
    USR => "usr",
    ARGS => "args",
    DOT => ".",
    NEW => "New",
    MOVE => "Move",

    STAT_NAME => "text",
    INDEX => "index",
    MATCH => "match",
    GROUP => "group",
    NEXT => "next",
    WAIT => "wait",
    CHANNEL => "channel",
    VOLUME => "volume",
    REPEAT => "repeat",
    FREQUENCY => "frequency",
    PAN => "pan",
    STATUS => "status",
    FALLOFF => "falloff",
    OFFSET => "offset",
    FILE => "file",
    FLAGS => "flags",
    SHOW_POPUP_MENUS => "show_popup_menus",
    ANIMATE_MOVEMENT => "animate_movement",
    EMPTY_NAME => "",
    STEP_SIZE_PROC => "step_size",
    DEL_PROC => "Del",
    STAT_PROC => "Stat",
    ENTER_PROC => "Enter",
    ENTERED_PROC => "Entered",
    EXIT_PROC => "Exit",
    EXITED_PROC => "Exited",
    BUMP_PROC => "Bump",
    CROSS_PROC => "Cross",
    CROSSED_PROC => "Crossed",
    UNCROSS_PROC => "Uncross",
    UNCROSSED_PROC => "Uncrossed",
    LIGHT_ON => "light_on",
    LIGHT_POWER => "light_power",
    LIGHT_RANGE => "light_range",
    LIGHT_SYSTEM => "light_system",
    LIGHT_ANGLE => "light_angle",
    LIGHT_COLOR => "light_color",
    LUMINOSITY => "luminosity",
    INFRA_LUMINOSITY => "infra_luminosity",
    SEE_IN_DARK => "see_in_dark",
    SEE_INFRARED => "see_infrared",
    MOUSE_DROP_ZONE => "mouse_drop_zone",

    A => "a",
    B => "b",
    C => "c",
    D => "d",
    E => "e",
    F => "f",
    BOUNDS => "bounds",
    CACHE_LIFESPAN => "cache_lifespan",
    EXECUTOR => "executor",
    INTERNET_ADDRESS => "internet_address",
    URL => "url",
    LOOP_CHECKS => "loop_checks",
    VISIBILITY => "visibility",
    GAME_STATE => "game_state",
    SLEEP_OFFLINE => "sleep_offline",
    MOUSE_DRAG_POINTER => "mouse_drag_pointer",
    MOUSE_DROP_POINTER => "mouse_drop_pointer",
    MOUSE_OVER_POINTER => "mouse_over_pointer",
    MOUSE_POINTER_ICON => "mouse_pointer_icon",
    ADD => "Add",
    FIND => "Find",
    COPY => "Copy",
    CUT => "Cut",
    REMOVE => "Remove",
    REMOVE_ALL => "RemoveAll",
    INSERT => "Insert",
    JOIN => "Join",
    SWAP => "Swap",
    SPLICE => "Splice",
    CLEAR => "Clear",
    COMMAND => "Command",
    CD => "cd",
    EOF => "eof",
    WIDTH => "width",
    HEIGHT => "height",
    COUNT => "count",
    SPAWNING => "spawning",
    BOUND1 => "bound1",
    BOUND2 => "bound2",
    PIXEL_STEP_SIZE => "pixel_step_size",
    INACTIVITY => "inactivity",
    PRIORITY => "priority",
}

// Names used through string lookups that do not need a compile-time symbol.
const PREINTERNED_NAMES: &[&str] = &[
    "Click",
    "MouseDown",
    "MouseUp",
    "MouseDrag",
    "MouseDrop",
    "operator[]",
    "operator[]=",
    "operator\"\"",
    "hidden",
    "instant",
    "category",
];

/// Fast interner mapping `&str <-> Sym(u32)` without storing duplicate string keys.
pub struct SymTable {
    strings: Vec<Box<str>>,
    hashes: Vec<u64>,
    buckets: Vec<u32>,
    mask: usize,
}

const EMPTY_BUCKET: u32 = u32::MAX;

#[inline]
fn hash_str(s: &str) -> u64 {
    let mut h = foldhash::fast::FixedState::with_seed(0x9e37_79b9_7f4a_7c15).build_hasher_fix();
    h.write(s.as_bytes());
    h.finish()
}

trait FixedStateExt {
    fn build_hasher_fix(&self) -> foldhash::fast::FoldHasher<'static>;
}

impl FixedStateExt for foldhash::fast::FixedState {
    #[inline]
    fn build_hasher_fix(&self) -> foldhash::fast::FoldHasher<'static> {
        use std::hash::BuildHasher;
        self.build_hasher()
    }
}

impl SymTable {
    pub fn new() -> Self {
        let mut table = Self {
            strings: Vec::with_capacity(4096),
            hashes: Vec::with_capacity(4096),
            buckets: vec![EMPTY_BUCKET; 8192],
            mask: 8191,
        };
        for (i, &s) in sym::BUILTINS.iter().enumerate() {
            let sym = table.intern(s);
            debug_assert_eq!(sym.0 as usize, i);
        }
        for &name in PREINTERNED_NAMES {
            table.intern(name);
        }
        table
    }

    #[inline]
    pub fn resolve(&self, sym: Sym) -> &str {
        &self.strings[sym.0 as usize]
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn heap_bytes(&self) -> usize {
        use std::mem::size_of;

        self.strings.capacity() * size_of::<Box<str>>()
            + self.strings.iter().map(|s| s.len()).sum::<usize>()
            + self.hashes.capacity() * size_of::<u64>()
            + self.buckets.capacity() * size_of::<u32>()
    }

    #[inline]
    pub fn get(&self, s: &str) -> Option<Sym> {
        let h = hash_str(s);
        let mut slot = (h as usize) & self.mask;
        loop {
            let idx = self.buckets[slot];
            if idx == EMPTY_BUCKET {
                return None;
            }
            let i = idx as usize;
            if self.hashes[i] == h && &*self.strings[i] == s {
                return Some(Sym(idx));
            }
            slot = (slot + 1) & self.mask;
        }
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> Sym {
        let h = hash_str(s);
        let mut slot = (h as usize) & self.mask;
        loop {
            let idx = self.buckets[slot];
            if idx == EMPTY_BUCKET {
                let new_idx = self.strings.len() as u32;
                self.strings.push(s.into());
                self.hashes.push(h);
                self.buckets[slot] = new_idx;
                if (self.strings.len() * 10) >= (self.buckets.len() * 7) {
                    self.rehash();
                }
                return Sym(new_idx);
            }
            let i = idx as usize;
            if self.hashes[i] == h && &*self.strings[i] == s {
                return Sym(idx);
            }
            slot = (slot + 1) & self.mask;
        }
    }

    fn rehash(&mut self) {
        let new_cap = (self.buckets.len() * 2).max(16);
        let new_mask = new_cap - 1;
        let mut buckets = vec![EMPTY_BUCKET; new_cap];
        for (idx, &h) in self.hashes.iter().enumerate() {
            let mut slot = (h as usize) & new_mask;
            while buckets[slot] != EMPTY_BUCKET {
                slot = (slot + 1) & new_mask;
            }
            buckets[slot] = idx as u32;
        }
        self.buckets = buckets;
        self.mask = new_mask;
    }
}

impl Default for SymTable {
    fn default() -> Self {
        Self::new()
    }
}
