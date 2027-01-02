use crate::fast::{HashMap, HashSet};
use std::time::Instant;
use crate::value::{ObjId, Value};

pub struct RegexState {
    pub(crate) re: std::rc::Rc<super::regex::CompiledRegex>,
    pub(crate) global: bool,
}

impl RegexState {
    pub fn is_global(&self) -> bool {
        self.global
    }
    pub fn set_global(&mut self, g: bool) {
        self.global = g;
    }
}

pub struct RustgJob {
    pub(super) receiver: std::sync::mpsc::Receiver<String>,
    pub(super) iconforge_output: Option<String>,
}

/// One walk*() in progress (BYOND keeps one per movable).
pub struct Walk {
    pub mover: ObjId,
    /// walk, walk_to, walk_towards, walk_away or walk_rand.
    pub kind: &'static str,
    pub dir: i32,
    pub target: Value,
    /// Min (walk_to) or Max (walk_away).
    pub range: f32,
    /// Ticks between steps (at least one).
    pub lag: f32,
    /// World time of the next step.
    pub due: f32,
}

/// Cached spatial metadata for a turf-direct oversized movable atom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OversizedEntry {
    pub z: i32,
    pub x: i32,
    pub y: i32,
    pub min_cx: i32,
    pub max_cx: i32,
    pub min_cy: i32,
    pub max_cy: i32,
    pub reach_tiles: i32,
}

impl OversizedEntry {
    #[inline]
    pub fn new(z: i32, x: i32, y: i32, reach_tiles: i32) -> Self {
        let reach_tiles = reach_tiles.clamp(1, 16);
        let min_cx = x.saturating_sub(reach_tiles) >> 4;
        let max_cx = x.saturating_add(reach_tiles) >> 4;
        let min_cy = y.saturating_sub(reach_tiles) >> 4;
        let max_cy = y.saturating_add(reach_tiles) >> 4;
        Self {
            z,
            x,
            y,
            min_cx,
            max_cx,
            min_cy,
            max_cy,
            reach_tiles,
        }
    }

    #[inline]
    pub fn spans_multiple_chunks(&self) -> bool {
        self.min_cx != self.max_cx || self.min_cy != self.max_cy
    }

    #[inline]
    pub fn overlaps_tile_aabb(&self, min_tx: i32, min_ty: i32, max_tx: i32, max_ty: i32) -> bool {
        self.x.saturating_add(self.reach_tiles) >= min_tx
            && self.x.saturating_sub(self.reach_tiles) <= max_tx
            && self.y.saturating_add(self.reach_tiles) >= min_ty
            && self.y.saturating_sub(self.reach_tiles) <= max_ty
    }
}

/// Bounded per-VM cache for browser/desktop sound path resolution.
pub const MAX_BROWSER_SOUND_CACHE_ENTRIES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundFileStamp {
    pub len: u64,
    pub modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    pub dev: u64,
    #[cfg(unix)]
    pub ino: u64,
    #[cfg(unix)]
    pub ctime: i64,
    #[cfg(unix)]
    pub ctime_nsec: i64,
}

impl SoundFileStamp {
    pub fn from_metadata(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                len: meta.len(),
                modified: meta.modified().ok(),
                dev: meta.dev(),
                ino: meta.ino(),
                ctime: meta.ctime(),
                ctime_nsec: meta.ctime_nsec(),
            }
        }
        #[cfg(not(unix))]
        {
            Self {
                len: meta.len(),
                modified: meta.modified().ok(),
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct BrowserSoundCacheEntry {
    pub stamp: SoundFileStamp,
    /// `None` means the original path passed through untouched;
    /// `Some(path)` is the content-addressed `data/dmrun-rsc/snd-...` snapshot.
    pub resolved: Option<String>,
}

#[derive(Default)]
pub struct BrowserSoundCache {
    entries: Option<lru::LruCache<String, BrowserSoundCacheEntry>>,
}

impl BrowserSoundCache {
    pub fn get(&mut self, key: &str) -> Option<&BrowserSoundCacheEntry> {
        self.entries.as_mut()?.get(key)
    }

    pub fn insert(&mut self, key: String, entry: BrowserSoundCacheEntry) {
        let cap = std::num::NonZeroUsize::new(MAX_BROWSER_SOUND_CACHE_ENTRIES).unwrap();
        self.entries
            .get_or_insert_with(|| lru::LruCache::new(cap))
            .put(key, entry);
    }
}

#[derive(Default)]
pub struct ExtState {
    pub byond_api: crate::byond_api::Extensions,
    pub extension_counts: HashMap<(String, String, &'static str), u64>,
    /// Player port (native when enabled, otherwise HTTP), zero for an offline VM.
    pub world_port: u16,
    pub world_address: Option<crate::text::Text>,
    /// Operator-configured BYOND Hub overrides (`[byond_hub]` / CLI / env).
    pub byond_hub_override: Option<String>,
    pub byond_hub_password_override: Option<String>,
    pub byond_hub_visibility_override: Option<bool>,
    pub byond_hub_address_override: Option<String>,
    pub native_resources: Option<std::sync::Arc<crate::byond_resources::Resources>>,
    /// /generator datums.
    pub generators: HashMap<ObjId, crate::generator::Gen>,
    /// walk*() in progress, in the order they started (they step in that order).
    pub walks: Vec<Walk>,
    /// Extra overlapped turfs (`!= loc`) currently holding a movable in their `contents` due to `bound_*`/`step_*`.
    pub bound_locs: HashMap<ObjId, Vec<ObjId>>,
    /// Per-world config entries backing `world.GetConfig`/`SetConfig` (`"env"`, `"ban"`, `"admin"`, ...).
    pub world_configs: HashMap<String, HashMap<String, Option<String>>>,
    pub(super) world_bans: super::world_bans::WorldBans,
    pub regexes: HashMap<ObjId, RegexState>,
    // Compilation flags select a bucket. Match state and the global cursor belong to the datum.
    pub(crate) regex_programs: [HashMap<String, std::rc::Rc<super::regex::CompiledRegex>>; 8],
    pub ac: HashMap<String, (aho_corasick::AhoCorasick, Vec<String>)>,
    pub timers: HashMap<String, Instant>,
    /// Resource aliases for each active browser session.
    pub rsc_cache: crate::net::RscCache,
    pub(super) resource_pool: std::cell::RefCell<crate::net::ResourcePool>,
    /// Per-VM cache mapping sound paths to their last-seen file stamp and
    /// optional content-addressed snapshot under `data/dmrun-rsc/`.
    pub(crate) browser_sound_cache: BrowserSoundCache,
    /// rust_g iconforge's GAGS configs.
    pub gags: crate::gags::Gags,
    /// rust_g jobs: results are removed after they are collected.
    pub jobs: HashMap<String, RustgJob>,
    pub(super) astar: super::rust_g::AstarGraph,
    pub(super) redis_rq: super::rust_g::RedisQueue,
    /// Pixel data of /icon objects.
    pub(crate) cached_icon_files: std::cell::RefCell<HashMap<String, crate::icons::LoadedFile>>,
    pub icons: HashMap<ObjId, crate::icons::IconObj>,
    /// Lazy icon objects indexed by their backing file, for preserving snapshots on writes.
    pub icon_file_refs: HashMap<String, crate::fast::HashSet<ObjId>>,
    /// /savefile handles and their files.
    pub sf: crate::savefile::Savefiles,
    pub sql: crate::rustg_sql::Pools,
    /// animate() timelines by object, for the client to play.
    pub animations: HashMap<ObjId, Timeline<AnimTrack>>,
    /// Native clients play an atom's animations and those of its filters as one list.
    /// Kept only for atoms whose filters were animated.
    pub chains: HashMap<ObjId, Timeline<AnimChain>>,
    pub last_chain: u16,
    /// Visual events are delivered after the next view, so newly visible
    /// objects can be animated as well as objects in the previous view.
    pub flicks: Vec<(ObjId, Flick)>,
    /// /database connections and /database/query state.
    pub db: crate::database::Databases,
    /// Skin control types parsed from `.dmf`, indexed by lowercased control name.
    pub skin_controls: HashMap<String, String>,
    /// Optional parsed `.dmf` template skin tree (overrides cached lookup when set).
    pub skin_tree: Option<crate::skin::SkinTree>,
    /// Per-client dynamic/cloned control types (`client -> lowercased name -> TYPE`).
    pub client_controls: HashMap<ObjId, HashMap<String, String>>,
    /// Per-client live `.dmf` skin control tree backing `winclone`/`winset`/`winshow`/`winget`.
    pub client_skins: HashMap<ObjId, crate::skin::SkinTree>,
    /// Per-client exported file storage (`hub:ckey -> (filename, bytes)`) backing `client.Export`/`client.Import`.
    pub client_exports: HashMap<String, (String, Vec<u8>)>,
    /// Turf-direct movable atoms whose `transform`, `bound_width`/`bound_height`, or
    /// multi-tile icon (`w > 32 || h >= 64`) can reach beyond a single 32×32 tile.
    pub oversized_entries: HashMap<ObjId, OversizedEntry>,
    /// Per-Z set of indexed oversized atoms for O(|z|) 1-arg `dmrun_native_oversized_atoms(z)`.
    pub oversized_by_z: HashMap<i32, HashSet<ObjId>>,
    /// Per-Z 16×16-tile spatial chunk index (`cx = x >> 4`, `cy = y >> 4`) for 5-arg AABB queries.
    pub oversized_chunks: HashMap<i32, HashMap<(i32, i32), Vec<ObjId>>>,
    /// Epoch of `crate::icons` invalidations for `icon_size_cache`.
    pub(crate) icon_size_cache_epoch: std::cell::Cell<u64>,
    /// Fast per-resource `(width, height)` header cache for oversized icon detection.
    pub(crate) icon_size_cache: std::cell::RefCell<HashMap<crate::value::ResourceFile, Option<(u32, u32)>>>,
}

pub enum Flick {
    State { state: String, icon: Option<String> },
    Icon(String),
}

/// One animate() sequence: steps run one after another from `start`
/// (world.time), `loops` times (-1: forever). Parallel animations are tracks
/// of their own.
#[derive(Clone, Debug)]
pub struct AnimTrack {
    pub parallel: bool,
    pub start: f32,
    pub loops: i32,
    pub steps: Vec<AnimStep>,
}

#[derive(Clone, Debug)]
pub struct AnimStep {
    /// Duration in deciseconds.
    pub time: f32,
    pub easing: i32,
    /// Appearance keys (as the client names them) -> (from, to).
    pub vars: Vec<(&'static str, serde_json::Value, serde_json::Value)>,
}

/// One entry of an atom's list, which outlives the filter objects it names.
#[derive(Clone, Debug)]
pub struct AnimChain {
    pub id: u16,
    pub filter: Option<FilterKey>,
    pub tag: Option<String>,
    /// A later animation took over. A loop ends with the next animate() after that.
    pub superseded: bool,
    pub track: AnimTrack,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterKey {
    pub kind: &'static str,
    pub name: String,
    pub number: u8,
}

impl FilterKey {
    pub fn matches(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.name == other.name
            && (!self.name.is_empty() || self.number == other.number)
    }
}

/// The animations of one atom. Any write drops the fingerprint made from them.
#[derive(Clone, Debug)]
pub struct Timeline<T> {
    list: Vec<T>,
    fingerprint: std::cell::Cell<Option<u64>>,
}

impl<T> Timeline<T> {
    pub(crate) fn fingerprint(&self, make: impl FnOnce(&[T]) -> u64) -> u64 {
        self.fingerprint.get().unwrap_or_else(|| {
            let made = make(&self.list);
            self.fingerprint.set(Some(made));
            made
        })
    }
}

impl<T> Default for Timeline<T> {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl<T> From<Vec<T>> for Timeline<T> {
    fn from(list: Vec<T>) -> Self {
        Self { list, fingerprint: std::cell::Cell::new(None) }
    }
}

impl<'a, T> IntoIterator for &'a Timeline<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.iter()
    }
}

impl<T> std::ops::Deref for Timeline<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Vec<T> {
        &self.list
    }
}

impl<T> std::ops::DerefMut for Timeline<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        self.fingerprint.set(None);
        &mut self.list
    }
}

impl AnimTrack {
    pub fn running(&self, now: f32) -> bool {
        self.loops <= 0 || self.start + self.duration() * self.loops as f32 > now
    }

    pub fn duration(&self) -> f32 {
        self.steps.iter().map(|s| s.time).sum()
    }
}

/// The client's appearance key of an animatable var.
pub fn anim_key(var: &str) -> Option<&'static str> {
    Some(match var {
        "alpha" => "a",
        "pixel_x" => "x",
        "pixel_y" => "y",
        "pixel_w" => "w",
        "pixel_z" => "z",
        "color" => "c",
        "transform" => "tr",
        "maptext_x" => "mx",
        "maptext_y" => "my",
        _ => return None,
    })
}

/// The client's animation key for an animatable `/dm_filter` field.
pub fn filter_anim_key(var: &str) -> Option<&'static str> {
    Some(match var {
        "alpha" => "a",
        "color" => "c",
        "transform" => "tr",
        "x" => "x",
        "y" => "y",
        "size" => "size",
        "offset" => "offset",
        "radius" => "radius",
        "falloff" => "falloff",
        "factor" => "factor",
        "density" => "density",
        "threshold" => "threshold",
        "repeat" => "repeat",
        _ => return None,
    })
}
