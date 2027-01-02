//! DMRun <-> SS14 / OpenDreamClient runtime integration.
//!
//! Bridges [`dmrun_ss14::server::Ss14Server`] onto DMRun's standard [`NetEvent`]
//! / [`WsOut`] pipeline without touching any gameplay simulation code:
//! - Persistent `SS14 UUID -> (ckey, key, 10-digit computer_id)` store
//!   (`<ss14_data>/ss14_accounts.json`, atomic temp+rename writes).
//! - Static `Rsc/<id>` HTTP Zstd preload scanner + on-demand dynamic resource
//!   loading (including cached `.mp3` -> 16-bit PCM `.wav` transcoding via
//!   [`crate::rustg_sound::decode_to_pcm_wav`]).
//! - Per-client `view` / `view_delta` reconstruction with TianGuan13 smooth
//!   sub-tile pixel movement (`LocalPosition = (x + step_x/icon_w, y + step_y/icon_h)`,
//!   `PixelOffset = (pixel_x + pixel_w, pixel_y + pixel_z)` without double-counting
//!   `step_x`/`step_y`).
//! - Full outbound UI translation (`msg`, `output`, `browse`, `browse_rsc`,
//!   `sound`, `winset`, `winget`, `winclone`, `winexists`, `prompt`/`alert`,
//!   `statpanels`, `verbs`, `flick`, `link`, `ftp`, `popup_mode`, `close`)
//!   and full inbound event translation (clicks, drags, hovers, verbs,
//!   `.north`..`.center`, `KeyDown`/`KeyUp`, `Topic`, prompts, stat panels).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use dmrun_ss14::http::{AuthMode, Ss14StatusSnapshot};
use dmrun_ss14::hub::DEFAULT_AUTH_URL;
use dmrun_ss14::lidgren::PeerId;
use dmrun_ss14::netser::NetSerWriter;
use dmrun_ss14::opendream::{
    dream_value_type, sight_flags, AnimationEvent, ClickParams, ClientImageTarget,
    ClientObjectRefType, ClientObjectReference, DreamAppearance, DreamMobSightComponentState,
    FlickEvent, GeneratorDistribution, GeneratorNum, HorizontalAnchor, MsgAlert, MsgBrowse,
    MsgOutput, MsgPrompt, MsgPromptList, MsgSound, MsgUpdateClientInfo, MsgUpdateStatPanels,
    ParticleData, ParticleVectorGenerator, PromptValue, SceneAtom, SceneClientImage,
    SceneScreenObject, ScreenLocation, SoundFormat, StatPanelLine, VerbAccessibility, VerbArg,
    VerbArgValue, VerbInfo, VerticalAnchor, FIRST_DYNAMIC_NET_ENTITY, IDENTITY_COLOR_MATRIX,
    IDENTITY_TRANSFORM, MAX_VIEW_DIMENSION,
};
use dmrun_ss14::robust::Tile;
use dmrun_ss14::server::{
    blake2b_256_bytes, normalize_resource_lookup_key, Ss14ClientEvent, Ss14Server,
    Ss14ServerConfig,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use uuid::Uuid;

use crate::interp::Vm;
use crate::net::{
    CachedFile, Login, NetEvent, Ss14AppData, Ss14ViewPacket, WsOut, WsPayload, CLOSE,
};

/// Maximum single file size preloaded into the static HTTP ACZ manifest (16 MiB).
const MAX_STATIC_RSC_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum aggregate byte budget for static HTTP ACZ preloading (512 MiB).
const MAX_STATIC_RSC_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum on-demand dynamic resource size served over `MsgResource` (16 MiB).
const MAX_DYNAMIC_RSC_BYTES: u64 = 16 * 1024 * 1024;
/// Interval between background appearance refcount GC sweeps.
const APPEARANCE_GC_INTERVAL: Duration = Duration::from_secs(5);
/// Maximum idle sleep cap inside the SS14 bridge loop (bounded by next tick deadline).
const LOOP_IDLE_SLEEP: Duration = Duration::from_millis(1);
/// Revalidation TTL for bridge-local dynamic icon cache entries (eliminates per-tick I/O & lock contention).
const DYNAMIC_ICON_CACHE_TTL: Duration = Duration::from_millis(250);
/// Maximum entries kept in the bridge-local dynamic icon cache.
const MAX_DYNAMIC_ICON_CACHE_ENTRIES: usize = 8192;
/// Maximum entries kept in the cross-peer static appearance conversion cache.
const MAX_SHARED_APPEARANCE_CACHE_ENTRIES: usize = 4096;
/// Debounce window for background atomic persistence of `ss14_accounts.json`.
const ACCOUNT_PERSIST_DEBOUNCE: Duration = Duration::from_secs(1);
/// Maximum inter-click interval for synthesizing BYOND `DblClick`.
const DBLCLICK_WINDOW: Duration = Duration::from_millis(250);
/// Bounded queue depth for background MP3/FLAC -> PCM WAV transcoding.
const MAX_AUDIO_TRANSCODE_QUEUE: usize = 32;
/// Maximum distinct in-flight audio paths coalesced concurrently.
const MAX_AUDIO_TRANSCODE_INFLIGHT_KEYS: usize = 64;
/// Maximum queued peer deliveries waiting on a single in-flight audio transcode.
const MAX_AUDIO_TRANSCODE_WAITERS_PER_KEY: usize = 256;
/// Sentinel unrenderable turf coordinate used to house nullspace `vis_contents` child entities.
const VIS_CONTENT_NULLSPACE_TARGET: ClientImageTarget = ClientImageTarget::Turf {
    x: -1_000_000,
    y: -1_000_000,
    z: -1,
};
/// Default open-browser window dimensions when `browse()` omits `size=WxH`.
const DEFAULT_BROWSE_SIZE: (u16, u16) = (640, 480);
/// Maximum sound channel supported by stock `OpenDreamClient` (`_channels[channel - 1]`).
const MAX_OPENDREAM_SOUND_CHANNEL: u16 = 1024;
/// Maximum entries kept in the shared `browse_rsc` BLAKE2b-256 hash dedup cache.
const MAX_BROWSE_RSC_CACHE_ENTRIES: usize = 2048;
/// Raw byte threshold above which oversized PNG `browse_rsc` assets (such as 10,000x5,588 lobby
/// banners) are automatically downscaled to fit cleanly within RobustToolbox's 16 MiB Lidgren
/// fragmented-message limit.
const OVERSIZED_BROWSE_PNG_THRESHOLD_BYTES: usize = 8 * 1024 * 1024;
/// Maximum width/height when downscaling oversized `browse_rsc` PNG assets.
const OVERSIZED_BROWSE_PNG_MAX_WIDTH: usize = 1920;
const OVERSIZED_BROWSE_PNG_MAX_HEIGHT: usize = 1080;

// ============================================================================
// Configuration & CLI Helpers
// ============================================================================

/// Policy controlling how authenticated SS14 usernames map onto DMRun/BYOND ckeys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Ss14CkeyPolicy {
    /// Default (`namespace`): suffix unlinked SS14 accounts with `@ss14` (e.g. `alice@ss14`),
    /// matching DMRun Passport's `@dmrun` namespace so SS14 accounts can never collide with
    /// or hijack existing BYOND/DMRun ckeys or `config/admins.txt` entries.
    #[default]
    Namespace,
    /// Legacy (`raw`): keep plain `<ckey>` when unclaimed, but still protect any ckey
    /// already present in `data/dmrun-accounts.json`, `data/accounts.json`, or
    /// `config/admins.txt` by falling back to `<ckey>@ss14` on collision.
    Raw,
}

/// Parsed CLI/env configuration for the opt-in `--ss14` listener.
#[derive(Clone, Debug)]
pub(crate) struct Ss14CliConfig {
    pub port: u16,
    pub client_pack: PathBuf,
    pub auth_mode: AuthMode,
    pub ckey_policy: Ss14CkeyPolicy,
    pub auth_server_url: String,
    pub hub_urls: Vec<String>,
    pub public_address: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub preload_rsc: bool,
    pub tags: Vec<String>,
    pub desc: String,
}

type RscCache =
    Arc<Mutex<crate::fast::HashMap<String, crate::fast::HashMap<String, CachedFile>>>>;
type WebIcons = Arc<crate::fast::HashMap<String, String>>;
struct BrowseRscCacheEntry {
    wire_data: Arc<[u8]>,
    wire_hash: [u8; 32],
    /// When `wire_data` was produced by downscaling an oversized raw payload, stores
    /// `(raw_len, raw_blake2b)` so subsequent peers reuse `wire_data` without re-decoding
    /// or retaining the raw multi-megabyte buffer in memory.
    raw_source: Option<(usize, [u8; 32])>,
}

type BrowseRscCache = HashMap<String, BrowseRscCacheEntry>;

/// Shared read-only resource lookup sources for icons, sounds, and dynamic cache entries.
struct ResourceLookupCtx<'a> {
    rsc_root: &'a Path,
    dme_dir: &'a Path,
    rsc_cache: &'a RscCache,
    web_icons: &'a WebIcons,
}

/// Extracted verb metadata catalog for a DM world so dynamic `"verbs"` updates
/// preserve full typed parameter signatures (e.g. TianGuan13's 5-arg `keyDown` /
/// `keyUp`), categories, visibility flags, and permanently retained hidden
/// `/client` verbs.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorldVerbCatalog {
    /// Verbs pre-registered in `Ss14ServerConfig::initial_verbs` (`/client` and
    /// base `/mob` verbs, including hidden macro targets).
    pub initial_verbs: Vec<VerbInfo>,
    /// Hidden `/client` verbs permanently retained in every peer's active verb
    /// set across dynamic `"verbs"` refreshes.
    pub hidden_client_verbs: Vec<VerbInfo>,
    /// Full catalog across `/client`, `/mob`, all subtypes, and other verb-declaring
    /// types, keyed by normalized command name (`spaces`/`_` -> `-`, lowercase).
    pub by_key: HashMap<String, VerbInfo>,
    /// Normalized verb command/display key -> exact DM proc identifier (used for
    /// right-click `invoke_obj_verb` dispatch on atoms and turfs).
    pub proc_by_key: HashMap<String, String>,
}

impl WorldVerbCatalog {
    fn proc_name_for(&self, name: &str) -> String {
        let key = normalize_dm_verb_key(name);
        if let Some(proc_name) = self.proc_by_key.get(&key) {
            return proc_name.clone();
        }
        name.trim().replace([' ', '-'], "_")
    }
}

/// Full runtime bootstrap parameters passed to [`spawn`].
pub(crate) struct Ss14RuntimeConfig {
    pub bind_ip: IpAddr,
    pub cli: Ss14CliConfig,
    pub dme_dir: PathBuf,
    pub rsc_root: PathBuf,
    pub server_name: String,
    pub explicit_server_name: Option<String>,
    pub initial_map: Option<String>,
    pub initial_round_id: Option<u32>,
    pub initial_run_level: u8,
    pub max_players: usize,
    pub tick_rate: u16,
    pub icon_size: (i32, i32),
    pub default_view: (i32, i32),
    pub dmf_source: Option<String>,
    pub verb_catalog: WorldVerbCatalog,
    pub declared_resources: Vec<String>,
    pub rsc_cache: RscCache,
    pub web_icons: WebIcons,
}

/// Parse `--ss14-auth` / `DMRUN_SS14_AUTH` (`optional` | `required` | `disabled`).
pub(crate) fn parse_auth_mode(raw: &str) -> Result<AuthMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "optional" | "opt" => Ok(AuthMode::Optional),
        "required" | "req" => Ok(AuthMode::Required),
        "disabled" | "off" | "none" => Ok(AuthMode::Disabled),
        other => bail!(
            "invalid --ss14-auth value '{other}' (expected optional, required, or disabled)"
        ),
    }
}

/// Parse `--ss14-ckey-policy` / `DMRUN_SS14_CKEY_POLICY` (`namespace` | `raw`).
pub(crate) fn parse_ckey_policy(raw: &str) -> Result<Ss14CkeyPolicy> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "namespace" | "ns" | "ss14" => Ok(Ss14CkeyPolicy::Namespace),
        "raw" | "plain" | "legacy" => Ok(Ss14CkeyPolicy::Raw),
        other => bail!(
            "invalid --ss14-ckey-policy value '{other}' (expected namespace or raw)"
        ),
    }
}

/// Default path for the static MIT `OpenDreamClient` pack when `--ss14-client-pack` is omitted.
pub(crate) fn default_client_pack_path(dme_dir: &Path) -> PathBuf {
    let candidates = [
        dme_dir.join("data/ss14/Content.Client.zip"),
        dme_dir.join("ss14-client-pack/Content.Client.zip"),
        PathBuf::from("tools/ss14-client-pack/dist/Content.Client.zip"),
    ];
    for c in &candidates {
        if c.exists() {
            return c.clone();
        }
    }
    candidates[0].clone()
}

/// Default auth URL re-exported for `server/src/lib.rs`.
pub(crate) fn default_auth_url() -> &'static str {
    DEFAULT_AUTH_URL
}

/// Normalize a DM verb command/proc name matching BYOND & `world::verbs::norm_verb_name`
/// (lowercase, spaces and underscores normalized to hyphens).
fn normalize_dm_verb_key(name: &str) -> String {
    crate::world::verbs::norm_verb_name(name.trim())
}

fn scope_to_accessibility(
    scope: Option<crate::world::context_menu::Scope>,
) -> (VerbAccessibility, i32) {
    use crate::world::context_menu::Scope;
    match scope {
        None | Some(Scope::Client | Scope::User | Scope::Unsupported) => {
            (VerbAccessibility::Usr, 0)
        }
        Some(Scope::Inventory) => (VerbAccessibility::InUsr, 0),
        Some(Scope::Location | Scope::LocationContents) => (VerbAccessibility::UsrLoc, 0),
        Some(Scope::Group) => (VerbAccessibility::UsrGroup, 0),
        Some(Scope::World) => (VerbAccessibility::InWorld, 0),
        Some(Scope::Nearby {
            distance,
            others,
            sight,
        }) => {
            let acc = match (sight, others) {
                (true, false) => VerbAccessibility::View,
                (true, true) => VerbAccessibility::OView,
                (false, false) => VerbAccessibility::Range,
                (false, true) => VerbAccessibility::ORange,
            };
            (acc, distance.unwrap_or(0))
        }
    }
}

fn build_verb_info(
    vm: &Vm,
    owner: dm::objtree::NodeIndex,
    proc_name: &str,
    settings: &crate::world::verbs::VerbSettings,
) -> (String, VerbInfo) {
    let display = settings
        .display
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| proc_name.replace('_', " "));
    let args = vm
        .verb_parameters(owner, proc_name)
        .unwrap_or(&[])
        .iter()
        .map(|p| VerbArg {
            name: Some(p.name.to_string()),
            types: input_type_to_dream_flags(p.input_type),
        })
        .collect();
    let (accessibility, range) = scope_to_accessibility(settings.source);
    let info = VerbInfo {
        accessibility,
        arguments: args,
        category: Some(settings.category.clone().unwrap_or_default()),
        hidden_attribute: settings.hidden,
        invisibility: settings.invisibility.clamp(0, i16::from(i8::MAX)) as i8,
        name: Some(display.clone()),
        range,
        show_in_popup_attribute: settings.popup_menu,
    };
    (display, info)
}

/// Extract declared verbs across `/client`, `/mob`, all of their subtypes, and
/// any other verb-declaring types in the DM object tree, preserving exact
/// parameter types (such as TianGuan13's 5-arg `keyDown` / `keyUp`), categories,
/// hidden flags, accessibility, and popup attributes.
pub(crate) fn extract_world_verbs(vm: &Vm) -> WorldVerbCatalog {
    let mut catalog = WorldVerbCatalog::default();
    let mut seen_initial: HashSet<String> = HashSet::new();
    let mut seen_hidden: HashSet<String> = HashSet::new();
    let mut visited_types: HashSet<dm::objtree::NodeIndex> = HashSet::new();

    let mut insert_catalog = |proc_name: &str, display: &str, info: &VerbInfo| {
        let display_key = normalize_dm_verb_key(display);
        let proc_key = normalize_dm_verb_key(proc_name);
        if !display_key.is_empty() {
            catalog
                .by_key
                .entry(display_key.clone())
                .and_modify(|existing| {
                    if existing.arguments.is_empty() && !info.arguments.is_empty() {
                        *existing = info.clone();
                    }
                })
                .or_insert_with(|| info.clone());
            catalog
                .proc_by_key
                .entry(display_key)
                .or_insert_with(|| proc_name.to_string());
        }
        if !proc_key.is_empty() {
            catalog
                .by_key
                .entry(proc_key.clone())
                .and_modify(|existing| {
                    if existing.arguments.is_empty() && !info.arguments.is_empty() {
                        *existing = info.clone();
                    }
                })
                .or_insert_with(|| info.clone());
            catalog
                .proc_by_key
                .entry(proc_key)
                .or_insert_with(|| proc_name.to_string());
        }
    };

    // 1. `/client` and all `/client` subtypes (authoritative priority for macros & hidden verbs).
    if let Some(client_ty) = vm.find_type("/client") {
        let subtypes = vm.subtypes_of(client_ty);
        for &ty in subtypes.iter() {
            if !visited_types.insert(ty) {
                continue;
            }
            let verbs = vm.type_verbs(ty);
            for verb in verbs.iter() {
                let (display, info) = build_verb_info(vm, verb.owner, verb.name, &verb.settings);
                let key = normalize_dm_verb_key(&display);
                if key.is_empty() {
                    continue;
                }
                insert_catalog(verb.name, &display, &info);
                if seen_initial.insert(key.clone()) {
                    catalog.initial_verbs.push(info.clone());
                }
                if info.hidden_attribute && seen_hidden.insert(key) {
                    catalog.hidden_client_verbs.push(info);
                }
            }
        }
    }

    // 2. `/mob` and all `/mob` subtypes (base `/mob` pre-registered; all subtypes cataloged).
    if let Some(mob_ty) = vm.find_type("/mob") {
        let subtypes = vm.subtypes_of(mob_ty);
        for &ty in subtypes.iter() {
            if !visited_types.insert(ty) {
                continue;
            }
            let is_base_mob = ty == mob_ty;
            let verbs = vm.type_verbs(ty);
            for verb in verbs.iter() {
                let (display, info) = build_verb_info(vm, verb.owner, verb.name, &verb.settings);
                let key = normalize_dm_verb_key(&display);
                if key.is_empty() {
                    continue;
                }
                insert_catalog(verb.name, &display, &info);
                if is_base_mob && seen_initial.insert(key) {
                    catalog.initial_verbs.push(info);
                }
            }
        }
    }

    // 3. Remaining types declaring verbs (e.g. `/datum/admins`, `/obj/...`) so dynamically
    //    granted `client.verbs += ...` retain full typed metadata without walking ancestors.
    let root_ty = vm.find_type("/");
    for ty in vm.all_type_indices() {
        if vm.is_type_removed(ty) || Some(ty) == root_ty || !visited_types.insert(ty) {
            continue;
        }
        for name in vm.ty(ty).procs.keys() {
            let name = name.as_str();
            if vm
                .proc_decl(ty, name)
                .is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb)
            {
                let settings = vm.verb_settings(ty, name);
                let (display, info) = build_verb_info(vm, ty, name, &settings);
                if !display.is_empty() {
                    insert_catalog(name, &display, &info);
                }
            }
        }
    }

    catalog
}

/// Read live SS13/TG13/TianGuan13 round metadata (`round_id`, `run_level`) from `Vm`
/// without mutating world state. Defaults `run_level` to `1` (`InRound`) for worlds
/// without an `SSticker` subsystem.
pub(crate) fn read_live_ss14_meta(vm: &Vm) -> (Option<u32>, u8) {
    use crate::value::Value;
    use crate::world::mapping_mode::read_obj_var_readonly;

    let round_id = vm
        .sym_opt("GLOB")
        .and_then(|s| vm.globals.get(&s).and_then(Value::as_ref))
        .and_then(|gid| read_obj_var_readonly(vm, gid, "round_id"))
        .and_then(|val| match val {
            Value::Num(n) if n.is_finite() && *n > 0.0 && *n <= u32::MAX as f32 => {
                Some(*n as u32)
            }
            Value::Text(t) => t.flat().trim().parse::<u32>().ok().filter(|&n| n > 0),
            _ => None,
        });

    let run_level = vm
        .sym_opt("SSticker")
        .and_then(|s| vm.globals.get(&s).and_then(Value::as_ref))
        .and_then(|tid| read_obj_var_readonly(vm, tid, "current_state"))
        .and_then(Value::as_num)
        .filter(|n| n.is_finite())
        .map(|n| match n.round() as i32 {
            0..=2 => 0u8, // GAME_STATE_STARTUP / PREGAME / SETTING_UP -> PreRoundLobby
            3 => 1u8,     // GAME_STATE_PLAYING -> InRound
            4.. => 2u8,   // GAME_STATE_FINISHED -> PostRound
            _ => 1u8,
        })
        .unwrap_or(1);

    (round_id, run_level)
}

fn now_utc_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format_unix_secs_iso8601(secs)
}

fn format_unix_secs_iso8601(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    // Howard Hinnant's civil-from-days algorithm (UTC, proleptic Gregorian).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

fn input_type_to_dream_flags(input: Option<dm::ast::InputType>) -> i32 {
    use dm::ast::InputType;
    let Some(t) = input else {
        return dream_value_type::ANYTHING;
    };
    let mut flags = 0i32;
    if t.contains(InputType::NULL) {
        flags |= dream_value_type::NULL;
    }
    if t.contains(InputType::TEXT) {
        flags |= dream_value_type::TEXT;
    }
    if t.contains(InputType::OBJ) {
        flags |= dream_value_type::OBJ;
    }
    if t.contains(InputType::MOB) {
        flags |= dream_value_type::MOB;
    }
    if t.contains(InputType::TURF) {
        flags |= dream_value_type::TURF;
    }
    if t.contains(InputType::NUM) {
        flags |= dream_value_type::NUM;
    }
    if t.contains(InputType::MESSAGE) {
        flags |= dream_value_type::MESSAGE;
    }
    if t.contains(InputType::AREA) {
        flags |= dream_value_type::AREA;
    }
    if t.contains(InputType::COLOR) {
        flags |= dream_value_type::COLOR;
    }
    if t.contains(InputType::FILE) {
        flags |= dream_value_type::FILE;
    }
    if t.contains(InputType::COMMAND_TEXT) {
        flags |= dream_value_type::COMMAND_TEXT;
    }
    if t.contains(InputType::SOUND) {
        flags |= dream_value_type::SOUND;
    }
    if t.contains(InputType::ICON) {
        flags |= dream_value_type::ICON;
    }
    if flags == 0 {
        dream_value_type::ANYTHING
    } else {
        flags
    }
}

// ============================================================================
// Persistent SS14 UUID -> BYOND ckey / computer_id Identity Store
// ============================================================================

const SS14_CKEY_SUFFIX: &str = "@ss14";
const MAX_SS14_CKEY_LEN: usize = 32;
const MAX_SS14_NS_BASE_LEN: usize = MAX_SS14_CKEY_LEN - SS14_CKEY_SUFFIX.len();

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PersistedAccountEntry {
    ckey: String,
    key: String,
    computer_id: String,
    last_username: String,
    /// Optional admin-configured explicit link to an existing BYOND/DMRun ckey
    /// (e.g. `"linked_ckey": "confront"`), bypassing `@ss14` namespacing for this UUID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    linked_ckey: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedAccountFile {
    version: u32,
    accounts: BTreeMap<String, PersistedAccountEntry>,
}

#[derive(Default)]
struct AccountWriterState {
    pending: Option<PersistedAccountFile>,
    dirty_since: Option<Instant>,
    flush_now: bool,
    shutdown: bool,
}

fn write_account_file_atomic(path: &Path, doc: &PersistedAccountFile, save_seq: u64) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create SS14 data dir {}", parent.display()))?;
    }
    let tmp_name = format!(".ss14_accounts.json.tmp.{}.{save_seq}", std::process::id());
    let tmp_path = path.parent().unwrap_or_else(|| Path::new(".")).join(tmp_name);
    let payload = serde_json::to_vec_pretty(doc)?;
    std::fs::write(&tmp_path, payload)
        .with_context(|| format!("write temporary account store {}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, path).with_context(|| {
        format!(
            "atomically rename {} -> {}",
            tmp_path.display(),
            path.display()
        )
    })?;
    Ok(())
}

/// Load existing DMRun/BYOND ckeys from `<dme_dir>/data/dmrun-accounts.json`,
/// `<dme_dir>/data/accounts.json`, and `<dme_dir>/config/admins.txt` so SS14
/// accounts can never collide with or hijack established player/admin ckeys.
fn load_reserved_ckeys(dme_dir: &Path) -> HashSet<String> {
    let mut reserved = HashSet::new();

    for rel in ["data/dmrun-accounts.json", "data/accounts.json"] {
        let path = dme_dir.join(rel);
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(Json::Object(map)) = serde_json::from_str::<Json>(&raw) {
                for key in map.keys() {
                    let ck = crate::world::ckey(key);
                    if !ck.is_empty() {
                        reserved.insert(ck);
                    }
                }
            }
        }
    }

    let admins_path = dme_dir.join("config/admins.txt");
    if let Ok(raw) = std::fs::read_to_string(&admins_path) {
        for line in raw.lines() {
            let trimmed = line.split('#').next().unwrap_or("").trim();
            if trimmed.is_empty() {
                continue;
            }
            let lhs = trimmed
                .split_once('=')
                .or_else(|| trimmed.split_once('-'))
                .map(|(left, _)| left)
                .unwrap_or(trimmed);
            let ck = crate::world::ckey(lhs);
            if !ck.is_empty() {
                reserved.insert(ck);
            }
        }
    }

    reserved
}

/// Persistent mapping from SS14 account UUIDs to stable BYOND `ckey`s and
/// 10-digit `computer_id`s, written atomically via a debounced background
/// temp-file + rename writer thread (and flushed synchronously on drop).
struct Ss14AccountStore {
    path: PathBuf,
    auth_mode: AuthMode,
    ckey_policy: Ss14CkeyPolicy,
    reserved_ckeys: HashSet<String>,
    entries: BTreeMap<String, PersistedAccountEntry>,
    ckey_owners: HashMap<String, String>,
    writer_state: Arc<(Mutex<AccountWriterState>, Condvar)>,
    writer_join: Option<JoinHandle<()>>,
}

impl Ss14AccountStore {
    #[cfg(test)]
    fn open(data_dir: &Path) -> Result<Self> {
        Self::open_with_options(
            data_dir,
            AuthMode::Optional,
            Ss14CkeyPolicy::Namespace,
            HashSet::new(),
        )
    }

    fn open_with_options(
        data_dir: &Path,
        auth_mode: AuthMode,
        ckey_policy: Ss14CkeyPolicy,
        reserved_ckeys: HashSet<String>,
    ) -> Result<Self> {
        let path = data_dir.join("ss14_accounts.json");
        let mut entries = BTreeMap::new();
        let mut ckey_owners = HashMap::new();
        if path.is_file() {
            let raw = std::fs::read_to_string(&path)
                .with_context(|| format!("read SS14 account store {}", path.display()))?;
            if !raw.trim().is_empty() {
                let parsed: PersistedAccountFile = serde_json::from_str(&raw)
                    .with_context(|| format!("parse SS14 account store {}", path.display()))?;
                for (uid, entry) in parsed.accounts {
                    let effective_ckey = entry
                        .linked_ckey
                        .as_deref()
                        .map(crate::world::ckey)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| entry.ckey.clone());
                    ckey_owners.insert(effective_ckey, uid.clone());
                    entries.insert(uid, entry);
                }
            }
        }
        let writer_state = Arc::new((Mutex::new(AccountWriterState::default()), Condvar::new()));
        let bg_state = Arc::clone(&writer_state);
        let bg_path = path.clone();
        let writer_join = thread::Builder::new()
            .name("dmrun-ss14-accounts".into())
            .spawn(move || {
                let (lock, cv) = &*bg_state;
                let mut save_seq = 0u64;
                loop {
                    let doc_to_write = {
                        let mut st = match lock.lock() {
                            Ok(g) => g,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        loop {
                            if let Some(since) = st.dirty_since {
                                let elapsed = since.elapsed();
                                if st.shutdown || st.flush_now || elapsed >= ACCOUNT_PERSIST_DEBOUNCE
                                {
                                    st.dirty_since = None;
                                    st.flush_now = false;
                                    break st.pending.take();
                                }
                                let wait = ACCOUNT_PERSIST_DEBOUNCE.saturating_sub(elapsed);
                                let (g, _) = match cv.wait_timeout(st, wait) {
                                    Ok(r) => r,
                                    Err(poisoned) => poisoned.into_inner(),
                                };
                                st = g;
                            } else if st.shutdown {
                                break st.pending.take();
                            } else {
                                st = match cv.wait(st) {
                                    Ok(g) => g,
                                    Err(poisoned) => poisoned.into_inner(),
                                };
                            }
                        }
                    };
                    if let Some(doc) = doc_to_write {
                        save_seq = save_seq.wrapping_add(1);
                        if let Err(e) = write_account_file_atomic(&bg_path, &doc, save_seq) {
                            eprintln!(
                                "[ss14] warning: failed to save account store {}: {e:#}",
                                bg_path.display()
                            );
                        }
                    }
                    let should_exit = {
                        let st = match lock.lock() {
                            Ok(g) => g,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        st.shutdown && st.pending.is_none()
                    };
                    if should_exit {
                        break;
                    }
                }
            })
            .ok();
        Ok(Self {
            path,
            auth_mode,
            ckey_policy,
            reserved_ckeys,
            entries,
            ckey_owners,
            writer_state,
            writer_join,
        })
    }

    fn is_ckey_taken(&self, ckey: &str, ignore_uid: Option<&str>) -> bool {
        if self.reserved_ckeys.contains(ckey) {
            return true;
        }
        match self.ckey_owners.get(ckey) {
            Some(owner) => ignore_uid.is_none_or(|uid| owner != uid),
            None => false,
        }
    }

    fn allocate_namespaced_identity(
        &self,
        user_id: Uuid,
        username: &str,
        base_root: &str,
        ignore_uid: Option<&str>,
    ) -> (String, String) {
        let make = |suffix: Option<u32>| -> (String, String) {
            let suffix_str = suffix.map(|n| n.to_string()).unwrap_or_default();
            let base_limit = MAX_SS14_NS_BASE_LEN.saturating_sub(suffix_str.len());
            let truncated: String = base_root.chars().take(base_limit).collect();
            let ckey = format!("{truncated}{suffix_str}{SS14_CKEY_SUFFIX}");
            let display_key = if suffix.is_none() {
                let candidate = sanitize_namespaced_display_key(username, &ckey);
                if crate::world::ckey(&candidate) == ckey {
                    candidate
                } else {
                    ckey.clone()
                }
            } else {
                ckey.clone()
            };
            (display_key, ckey)
        };

        let (mut display_key, mut ckey) = make(None);
        let mut suffix = 2u32;
        while self.is_ckey_taken(&ckey, ignore_uid) {
            let (d, c) = make(Some(suffix));
            display_key = d;
            ckey = c;
            suffix = suffix.saturating_add(1);
            if suffix > 9999 {
                let uid4 = &user_id.simple().to_string()[..4];
                let truncated: String = base_root
                    .chars()
                    .take(MAX_SS14_NS_BASE_LEN.saturating_sub(4))
                    .collect();
                ckey = format!("{truncated}{uid4}{SS14_CKEY_SUFFIX}");
                display_key = ckey.clone();
                break;
            }
        }
        (display_key, ckey)
    }

    /// Resolve `(display_key, ckey, computer_id)` for a joining SS14 session.
    /// Authenticated accounts are persisted atomically; guest sessions receive
    /// deterministic ephemeral identities quarantined from registered/admin ckeys.
    fn resolve_identity(
        &mut self,
        user_id: Uuid,
        username: &str,
        auth_verified: bool,
    ) -> (String, String, String) {
        let cid = deterministic_computer_id(user_id);
        let uid_str = user_id.to_string();

        if !auth_verified {
            let raw_base = sanitize_ckey(username);
            // Under AuthMode::Disabled, allow clean raw usernames when no registered
            // account or DMRun/BYOND reserved ckey owns that name (preserves dev/test ergonomics).
            if self.auth_mode == AuthMode::Disabled
                && !raw_base.is_empty()
                && !self.is_ckey_taken(&raw_base, None)
            {
                let display_key = sanitize_display_key(username, &raw_base);
                return (display_key, raw_base, cid);
            }

            // Quarantine unauthenticated guests so they can NEVER impersonate or collide
            // with registered/admin ckeys in `ckey_owners`, `admins.txt`, or `dmrun-accounts.json`.
            // Keep display_key <= 24 chars with spaces (no underscores) so `world::clean_key`
            // preserves it verbatim and `world::ckey(&display_key) == ckey`.
            let uid_hex = user_id.simple().to_string();
            let uid4 = &uid_hex[..4];
            let uid8 = &uid_hex[..8];
            let stripped = raw_base.strip_prefix("guest").unwrap_or(&raw_base);
            let short_base: String = stripped.chars().take(12).collect();

            let make_guest = |suffix: Option<u32>| -> (String, String) {
                let display = match (short_base.is_empty(), suffix) {
                    (true, None) => format!("Guest {uid8}"),
                    (true, Some(n)) => format!("Guest {} {n}", &uid_hex[..6]),
                    (false, None) => format!("Guest {short_base} {uid4}"),
                    (false, Some(n)) => {
                        let trimmed: String = short_base.chars().take(9).collect();
                        format!("Guest {trimmed} {uid4}{n}")
                    }
                };
                let ckey = sanitize_ckey(&display);
                (display, ckey)
            };

            let (mut display_key, mut ckey) = make_guest(None);
            let mut suffix = 2u32;
            while self.is_ckey_taken(&ckey, None) {
                let (d, c) = make_guest(Some(suffix));
                display_key = d;
                ckey = c;
                suffix = suffix.saturating_add(1);
            }
            return (display_key, ckey, cid);
        }

        if let Some(existing_snapshot) = self.entries.get(&uid_str).cloned() {
            // 1. Honor explicit admin-configured `linked_ckey` override verbatim.
            if let Some(ref linked_raw) = existing_snapshot.linked_ckey {
                let linked_ckey = crate::world::ckey(linked_raw);
                if !linked_ckey.is_empty() {
                    let linked_key = linked_raw.trim().to_string();
                    let mut dirty = false;
                    if let Some(existing) = self.entries.get_mut(&uid_str) {
                        if existing.last_username != username {
                            existing.last_username = username.to_string();
                            dirty = true;
                        }
                        if existing.ckey != linked_ckey || existing.key != linked_key {
                            self.ckey_owners.remove(&existing.ckey);
                            existing.ckey = linked_ckey.clone();
                            existing.key = linked_key.clone();
                            self.ckey_owners.insert(linked_ckey.clone(), uid_str.clone());
                            dirty = true;
                        }
                    }
                    if dirty {
                        self.schedule_save();
                    }
                    return (linked_key, linked_ckey, existing_snapshot.computer_id);
                }
            }

            // 2. Under `Ss14CkeyPolicy::Namespace`, smoothly migrate unlinked legacy
            // entries without `@ss14` into the `@ss14` namespace so upgrading a server
            // immediately isolates unlinked SS14 accounts from BYOND/DMRun ckeys.
            if self.ckey_policy == Ss14CkeyPolicy::Namespace
                && !existing_snapshot.ckey.ends_with(SS14_CKEY_SUFFIX)
            {
                let base_root = {
                    let cleaned = sanitize_ckey(&existing_snapshot.ckey);
                    if cleaned.is_empty() {
                        format!("ss14{}", &user_id.simple().to_string()[..8])
                    } else {
                        cleaned
                    }
                };
                let (new_key, new_ckey) = self.allocate_namespaced_identity(
                    user_id,
                    &existing_snapshot.key,
                    &base_root,
                    Some(&uid_str),
                );
                self.ckey_owners.remove(&existing_snapshot.ckey);
                self.ckey_owners.insert(new_ckey.clone(), uid_str.clone());
                if let Some(existing) = self.entries.get_mut(&uid_str) {
                    existing.ckey = new_ckey.clone();
                    existing.key = new_key.clone();
                    existing.last_username = username.to_string();
                }
                self.schedule_save();
                return (new_key, new_ckey, existing_snapshot.computer_id);
            }

            let mut dirty = false;
            if let Some(existing) = self.entries.get_mut(&uid_str) {
                if existing.last_username != username {
                    existing.last_username = username.to_string();
                    dirty = true;
                }
            }
            if dirty {
                self.schedule_save();
            }
            return (
                existing_snapshot.key,
                existing_snapshot.ckey,
                existing_snapshot.computer_id,
            );
        }

        let base = sanitize_ckey(username);
        let base_root = if base.is_empty() {
            format!("ss14{}", &user_id.simple().to_string()[..8])
        } else {
            base
        };

        let (display_key, ckey) = match self.ckey_policy {
            Ss14CkeyPolicy::Namespace => {
                self.allocate_namespaced_identity(user_id, username, &base_root, None)
            }
            Ss14CkeyPolicy::Raw => {
                if self.reserved_ckeys.contains(&base_root) {
                    let (ns_key, ns_ckey) =
                        self.allocate_namespaced_identity(user_id, username, &base_root, None);
                    eprintln!(
                        "[ss14] ckey '{base_root}' is reserved by DMRun/BYOND accounts or admins.txt; assigning '{ns_ckey}' to SS14 account {uid_str}"
                    );
                    (ns_key, ns_ckey)
                } else {
                    let mut ckey = base_root.clone();
                    let mut suffix = 2u32;
                    while self.is_ckey_taken(&ckey, None) {
                        let suffix_str = suffix.to_string();
                        let truncated: String = base_root
                            .chars()
                            .take(MAX_SS14_CKEY_LEN.saturating_sub(suffix_str.len()))
                            .collect();
                        ckey = format!("{truncated}{suffix_str}");
                        suffix = suffix.saturating_add(1);
                    }
                    let display_key = if ckey == base_root {
                        sanitize_display_key(username, &ckey)
                    } else {
                        ckey.clone()
                    };
                    (display_key, ckey)
                }
            }
        };

        let entry = PersistedAccountEntry {
            ckey: ckey.clone(),
            key: display_key.clone(),
            computer_id: cid.clone(),
            last_username: username.to_string(),
            linked_ckey: None,
        };
        self.ckey_owners.insert(ckey.clone(), uid_str.clone());
        self.entries.insert(uid_str, entry);
        self.schedule_save();
        (display_key, ckey, cid)
    }

    fn schedule_save(&mut self) {
        let doc = PersistedAccountFile {
            version: 1,
            accounts: self.entries.clone(),
        };
        if self.writer_join.is_none() {
            if let Err(e) = write_account_file_atomic(&self.path, &doc, 1) {
                eprintln!(
                    "[ss14] warning: failed to save account store {}: {e:#}",
                    self.path.display()
                );
            }
            return;
        }
        let (lock, cv) = &*self.writer_state;
        let mut st = match lock.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        st.pending = Some(doc);
        st.dirty_since.get_or_insert_with(Instant::now);
        cv.notify_one();
    }
}

impl Drop for Ss14AccountStore {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.writer_state;
            let mut st = match lock.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            st.shutdown = true;
            st.flush_now = true;
            cv.notify_all();
        }
        if let Some(handle) = self.writer_join.take() {
            let _ = handle.join();
        }
    }
}

fn sanitize_ckey(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .take(32)
        .collect()
}

fn sanitize_display_key(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect();
    if sanitize_ckey(&cleaned).is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

fn sanitize_namespaced_display_key(raw: &str, fallback: &str) -> String {
    let cleaned_base: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control() && *c != '@')
        .take(MAX_SS14_NS_BASE_LEN)
        .collect::<String>()
        .trim()
        .to_string();
    if sanitize_ckey(&cleaned_base).is_empty() {
        fallback.to_string()
    } else {
        format!("{cleaned_base}{SS14_CKEY_SUFFIX}")
    }
}

fn deterministic_computer_id(user_id: Uuid) -> String {
    let mut material = Vec::with_capacity(15 + 16);
    material.extend_from_slice(b"dmrun-ss14-cid:");
    material.extend_from_slice(user_id.as_bytes());
    let hash = blake2b_256_bytes(&material);
    let n = u64::from_le_bytes([
        hash[0], hash[1], hash[2], hash[3], hash[4], hash[5], hash[6], hash[7],
    ]);
    let cid = 1_000_000_000u64 + (n % 9_000_000_000u64);
    cid.to_string()
}

// ============================================================================
// Static Rsc/<id> Preload Scanner & Dynamic Resource / Audio Loader
// ============================================================================

fn is_preloadable_static_ext(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "dmi" | "ogg" | "wav" | "png"
    )
}

fn is_preloadable_gags_ext(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(ext.to_ascii_lowercase().as_str(), "dmi" | "png")
}

/// Scan declared DM resources AND walk `rsc_root` (plus pre-warmed `tmp/gags/icons` if present)
/// for static `.dmi`, `.ogg`, `.wav`, and `.png` files, assigning deterministic sorted `1..=N`
/// IDs for zero-UDP HTTP Zstd ACZ preloading under `Rsc/<id>`.
fn scan_static_resources(
    rsc_root: &Path,
    declared_resources: &[String],
) -> Vec<(u32, String, Vec<u8>)> {
    // Map lowercase lookup key -> original disk-case relative path so case-sensitive
    // Linux filesystems resolve mixed-case DM resources cleanly. BTreeMap guarantees
    // deterministic lexicographical ordering for stable ACZ manifest hashes.
    let mut candidates: BTreeMap<String, String> = BTreeMap::new();
    for raw in declared_resources {
        let rel = sanitize_dm_asset_rel_path(raw);
        let norm = rel.to_ascii_lowercase();
        if !norm.is_empty() && is_preloadable_static_ext(&norm) {
            candidates.entry(norm).or_insert(rel);
        }
    }
    // Always walk `rsc_root` in addition to `declared_resources` so runtime-constructed or
    // undeclared static `.dmi` / audio files are also preloaded into ACZ instead of streaming
    // on demand over UDP.
    walk_static_rsc_dir(rsc_root, rsc_root, 0, &mut candidates);

    // Also include pre-warmed GAGS icons under `tmp/gags/icons` if present.
    let prewarmed_gags_dir = rsc_root.join("tmp").join("gags").join("icons");
    if prewarmed_gags_dir.is_dir() {
        walk_prewarmed_gags_dir(rsc_root, &prewarmed_gags_dir, 0, &mut candidates);
    }

    let mut out = Vec::new();
    let mut total_bytes = 0u64;
    let mut next_id = 1u32;

    for (norm, disk_rel) in candidates {
        let Some(disk_path) = crate::net::safe_join(rsc_root, &disk_rel, true)
            .or_else(|| (disk_rel != norm).then(|| crate::net::safe_join(rsc_root, &norm, true)).flatten())
        else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(&disk_path) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_STATIC_RSC_FILE_BYTES {
            continue;
        }
        if total_bytes.saturating_add(meta.len()) > MAX_STATIC_RSC_TOTAL_BYTES {
            eprintln!(
                "[ss14] static preload cap ({} MiB) reached after {} resources; remaining assets will stream on demand",
                MAX_STATIC_RSC_TOTAL_BYTES / (1024 * 1024),
                out.len()
            );
            break;
        }
        let Ok(bytes) = std::fs::read(&disk_path) else {
            continue;
        };
        total_bytes = total_bytes.saturating_add(bytes.len() as u64);
        out.push((next_id, norm, bytes));
        next_id = match next_id.checked_add(1) {
            Some(id) => id,
            None => break,
        };
    }

    out
}

fn walk_static_rsc_dir(root: &Path, dir: &Path, depth: usize, out: &mut BTreeMap<String, String>) {
    if depth > 8 || out.len() >= 32_768 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if ft.is_dir() {
            if matches!(
                name_str.as_ref(),
                ".git" | "tmp" | "data" | "cache" | "target" | "node_modules" | "ss14-client-pack"
            ) {
                continue;
            }
            walk_static_rsc_dir(root, &path, depth + 1, out);
        } else if ft.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let raw_rel = sanitize_dm_asset_rel_path(&rel.to_string_lossy());
                let norm = raw_rel.to_ascii_lowercase();
                if !norm.is_empty() && is_preloadable_static_ext(&norm) {
                    // Prefer the verified on-disk casing so mixed-case assets resolve on Linux.
                    out.insert(norm, raw_rel);
                }
            }
        }
    }
}

fn walk_prewarmed_gags_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut BTreeMap<String, String>,
) {
    if depth > 6 || out.len() >= 32_768 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if ft.is_dir() {
            if matches!(name_str.as_ref(), ".git" | "node_modules" | "target") {
                continue;
            }
            walk_prewarmed_gags_dir(root, &path, depth + 1, out);
        } else if ft.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let raw_rel = sanitize_dm_asset_rel_path(&rel.to_string_lossy());
                let norm = raw_rel.to_ascii_lowercase();
                if !norm.is_empty() && is_preloadable_gags_ext(&norm) {
                    out.insert(norm, raw_rel);
                }
            }
        }
    }
}

fn sanitize_dm_asset_rel_path(raw: &str) -> String {
    let without_query = raw.split(['?', '#']).next().unwrap_or(raw);
    let replaced = without_query.replace('\\', "/");
    let mut s = replaced.trim();
    loop {
        if let Some(rest) = s.strip_prefix("./") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix('/') {
            s = rest;
        } else {
            break;
        }
    }
    if s.len() >= 4 && s[..4].eq_ignore_ascii_case("rsc/") {
        s = &s[4..];
        while let Some(rest) = s.strip_prefix("./").or_else(|| s.strip_prefix('/')) {
            s = rest;
        }
    }
    s.to_string()
}

fn normalize_dm_asset_path(raw: &str) -> String {
    let mut s = normalize_resource_lookup_key(raw.split(['?', '#']).next().unwrap_or(raw));
    if let Some(rest) = s.strip_prefix("rsc/") {
        s = normalize_resource_lookup_key(rest);
    }
    s
}

fn decode_url_component(s: &str, plus_is_space: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(if plus_is_space && b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// True for dynamic runtime resource paths (cached browse/icon/sound entries,
/// GAGS / `/icon` outputs, resource refs) that may be populated lazily after an
/// earlier probe and must therefore never permanently poison `missing`.
fn is_dynamic_resource_path(norm: &str) -> bool {
    norm.starts_with("cache/")
        || norm.starts_with("data/dmrun-rsc/")
        || norm.starts_with("tmp/")
        || norm.starts_with("data/")
        || norm.starts_with("[0x")
}

fn is_safe_runtime_rel(rel: &str) -> bool {
    !rel.is_empty()
        && !Path::new(rel).is_absolute()
        && !rel.split('/').any(|seg| seg == "..")
        && (rel.starts_with("data/dmrun-rsc/")
            || rel.starts_with("tmp/")
            || rel.starts_with("data/")
            || rel.starts_with("cache/"))
}

fn resolve_rsc_disk_path(rsc_root: &Path, dme_dir: &Path, rel: &str) -> Option<PathBuf> {
    crate::net::safe_join(rsc_root, rel, true)
        .or_else(|| {
            if !rel.contains("..") {
                let joined = rsc_root.join(rel);
                (joined.is_file() && joined.starts_with(rsc_root)).then_some(joined)
            } else {
                None
            }
        })
        .or_else(|| {
            (dme_dir != rsc_root)
                .then(|| crate::net::safe_join(dme_dir, rel, true))
                .flatten()
        })
        .or_else(|| {
            // Runtime-generated `/icon`, GAGS, and sound snapshot files are written
            // under `data/dmrun-rsc/` (or `tmp/`/`data/`/`cache/`) relative to CWD.
            if is_safe_runtime_rel(rel) {
                let p = PathBuf::from(rel);
                p.is_file().then_some(p)
            } else {
                None
            }
        })
}

fn resolve_rsc_disk_path_preserving_case(
    rsc_root: &Path,
    dme_dir: &Path,
    raw_rel: &str,
    norm: &str,
) -> Option<PathBuf> {
    resolve_rsc_disk_path(rsc_root, dme_dir, raw_rel).or_else(|| {
        (raw_rel != norm)
            .then(|| resolve_rsc_disk_path(rsc_root, dme_dir, norm))
            .flatten()
    })
}

fn read_rsc_bytes(rsc_root: &Path, dme_dir: &Path, rel: &str) -> Option<Vec<u8>> {
    let path = resolve_rsc_disk_path(rsc_root, dme_dir, rel)?;
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_DYNAMIC_RSC_BYTES {
        return None;
    }
    std::fs::read(&path).ok()
}

fn read_rsc_bytes_preserving_case(
    rsc_root: &Path,
    dme_dir: &Path,
    raw_rel: &str,
    norm: &str,
) -> Option<Vec<u8>> {
    read_rsc_bytes(rsc_root, dme_dir, raw_rel).or_else(|| {
        (raw_rel != norm)
            .then(|| read_rsc_bytes(rsc_root, dme_dir, norm))
            .flatten()
    })
}

/// Bridge-local TTL cache for dynamic icon resources (`/cache/...`, `data/dmrun-rsc/...`,
/// `tmp/...`, `[0x...]`) eliminating per-tick `fs::read` and `rsc_cache` mutex contention
/// while still picking up live GAGS/dynamic icon mutations within `ttl` (250 ms).
#[derive(Clone, Debug)]
struct DynamicIconEntry {
    res_id: i32,
    last_checked: Instant,
    file_sig: Option<(SystemTime, u64)>,
    rsc_ptr: Option<usize>,
}

struct DynamicIconCache {
    entries: HashMap<String, DynamicIconEntry>,
    ttl: Duration,
}

impl Default for DynamicIconCache {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicIconCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            ttl: DYNAMIC_ICON_CACHE_TTL,
        }
    }

    #[cfg(test)]
    fn expire_all(&mut self) {
        let old = Instant::now() - self.ttl - Duration::from_secs(1);
        for entry in self.entries.values_mut() {
            entry.last_checked = old;
        }
    }

    fn insert(&mut self, norm: String, entry: DynamicIconEntry) {
        if self.entries.len() >= MAX_DYNAMIC_ICON_CACHE_ENTRIES && !self.entries.contains_key(&norm)
        {
            self.entries.clear();
        }
        self.entries.insert(norm, entry);
    }
}

/// Resolve a `/cache/<scope>/<alias>` entry from DMRun's `rsc_cache` (or `web_icons`
/// fallback, matching `CacheFiles::open`), returning either direct bytes (plus cheap
/// pointer/file signature metadata) or a mapped static resource path from `web_icons`.
enum CacheResolve {
    Bytes {
        bytes: Vec<u8>,
        file_sig: Option<(SystemTime, u64)>,
        rsc_ptr: Option<usize>,
    },
    Unchanged,
    MappedPath(String),
}

fn cached_file_signature(file: &CachedFile) -> (Option<(SystemTime, u64)>, Option<usize>) {
    match file {
        CachedFile::Bytes(arc) => (None, Some(Arc::as_ptr(arc) as usize)),
        CachedFile::Path(p) => {
            let sig = std::fs::metadata(p)
                .ok()
                .filter(|m| m.is_file())
                .and_then(|m| Some((m.modified().ok()?, m.len())));
            (sig, None)
        }
        CachedFile::Archive(_) => (None, None),
    }
}

type DynamicIconSig = (Option<(SystemTime, u64)>, Option<usize>);

fn lookup_cache_or_web_icon(
    rsc_ctx: &ResourceLookupCtx<'_>,
    raw_rel: &str,
    norm: &str,
    prev_sig: Option<DynamicIconSig>,
) -> Option<CacheResolve> {
    // 1. Direct `web_icons` resource reference (e.g. `"[0xc000001]"`).
    if let Some(mapped) = rsc_ctx
        .web_icons
        .get(raw_rel)
        .or_else(|| (raw_rel != norm).then(|| rsc_ctx.web_icons.get(norm)).flatten())
    {
        return Some(CacheResolve::MappedPath(mapped.clone()));
    }

    // 2. Scoped `/cache/<scope>/<alias>` (case-insensitive `cache/` prefix).
    let rest = if raw_rel.len() >= 6 && raw_rel[..6].eq_ignore_ascii_case("cache/") {
        &raw_rel[6..]
    } else {
        return None;
    };
    let (scope, raw_alias) = rest.split_once('/')?;
    if scope.is_empty() || raw_alias.is_empty() {
        return None;
    }
    let decoded = decode_url_component(raw_alias, false);
    let form_decoded = raw_alias
        .contains('+')
        .then(|| decode_url_component(raw_alias, true));

    let cached_file = {
        #[cfg(test)]
        TEST_RSC_CACHE_LOCKS.with(|c| c.set(c.get().saturating_add(1)));
        let guard = rsc_ctx.rsc_cache.lock().ok()?;
        guard.get(scope).and_then(|entries| {
            entries
                .get(&decoded)
                .or_else(|| form_decoded.as_deref().and_then(|f| entries.get(f)))
                .or_else(|| entries.get(raw_alias))
                .cloned()
        })
    };
    if let Some(file) = cached_file {
        let (file_sig, rsc_ptr) = cached_file_signature(&file);
        if let Some((prev_fsig, prev_ptr)) = prev_sig {
            let ptr_match = prev_ptr.is_some() && prev_ptr == rsc_ptr;
            let file_match = prev_fsig.is_some() && prev_fsig == file_sig;
            if ptr_match || file_match {
                return Some(CacheResolve::Unchanged);
            }
        }
        if let Ok(bytes) = file.read_vec(MAX_DYNAMIC_RSC_BYTES as usize) {
            if !bytes.is_empty() {
                return Some(CacheResolve::Bytes {
                    bytes,
                    file_sig,
                    rsc_ptr,
                });
            }
        }
    }

    if let Some(mapped) = rsc_ctx
        .web_icons
        .get(&decoded)
        .or_else(|| form_decoded.as_deref().and_then(|f| rsc_ctx.web_icons.get(f)))
        .or_else(|| rsc_ctx.web_icons.get(raw_alias))
    {
        return Some(CacheResolve::MappedPath(mapped.clone()));
    }

    None
}

fn resolve_icon_resource(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    missing: &mut HashSet<String>,
    dyn_cache: &mut DynamicIconCache,
    raw_path: &str,
) -> Option<i32> {
    let raw_rel = sanitize_dm_asset_rel_path(raw_path);
    let norm = normalize_dm_asset_path(raw_path);
    if norm.is_empty() {
        return None;
    }
    let dynamic = is_dynamic_resource_path(&norm);
    let now = Instant::now();
    if !dynamic {
        if let Some(id) = server.resources().lookup_path(&norm) {
            return Some(id as i32);
        }
        if missing.contains(&norm) {
            return None;
        }
    } else if let Some(entry) = dyn_cache.entries.get(&norm) {
        // Steady-state O(1) hit: ZERO fs::read and ZERO rsc_cache mutex contention!
        if now.saturating_duration_since(entry.last_checked) < dyn_cache.ttl {
            return Some(entry.res_id);
        }
    }

    let prev_sig = dynamic
        .then(|| dyn_cache.entries.get(&norm).map(|e| (e.file_sig, e.rsc_ptr)))
        .flatten();

    if let Some(resolved) = lookup_cache_or_web_icon(rsc_ctx, &raw_rel, &norm, prev_sig) {
        match resolved {
            CacheResolve::Unchanged => {
                if let Some(entry) = dyn_cache.entries.get_mut(&norm) {
                    entry.last_checked = now;
                    return Some(entry.res_id);
                }
            }
            CacheResolve::Bytes {
                bytes,
                file_sig,
                rsc_ptr,
            } => {
                if dynamic {
                    match server.upsert_dynamic_resource(&norm, Arc::from(bytes)) {
                        Ok((id, _)) => {
                            dyn_cache.insert(
                                norm,
                                DynamicIconEntry {
                                    res_id: id,
                                    last_checked: now,
                                    file_sig,
                                    rsc_ptr,
                                },
                            );
                            return Some(id);
                        }
                        Err(e) => {
                            eprintln!("[ss14] upsert_dynamic_resource error for '{norm}': {e:#}");
                            return server.resources().lookup_path(&norm).map(|id| id as i32);
                        }
                    }
                }
                let id = server.register_dynamic_resource(Some(&norm), bytes);
                return Some(id as i32);
            }
            CacheResolve::MappedPath(mapped) => {
                if mapped != raw_path {
                    return resolve_icon_resource(server, rsc_ctx, missing, dyn_cache, &mapped);
                }
            }
        }
    }

    if let Some(disk_path) =
        resolve_rsc_disk_path_preserving_case(rsc_ctx.rsc_root, rsc_ctx.dme_dir, &raw_rel, &norm)
    {
        if let Ok(meta) = std::fs::metadata(&disk_path) {
            if meta.is_file() && meta.len() > 0 && meta.len() <= MAX_DYNAMIC_RSC_BYTES {
                let file_sig = meta.modified().ok().map(|m| (m, meta.len()));
                if dynamic {
                    if let Some((Some(prev_fsig), _)) = prev_sig {
                        if file_sig == Some(prev_fsig) {
                            if let Some(entry) = dyn_cache.entries.get_mut(&norm) {
                                entry.last_checked = now;
                                return Some(entry.res_id);
                            }
                        }
                    }
                }
                #[cfg(test)]
                TEST_DISK_ICON_READS.with(|c| c.set(c.get().saturating_add(1)));
                if let Ok(bytes) = std::fs::read(&disk_path) {
                    if dynamic {
                        match server.upsert_dynamic_resource(&norm, Arc::from(bytes)) {
                            Ok((id, _)) => {
                                dyn_cache.insert(
                                    norm,
                                    DynamicIconEntry {
                                        res_id: id,
                                        last_checked: now,
                                        file_sig,
                                        rsc_ptr: None,
                                    },
                                );
                                return Some(id);
                            }
                            Err(e) => {
                                eprintln!(
                                    "[ss14] upsert_dynamic_resource error for '{norm}': {e:#}"
                                );
                                return server.resources().lookup_path(&norm).map(|id| id as i32);
                            }
                        }
                    }
                    let id = server.register_dynamic_resource(Some(&norm), bytes);
                    return Some(id as i32);
                }
            }
        }
    }

    if dynamic {
        // If a previously registered dynamic resource was later evicted from `rsc_cache`
        // or temp storage, keep serving its last registered ID instead of returning None.
        if let Some(id) = server.resources().lookup_path(&norm) {
            dyn_cache.insert(
                norm,
                DynamicIconEntry {
                    res_id: id as i32,
                    last_checked: now,
                    file_sig: None,
                    rsc_ptr: None,
                },
            );
            return Some(id as i32);
        }
    } else {
        missing.insert(norm);
    }
    None
}

fn sniff_sound_format(bytes: &[u8]) -> Option<SoundFormat> {
    if bytes.len() >= 4 && &bytes[..4] == b"OggS" {
        return Some(SoundFormat::Ogg);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return Some(SoundFormat::Wav);
    }
    None
}

fn read_sound_bytes(
    rsc_ctx: &ResourceLookupCtx<'_>,
    raw_rel: &str,
    norm: &str,
) -> Option<Vec<u8>> {
    if let Some(resolved) = lookup_cache_or_web_icon(rsc_ctx, raw_rel, norm, None) {
        match resolved {
            CacheResolve::Bytes { bytes, .. } => return Some(bytes),
            CacheResolve::MappedPath(mapped) => {
                let m_rel = sanitize_dm_asset_rel_path(&mapped);
                let m_norm = normalize_dm_asset_path(&mapped);
                if let Some(bytes) = read_rsc_bytes_preserving_case(
                    rsc_ctx.rsc_root,
                    rsc_ctx.dme_dir,
                    &m_rel,
                    &m_norm,
                ) {
                    return Some(bytes);
                }
            }
            CacheResolve::Unchanged => {}
        }
    }
    read_rsc_bytes_preserving_case(rsc_ctx.rsc_root, rsc_ctx.dme_dir, raw_rel, norm)
}

#[derive(Clone, Debug)]
struct PendingSoundDelivery {
    peer_id: PeerId,
    channel: u16,
    channel_gen: u64,
    raw_volume: f32,
    eff_volume: f32,
    offset: f32,
    repeat: u8,
    file: String,
    x: f32,
    y: f32,
    z: f32,
    falloff: f32,
    status: i32,
}

struct TranscodeJob {
    cache_key: String,
    norm: String,
    ext: Option<String>,
    dynamic: bool,
    raw_bytes: Vec<u8>,
}

struct TranscodeResult {
    cache_key: String,
    norm: String,
    dynamic: bool,
    outcome: std::result::Result<Vec<u8>, String>,
}

enum SoundResolveOutcome {
    Ready(i32, SoundFormat),
    Deferred,
    Unavailable,
}

/// Bounded single-thread background MP3/FLAC -> PCM WAV transcoder with duplicate
/// path coalescing and decoded-payload size capping against [`MAX_DYNAMIC_RSC_BYTES`].
struct AudioTranscodeWorker {
    job_tx: Option<SyncSender<TranscodeJob>>,
    res_rx: Receiver<TranscodeResult>,
    in_flight: HashMap<String, Vec<PendingSoundDelivery>>,
    join: Option<JoinHandle<()>>,
}

impl AudioTranscodeWorker {
    fn spawn() -> Self {
        let (job_tx, job_rx) = sync_channel::<TranscodeJob>(MAX_AUDIO_TRANSCODE_QUEUE);
        let (res_tx, res_rx) = channel::<TranscodeResult>();
        let join = thread::Builder::new()
            .name("dmrun-ss14-audio".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let outcome =
                        crate::rustg_sound::decode_to_pcm_wav(&job.raw_bytes, job.ext.as_deref())
                            .and_then(|wav| {
                                if wav.len() as u64 > MAX_DYNAMIC_RSC_BYTES {
                                    Err(format!(
                                        "decoded WAV ({} bytes) exceeds {} MiB limit",
                                        wav.len(),
                                        MAX_DYNAMIC_RSC_BYTES / (1024 * 1024)
                                    ))
                                } else {
                                    Ok(wav)
                                }
                            });
                    let _ = res_tx.send(TranscodeResult {
                        cache_key: job.cache_key,
                        norm: job.norm,
                        dynamic: job.dynamic,
                        outcome,
                    });
                }
            })
            .ok();
        Self {
            job_tx: join.as_ref().map(|_| job_tx),
            res_rx,
            in_flight: HashMap::new(),
            join,
        }
    }

    fn enqueue(
        &mut self,
        cache_key: String,
        norm: String,
        ext: Option<String>,
        dynamic: bool,
        raw_bytes: Vec<u8>,
        delivery: PendingSoundDelivery,
    ) -> bool {
        if let Some(waiters) = self.in_flight.get_mut(&cache_key) {
            if waiters.len() < MAX_AUDIO_TRANSCODE_WAITERS_PER_KEY {
                waiters.push(delivery);
            }
            return true;
        }
        if self.in_flight.len() >= MAX_AUDIO_TRANSCODE_INFLIGHT_KEYS {
            return false;
        }
        let Some(tx) = self.job_tx.as_ref() else {
            return false;
        };
        let job = TranscodeJob {
            cache_key: cache_key.clone(),
            norm,
            ext,
            dynamic,
            raw_bytes,
        };
        match tx.try_send(job) {
            Ok(()) => {
                self.in_flight.insert(cache_key, vec![delivery]);
                true
            }
            Err(TrySendError::Full(_)) => {
                eprintln!("[ss14] audio transcode queue full; dropping '{cache_key}'");
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    fn drain_completed(
        &mut self,
        server: &mut Ss14Server,
        sessions: &mut HashMap<PeerId, ClientSession>,
        missing: &mut HashSet<String>,
    ) -> usize {
        let mut completed = 0usize;
        while let Ok(res) = self.res_rx.try_recv() {
            completed += 1;
            let waiters = self.in_flight.remove(&res.cache_key).unwrap_or_default();
            match res.outcome {
                Ok(wav) => {
                    let res_id = server.register_dynamic_resource(Some(&res.cache_key), wav) as i32;
                    for d in waiters {
                        let Some(session) = sessions.get_mut(&d.peer_id) else {
                            continue;
                        };
                        if d.channel != 0
                            && session.sound_channel_gen.get(&d.channel).copied()
                                != Some(d.channel_gen)
                        {
                            // Channel was stopped or superseded while transcoding.
                            continue;
                        }
                        let sound = MsgSound::play_byond(
                            d.channel,
                            d.eff_volume,
                            d.offset,
                            0.0,
                            d.repeat,
                            d.file.clone(),
                            res_id,
                            SoundFormat::Wav,
                        );
                        let _ = server.send_sound(d.peer_id, &sound);
                        if (1..=MAX_OPENDREAM_SOUND_CHANNEL).contains(&d.channel) {
                            session.active_sound_channels.insert(
                                d.channel,
                                ActiveSoundChannel {
                                    file: d.file,
                                    res_id,
                                    format: SoundFormat::Wav,
                                    volume: d.raw_volume,
                                    last_sent_eff_volume: d.eff_volume,
                                    offset: d.offset,
                                    started_at: Instant::now(),
                                    repeat: d.repeat,
                                    x: d.x,
                                    y: d.y,
                                    z: d.z,
                                    falloff: d.falloff,
                                    status: d.status,
                                },
                            );
                        }
                    }
                }
                Err(e) => {
                    eprintln!("[ss14] async sound transcode failed for '{}': {e}", res.norm);
                    if !res.dynamic {
                        missing.insert(res.cache_key);
                    }
                }
            }
        }
        completed
    }
}

impl Drop for AudioTranscodeWorker {
    fn drop(&mut self) {
        self.job_tx.take();
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

fn resolve_sound_resource_async(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    missing: &mut HashSet<String>,
    audio_worker: Option<&mut AudioTranscodeWorker>,
    pending_delivery: Option<PendingSoundDelivery>,
    raw_path: &str,
) -> SoundResolveOutcome {
    let raw_rel = sanitize_dm_asset_rel_path(raw_path);
    let norm = normalize_dm_asset_path(raw_path);
    if norm.is_empty() {
        return SoundResolveOutcome::Unavailable;
    }
    let dynamic = is_dynamic_resource_path(&norm);
    let ext = norm
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "ogg" => {
            if let Some(id) = server.resources().lookup_path(&norm) {
                return SoundResolveOutcome::Ready(id as i32, SoundFormat::Ogg);
            }
            if !dynamic && missing.contains(&norm) {
                return SoundResolveOutcome::Unavailable;
            }
            let Some(bytes) = read_sound_bytes(rsc_ctx, &raw_rel, &norm) else {
                if !dynamic {
                    missing.insert(norm);
                }
                return SoundResolveOutcome::Unavailable;
            };
            let id = server.register_dynamic_resource(Some(&norm), bytes);
            SoundResolveOutcome::Ready(id as i32, SoundFormat::Ogg)
        }
        "wav" => {
            if let Some(id) = server.resources().lookup_path(&norm) {
                return SoundResolveOutcome::Ready(id as i32, SoundFormat::Wav);
            }
            if !dynamic && missing.contains(&norm) {
                return SoundResolveOutcome::Unavailable;
            }
            let Some(bytes) = read_sound_bytes(rsc_ctx, &raw_rel, &norm) else {
                if !dynamic {
                    missing.insert(norm);
                }
                return SoundResolveOutcome::Unavailable;
            };
            let id = server.register_dynamic_resource(Some(&norm), bytes);
            SoundResolveOutcome::Ready(id as i32, SoundFormat::Wav)
        }
        _ => {
            // Check already-registered raw Ogg/Wav (for extensionless cache keys) or transcoded WAV.
            let cache_key = format!("__wav__/{norm}");
            if let Some(id) = server.resources().lookup_path(&cache_key) {
                return SoundResolveOutcome::Ready(id as i32, SoundFormat::Wav);
            }
            if let Some(id) = server.resources().lookup_path(&norm) {
                if let Some(bytes) = server.resources().get_bytes(id) {
                    if let Some(fmt) = sniff_sound_format(&bytes) {
                        return SoundResolveOutcome::Ready(id as i32, fmt);
                    }
                }
            }
            if !dynamic && missing.contains(&cache_key) {
                return SoundResolveOutcome::Unavailable;
            }
            // If already in-flight on the background transcoder, coalesce immediately without disk I/O!
            if let (Some(worker), Some(delivery)) = (audio_worker, pending_delivery) {
                if let Some(waiters) = worker.in_flight.get_mut(&cache_key) {
                    if waiters.len() < MAX_AUDIO_TRANSCODE_WAITERS_PER_KEY {
                        waiters.push(delivery);
                    }
                    return SoundResolveOutcome::Deferred;
                }
                let Some(raw_bytes) = read_sound_bytes(rsc_ctx, &raw_rel, &norm) else {
                    if !dynamic {
                        missing.insert(cache_key);
                    }
                    return SoundResolveOutcome::Unavailable;
                };
                if let Some(fmt) = sniff_sound_format(&raw_bytes) {
                    let id = server.register_dynamic_resource(Some(&norm), raw_bytes);
                    return SoundResolveOutcome::Ready(id as i32, fmt);
                }
                let ext_opt = (!ext.is_empty()).then_some(ext);
                if worker.enqueue(cache_key, norm, ext_opt, dynamic, raw_bytes, delivery) {
                    return SoundResolveOutcome::Deferred;
                }
                return SoundResolveOutcome::Unavailable;
            }

            let Some(raw_bytes) = read_sound_bytes(rsc_ctx, &raw_rel, &norm) else {
                if !dynamic {
                    missing.insert(cache_key);
                }
                return SoundResolveOutcome::Unavailable;
            };
            if let Some(fmt) = sniff_sound_format(&raw_bytes) {
                let id = server.register_dynamic_resource(Some(&norm), raw_bytes);
                return SoundResolveOutcome::Ready(id as i32, fmt);
            }
            // Synchronous fallback (unit tests without background worker).
            let hint = (!ext.is_empty()).then_some(ext.as_str());
            match crate::rustg_sound::decode_to_pcm_wav(&raw_bytes, hint) {
                Ok(wav) if (wav.len() as u64) <= MAX_DYNAMIC_RSC_BYTES => {
                    let id = server.register_dynamic_resource(Some(&cache_key), wav);
                    SoundResolveOutcome::Ready(id as i32, SoundFormat::Wav)
                }
                Ok(wav) => {
                    eprintln!(
                        "[ss14] sound transcode for '{norm}' exceeded {} MiB cap ({} bytes)",
                        MAX_DYNAMIC_RSC_BYTES / (1024 * 1024),
                        wav.len()
                    );
                    if !dynamic {
                        missing.insert(cache_key);
                    }
                    SoundResolveOutcome::Unavailable
                }
                Err(e) => {
                    eprintln!("[ss14] sound transcode failed for '{norm}': {e}");
                    if !dynamic {
                        missing.insert(cache_key);
                    }
                    SoundResolveOutcome::Unavailable
                }
            }
        }
    }
}

#[cfg(test)]
fn resolve_sound_resource(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    missing: &mut HashSet<String>,
    raw_path: &str,
) -> Option<(i32, SoundFormat)> {
    match resolve_sound_resource_async(server, rsc_ctx, missing, None, None, raw_path) {
        SoundResolveOutcome::Ready(id, fmt) => Some((id, fmt)),
        SoundResolveOutcome::Deferred | SoundResolveOutcome::Unavailable => None,
    }
}

// ============================================================================
// BYOND screen_loc Parser -> OpenDream ScreenLocation
// ============================================================================

/// Parse a BYOND `screen_loc` string (e.g. `"WEST+1:4,SOUTH+2:-3"`, `"CENTER"`,
/// `"SOUTH,WEST"`, `"WEST+0.5,SOUTH+0.5"`, `"1,1 to 15,15"`, `"map:CENTER"`)
/// into an OpenDream [`ScreenLocation`] using default 32×32 icon dimensions.
#[cfg(test)]
pub(crate) fn parse_screen_loc(raw: &str) -> Option<ScreenLocation> {
    parse_screen_loc_with_icon_size(raw, (32, 32))
}

/// Parse a BYOND `screen_loc` string into an OpenDream [`ScreenLocation`],
/// converting fractional tile offsets using the world's `(icon_w, icon_h)`.
fn parse_screen_loc_with_icon_size(raw: &str, icon_size: (i32, i32)) -> Option<ScreenLocation> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (map_control, body) = split_screen_map_prefix(trimmed);
    let (start_str, end_str) = split_screen_to(body);
    let mut loc = parse_screen_point(start_str, icon_size)?;
    loc.map_control = map_control.map(ToOwned::to_owned);
    if let Some(end) = end_str {
        if let Some(mut end_loc) = parse_screen_point(end, icon_size) {
            end_loc.map_control = loc.map_control.clone();
            loc.range = Some(Box::new(end_loc));
        }
    }
    Some(loc)
}

fn parse_single_token_screen_loc(s: &str) -> Option<(HorizontalAnchor, VerticalAnchor)> {
    match s.trim().to_ascii_uppercase().as_str() {
        "CENTER" => Some((HorizontalAnchor::Center, VerticalAnchor::Center)),
        "NORTHWEST" => Some((HorizontalAnchor::West, VerticalAnchor::North)),
        "TOPLEFT" => Some((HorizontalAnchor::Left, VerticalAnchor::Top)),
        "NORTHEAST" => Some((HorizontalAnchor::East, VerticalAnchor::North)),
        "TOPRIGHT" => Some((HorizontalAnchor::Right, VerticalAnchor::Top)),
        "SOUTHWEST" => Some((HorizontalAnchor::West, VerticalAnchor::South)),
        "BOTTOMLEFT" => Some((HorizontalAnchor::Left, VerticalAnchor::Bottom)),
        "SOUTHEAST" => Some((HorizontalAnchor::East, VerticalAnchor::South)),
        "BOTTOMRIGHT" => Some((HorizontalAnchor::Right, VerticalAnchor::Bottom)),
        _ => None,
    }
}

fn split_screen_map_prefix(s: &str) -> (Option<&str>, &str) {
    const KEYWORDS: [&str; 17] = [
        "CENTER",
        "WEST",
        "EAST",
        "NORTH",
        "SOUTH",
        "LEFT",
        "RIGHT",
        "TOP",
        "BOTTOM",
        "NORTHWEST",
        "NORTHEAST",
        "SOUTHWEST",
        "SOUTHEAST",
        "TOPLEFT",
        "TOPRIGHT",
        "BOTTOMLEFT",
        "BOTTOMRIGHT",
    ];
    let Some((prefix, rest)) = s.split_once(':') else {
        return (None, s);
    };
    let p = prefix.trim();
    let rest = rest.trim();
    if p.is_empty() || rest.is_empty() {
        return (None, s);
    }
    let first = p.as_bytes()[0];
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return (None, s);
    }
    if !p
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'[' | b']'))
    {
        return (None, s);
    }
    let up = p.to_ascii_uppercase();
    if KEYWORDS.iter().any(|kw| {
        up == *kw
            || up
                .strip_prefix(kw)
                .is_some_and(|r| r.starts_with('+') || r.starts_with('-') || r.starts_with(' '))
    }) {
        return (None, s);
    }
    // Accept `map_control:` when `rest` is a comma-separated coordinate, a `" to "` range,
    // or a valid single-token keyword (e.g. `"map:CENTER"`, `"preview_map:SOUTHWEST to NORTHEAST"`).
    let (rest_start, rest_end) = split_screen_to(rest);
    let valid_rest = rest.contains(',')
        || rest_end.is_some()
        || parse_single_token_screen_loc(rest_start).is_some();
    if !valid_rest {
        return (None, s);
    }
    (Some(p), rest)
}

fn split_screen_to(s: &str) -> (&str, Option<&str>) {
    let lower = s.to_ascii_lowercase();
    if let Some(pos) = lower.find(" to ") {
        let a = s[..pos].trim();
        let b = s[pos + 4..].trim();
        if !a.is_empty() && !b.is_empty() {
            return (a, Some(b));
        }
    }
    (s, None)
}

fn parse_screen_point(s: &str, icon_size: (i32, i32)) -> Option<ScreenLocation> {
    if let Some((raw_first, raw_second)) = s.split_once(',') {
        if raw_second.contains(',') {
            return None;
        }
        let mut loc = ScreenLocation::default();
        let swapped_axis = parse_screen_loc_coordinate(&mut loc, raw_first, true, icon_size)?;
        parse_screen_loc_coordinate(&mut loc, raw_second, swapped_axis, icon_size)?;
        return Some(loc);
    }

    let (h_anchor, v_anchor) = parse_single_token_screen_loc(s)?;
    Some(ScreenLocation {
        horizontal_anchor: h_anchor,
        map_control: None,
        pixel_offset_x: 0,
        pixel_offset_y: 0,
        range: None,
        vertical_anchor: v_anchor,
        x: 0,
        y: 0,
    })
}

/// Parse one comma-separated axis coordinate, matching `OpenDreamShared/Dream/ScreenLocation.cs`:
/// - Axis keywords (`NORTH`/`SOUTH`/`TOP`/`BOTTOM` and `WEST`/`EAST`/`LEFT`/`RIGHT`) force their
///   respective axis even when X and Y are swapped (e.g. `"SOUTH,WEST"`, `"NORTH-1,EAST-2"`).
/// - Fractional tile offsets are split into floor tile + `((total - floor) * icon_axis_px) as i32` pixels.
///
/// Returns `Some(true)` if the coordinate wrote to the opposite axis from `is_horizontal`.
fn parse_screen_loc_coordinate(
    loc: &mut ScreenLocation,
    coordinate: &str,
    is_horizontal: bool,
    icon_size: (i32, i32),
) -> Option<bool> {
    let mut pieces: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in coordinate.chars() {
        if ch == ' ' || ch == '\t' {
            continue;
        }
        if matches!(ch, '+' | '-')
            && !current.is_empty()
            && !current.ends_with(':')
            && !current.ends_with('+')
            && !current.ends_with('-')
        {
            pieces.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() {
        pieces.push(current);
    }
    if pieces.is_empty() {
        return None;
    }

    let mut setting_horizontal = is_horizontal;
    let mut is_first_piece = true;
    let mut coordinate_result = 0.0f64;
    let mut pixel_offset_result = 0i32;

    for piece in &pieces {
        let (offset_str, px_opt) = match piece.split_once(':') {
            Some((left, right)) => {
                let px = parse_signed_f64(right)?.round() as i32;
                (left, Some(px))
            }
            None => (piece.as_str(), None),
        };
        if let Some(px) = px_opt {
            pixel_offset_result = pixel_offset_result.saturating_add(px);
        }

        match offset_str.to_ascii_uppercase().as_str() {
            "CENTER" => {
                if setting_horizontal {
                    loc.horizontal_anchor = HorizontalAnchor::Center;
                } else {
                    loc.vertical_anchor = VerticalAnchor::Center;
                }
            }
            "WEST" => {
                loc.horizontal_anchor = HorizontalAnchor::West;
                setting_horizontal = true;
            }
            "EAST" => {
                loc.horizontal_anchor = HorizontalAnchor::East;
                setting_horizontal = true;
            }
            "LEFT" => {
                loc.horizontal_anchor = HorizontalAnchor::Left;
                setting_horizontal = true;
            }
            "RIGHT" => {
                loc.horizontal_anchor = HorizontalAnchor::Right;
                setting_horizontal = true;
            }
            "NORTH" => {
                loc.vertical_anchor = VerticalAnchor::North;
                setting_horizontal = false;
            }
            "SOUTH" => {
                loc.vertical_anchor = VerticalAnchor::South;
                setting_horizontal = false;
            }
            "TOP" => {
                loc.vertical_anchor = VerticalAnchor::Top;
                setting_horizontal = false;
            }
            "BOTTOM" => {
                loc.vertical_anchor = VerticalAnchor::Bottom;
                setting_horizontal = false;
            }
            _ => {
                let offset = parse_signed_f64(offset_str)?;
                coordinate_result += offset;
                if is_first_piece {
                    // BYOND numeric tiles are 1-indexed while OpenDream ScreenLocation is 0-indexed.
                    coordinate_result -= 1.0;
                }
            }
        }
        is_first_piece = false;
    }

    let tile = coordinate_result.floor() as i32;
    let axis_px = f64::from(if setting_horizontal {
        icon_size.0.max(1)
    } else {
        icon_size.1.max(1)
    });
    let extra_px = ((coordinate_result - coordinate_result.floor()) * axis_px) as i32;
    pixel_offset_result = pixel_offset_result.saturating_add(extra_px);

    if setting_horizontal {
        loc.x = tile;
        loc.pixel_offset_x = pixel_offset_result;
    } else {
        loc.y = tile;
        loc.pixel_offset_y = pixel_offset_result;
    }

    Some(setting_horizontal != is_horizontal)
}

fn parse_signed_f64(input: &str) -> Option<f64> {
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut sign = 1.0f64;
    let mut signs = 0usize;
    while i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
        if bytes[i] == b'-' {
            sign = -sign;
        }
        signs += 1;
        if signs > 2 {
            return None;
        }
        i += 1;
    }
    let rest = &input[i..];
    if rest.is_empty()
        || !rest.bytes().any(|b| b.is_ascii_digit())
        || !rest.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    {
        return None;
    }
    let val: f64 = rest.parse().ok()?;
    val.is_finite().then_some(sign * val)
}

/// Normalize cross-anchor range `screen_loc`s (e.g. `"WEST,SOUTH to EAST,NORTH"` or
/// `"SOUTHWEST to NORTHEAST"`) into `(West, South)` coordinates against `view_dims`.
///
/// OpenDream's `ScreenLocation.RepeatX` / `RepeatY` compute `Range.X - X + 1` and
/// `Range.Y - Y + 1` without accounting for differing start/end anchors, which would
/// otherwise collapse full-viewport backdrops to 1×1 tiles.
fn resolve_screen_loc_for_view(mut loc: ScreenLocation, view_dims: (i32, i32)) -> ScreenLocation {
    let view_x = view_dims.0.max(1);
    let view_y = view_dims.1.max(1);
    let h_base = |anchor: HorizontalAnchor| -> i32 {
        match anchor {
            HorizontalAnchor::West | HorizontalAnchor::Left => 0,
            HorizontalAnchor::Center => view_x / 2,
            HorizontalAnchor::East | HorizontalAnchor::Right => view_x - 1,
        }
    };
    let v_base = |anchor: VerticalAnchor| -> i32 {
        match anchor {
            VerticalAnchor::South | VerticalAnchor::Bottom => 0,
            VerticalAnchor::Center => view_y / 2,
            VerticalAnchor::North | VerticalAnchor::Top => view_y - 1,
        }
    };

    if let Some(end) = loc.range.as_mut() {
        if loc.horizontal_anchor != end.horizontal_anchor
            || loc.vertical_anchor != end.vertical_anchor
        {
            let x1 = h_base(loc.horizontal_anchor).saturating_add(loc.x);
            let y1 = v_base(loc.vertical_anchor).saturating_add(loc.y);
            let x2 = h_base(end.horizontal_anchor).saturating_add(end.x);
            let y2 = v_base(end.vertical_anchor).saturating_add(end.y);

            let (min_x, min_px_x, max_x, max_px_x) = if x1 <= x2 {
                (x1, loc.pixel_offset_x, x2, end.pixel_offset_x)
            } else {
                (x2, end.pixel_offset_x, x1, loc.pixel_offset_x)
            };
            let (min_y, min_px_y, max_y, max_px_y) = if y1 <= y2 {
                (y1, loc.pixel_offset_y, y2, end.pixel_offset_y)
            } else {
                (y2, end.pixel_offset_y, y1, loc.pixel_offset_y)
            };

            loc.horizontal_anchor = HorizontalAnchor::West;
            loc.vertical_anchor = VerticalAnchor::South;
            loc.x = min_x;
            loc.y = min_y;
            loc.pixel_offset_x = min_px_x;
            loc.pixel_offset_y = min_px_y;

            end.horizontal_anchor = HorizontalAnchor::West;
            end.vertical_anchor = VerticalAnchor::South;
            end.x = max_x;
            end.y = max_y;
            end.pixel_offset_x = max_px_x;
            end.pixel_offset_y = max_px_y;
        }
    }
    loc
}

/// Format an OpenDream click/drag/hover [`ScreenLocation`] into BYOND's 1-indexed
/// numeric `screen-loc` parameter string (e.g. `"8:16,8:16"`).
fn format_click_screen_loc(loc: &ScreenLocation) -> String {
    format!(
        "{}:{},{}:{}",
        loc.x + 1,
        loc.pixel_offset_x,
        loc.y + 1,
        loc.pixel_offset_y
    )
}

#[allow(dead_code)]
fn format_screen_loc(loc: &ScreenLocation) -> String {
    let h = match loc.horizontal_anchor {
        HorizontalAnchor::West => "WEST",
        HorizontalAnchor::Left => "LEFT",
        HorizontalAnchor::Center => "CENTER",
        HorizontalAnchor::East => "EAST",
        HorizontalAnchor::Right => "RIGHT",
    };
    let v = match loc.vertical_anchor {
        VerticalAnchor::South => "SOUTH",
        VerticalAnchor::Bottom => "BOTTOM",
        VerticalAnchor::Center => "CENTER",
        VerticalAnchor::North => "NORTH",
        VerticalAnchor::Top => "TOP",
    };
    let fmt_axis = |anchor: &str, tile: i32, px: i32| -> String {
        let mut s = if tile == 0 {
            anchor.to_string()
        } else if tile > 0 {
            format!("{anchor}+{tile}")
        } else {
            format!("{anchor}{tile}")
        };
        if px != 0 {
            s.push(':');
            s.push_str(&px.to_string());
        }
        s
    };
    let mut s = format!("{},{}", fmt_axis(h, loc.x, loc.pixel_offset_x), fmt_axis(v, loc.y, loc.pixel_offset_y));
    if let Some(ctrl) = &loc.map_control {
        if !ctrl.is_empty() {
            s = format!("{ctrl}:{s}");
        }
    }
    s
}

// ============================================================================
// DMRun JSON Appearance -> OpenDream DreamAppearance Converter
// ============================================================================

#[inline]
fn json_num_f32(val: Option<&Json>) -> Option<f32> {
    val.and_then(Json::as_f64)
        .filter(|n| n.is_finite())
        .map(|n| n as f32)
}

#[inline]
fn json_num_i32(val: Option<&Json>) -> Option<i32> {
    val.and_then(Json::as_f64)
        .filter(|n| n.is_finite())
        .map(|n| n.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32)
}

#[inline]
fn json_num_u8(val: Option<&Json>) -> Option<u8> {
    val.and_then(Json::as_f64)
        .filter(|n| n.is_finite())
        .map(|n| n.round().clamp(0.0, 255.0) as u8)
}

#[inline]
fn json_truthy(val: Option<&Json>) -> bool {
    match val {
        Some(Json::Bool(b)) => *b,
        Some(Json::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        _ => false,
    }
}

fn parse_byond_color_str_with_default_alpha(raw: &str, default_alpha: u8) -> Option<([u8; 4], bool)> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let b = hex.as_bytes();
        let hex2 = |hi: u8, lo: u8| -> Option<u8> {
            let pair = [hi, lo];
            let s = std::str::from_utf8(&pair).ok()?;
            u8::from_str_radix(s, 16).ok()
        };
        let hex1 = |ch: u8| -> Option<u8> { hex2(ch, ch) };
        return match b.len() {
            3 => Some(([hex1(b[0])?, hex1(b[1])?, hex1(b[2])?, default_alpha], false)),
            4 => Some(([hex1(b[0])?, hex1(b[1])?, hex1(b[2])?, hex1(b[3])?], true)),
            6 => Some((
                [
                    hex2(b[0], b[1])?,
                    hex2(b[2], b[3])?,
                    hex2(b[4], b[5])?,
                    default_alpha,
                ],
                false,
            )),
            8 => Some((
                [
                    hex2(b[0], b[1])?,
                    hex2(b[2], b[3])?,
                    hex2(b[4], b[5])?,
                    hex2(b[6], b[7])?,
                ],
                true,
            )),
            _ => None,
        };
    }
    let rgb = match s.to_ascii_lowercase().as_str() {
        "white" => [255, 255, 255],
        "black" => [0, 0, 0],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "lime" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "cyan" | "aqua" => [0, 255, 255],
        "magenta" | "fuchsia" => [255, 0, 255],
        "gray" | "grey" => [128, 128, 128],
        "silver" => [192, 192, 192],
        "maroon" => [128, 0, 0],
        "navy" => [0, 0, 128],
        "olive" => [128, 128, 0],
        "purple" => [128, 0, 128],
        "teal" => [0, 128, 128],
        "orange" => [255, 165, 0],
        _ => return None,
    };
    Some(([rgb[0], rgb[1], rgb[2], default_alpha], false))
}

fn parse_byond_color_str(raw: &str) -> Option<[u8; 4]> {
    parse_byond_color_str_with_default_alpha(raw, 255).map(|(rgba, _)| rgba)
}

fn parse_color_matrix(arr: &[Json]) -> [f32; 20] {
    let mut m = IDENTITY_COLOR_MATRIX;
    let f = |idx: usize| -> f32 { arr.get(idx).and_then(Json::as_f64).unwrap_or(0.0) as f32 };
    match arr.len() {
        1..=5 => {
            // BYOND color-string matrix shorthand: `list(r_row, g_row, b_row, [a_row or offset], [offset])`.
            // 4 RGB strings without explicit alpha (e.g. TianGuan13 `freon_color_matrix`) represent
            // a 3x3 RGB matrix + constant RGB offset row (row 4), preserving alpha row identity.
            let mut parsed: Vec<Option<([u8; 4], bool)>> = Vec::with_capacity(arr.len());
            let mut any_explicit_alpha = false;
            for item in arr {
                if let Some(s) = item.as_str() {
                    if let Some((rgba, has_alpha)) =
                        parse_byond_color_str_with_default_alpha(s, 0)
                    {
                        any_explicit_alpha |= has_alpha;
                        parsed.push(Some((rgba, has_alpha)));
                    } else {
                        parsed.push(None);
                    }
                } else {
                    parsed.push(None);
                }
            }
            let four_rgb_with_offset = arr.len() == 4 && !any_explicit_alpha;
            for (idx, row_opt) in parsed.into_iter().enumerate() {
                let Some((rgba, _)) = row_opt else {
                    continue;
                };
                let target_row = if four_rgb_with_offset && idx == 3 {
                    4
                } else {
                    idx
                };
                let base = target_row * 4;
                m[base] = f32::from(rgba[0]) / 255.0;
                m[base + 1] = f32::from(rgba[1]) / 255.0;
                m[base + 2] = f32::from(rgba[2]) / 255.0;
                m[base + 3] = f32::from(rgba[3]) / 255.0;
            }
        }
        20 => {
            for (i, slot) in m.iter_mut().enumerate() {
                *slot = f(i);
            }
        }
        16 => {
            for (i, slot) in m.iter_mut().take(16).enumerate() {
                *slot = f(i);
            }
        }
        12 => {
            // 4x3 (RGB 3x3 + RGB constant offset; alpha row stays identity [0,0,0,1])
            m[0] = f(0);
            m[1] = f(1);
            m[2] = f(2);
            m[4] = f(3);
            m[5] = f(4);
            m[6] = f(5);
            m[8] = f(6);
            m[9] = f(7);
            m[10] = f(8);
            m[16] = f(9);
            m[17] = f(10);
            m[18] = f(11);
        }
        9 => {
            // 3x3 RGB matrix; alpha row stays identity [0,0,0,1], offset stays 0.
            m[0] = f(0);
            m[1] = f(1);
            m[2] = f(2);
            m[4] = f(3);
            m[5] = f(4);
            m[6] = f(5);
            m[8] = f(6);
            m[9] = f(7);
            m[10] = f(8);
        }
        _ => {}
    }
    m
}

fn parse_filter_rgba_f32(val: Option<&Json>, default_rgba: [f32; 4]) -> [f32; 4] {
    let Some(v) = val else {
        return default_rgba;
    };
    if let Some(s) = v.as_str() {
        if let Some([r, g, b, a]) = parse_byond_color_str(s) {
            return [
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                f32::from(a) / 255.0,
            ];
        }
    } else if let Some(arr) = v.as_array() {
        let m = parse_color_matrix(arr);
        return [
            m[0].clamp(0.0, 1.0),
            m[5].clamp(0.0, 1.0),
            m[10].clamp(0.0, 1.0),
            m[15].clamp(0.0, 1.0),
        ];
    }
    default_rgba
}

fn parse_filter_color_matrix(val: Option<&Json>) -> [f32; 20] {
    let Some(v) = val else {
        return IDENTITY_COLOR_MATRIX;
    };
    if let Some(s) = v.as_str() {
        if let Some([r, g, b, a]) = parse_byond_color_str(s) {
            let mut m = [0.0f32; 20];
            m[0] = f32::from(r) / 255.0;
            m[5] = f32::from(g) / 255.0;
            m[10] = f32::from(b) / 255.0;
            m[15] = f32::from(a) / 255.0;
            return m;
        }
    } else if let Some(arr) = v.as_array() {
        return parse_color_matrix(arr);
    }
    IDENTITY_COLOR_MATRIX
}

/// Serialize a single DMRun JSON filter object (`{"type": "alpha", ...}`) into an
/// OpenDream `NetSerializer` `DreamFilter` payload matching `opendream_299.2.2.json`.
fn encode_dream_filter_json(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    missing: &mut HashSet<String>,
    dyn_cache: &mut DynamicIconCache,
    filter_val: &Json,
) -> Option<Vec<u8>> {
    let map = filter_val.as_object()?;
    let raw_type = map.get("type").and_then(Json::as_str)?.trim();
    let (type_name, filter_type) = match raw_type {
        "alpha" => ("OpenDreamShared.Dream.DreamFilterAlpha", "alpha"),
        "angular_blur" => ("OpenDreamShared.Dream.DreamFilterAngularBlur", "angular_blur"),
        "bloom" => ("OpenDreamShared.Dream.DreamFilterBloom", "bloom"),
        "blur" => ("OpenDreamShared.Dream.DreamFilterBlur", "blur"),
        "color" => ("OpenDreamShared.Dream.DreamFilterColor", "color"),
        "displace" => ("OpenDreamShared.Dream.DreamFilterDisplace", "displace"),
        "drop_shadow" => ("OpenDreamShared.Dream.DreamFilterDropShadow", "drop_shadow"),
        "greyscale" => ("OpenDreamShared.Dream.DreamFilterGreyscale", "greyscale"),
        "layer" => ("OpenDreamShared.Dream.DreamFilterLayer", "layer"),
        "motion_blur" => ("OpenDreamShared.Dream.DreamFilterMotionBlur", "motion_blur"),
        "outline" => ("OpenDreamShared.Dream.DreamFilterOutline", "outline"),
        "radial_blur" => ("OpenDreamShared.Dream.DreamFilterRadialBlur", "radial_blur"),
        "rays" => ("OpenDreamShared.Dream.DreamFilterRays", "rays"),
        "ripple" => ("OpenDreamShared.Dream.DreamFilterRipple", "ripple"),
        "wave" => ("OpenDreamShared.Dream.DreamFilterWave", "wave"),
        _ => return None,
    };

    let icon_id = map
        .get("icon")
        .and_then(Json::as_str)
        .and_then(|p| resolve_icon_resource(server, rsc_ctx, missing, dyn_cache, p))
        .unwrap_or(0);

    let schema = server.schema();
    let type_id = schema.type_id(type_name)?;
    let str_tid = schema.core.string;
    let filter_name = map
        .get("name")
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty());

    let mut w = NetSerWriter::new(server.mapped_strings());
    w.write_varuint32(type_id);
    // Base `DreamFilter` fields in exact schema order: FilterName, FilterType, Used
    w.write_mapped_string_field(filter_name, str_tid);
    w.write_mapped_string_field(Some(filter_type), str_tid);
    w.write_bool(false);

    match filter_type {
        "alpha" => {
            // Flags (i16), Icon (i32), RenderSource (string), X (f32), Y (f32)
            let flags = json_num_i32(map.get("flags"))
                .unwrap_or(0)
                .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            let rs = map.get("render_source").and_then(Json::as_str).unwrap_or("");
            let x = json_num_f32(map.get("x")).unwrap_or(0.0);
            let y = json_num_f32(map.get("y")).unwrap_or(0.0);
            w.write_i16(flags);
            w.write_i32(icon_id);
            w.write_mapped_string_field(Some(rs), str_tid);
            w.write_f32(x);
            w.write_f32(y);
        }
        "angular_blur" => {
            // Size, X, Y
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(1.0));
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(0.0));
        }
        "bloom" => {
            // Alpha, Offset, Size, Threshold (Color)
            let threshold = parse_filter_rgba_f32(map.get("threshold"), [0.0, 0.0, 0.0, 1.0]);
            w.write_f32(json_num_f32(map.get("alpha")).unwrap_or(255.0));
            w.write_f32(json_num_f32(map.get("offset")).unwrap_or(1.0));
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(1.0));
            w.write_color_rgba_f32(threshold[0], threshold[1], threshold[2], threshold[3]);
        }
        "blur" => {
            // Size
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(1.0));
        }
        "color" => {
            // Color (ColorMatrix: 20 f32s inline), Space (f32)
            let cm = parse_filter_color_matrix(map.get("color"));
            for v in cm {
                w.write_f32(v);
            }
            w.write_f32(json_num_f32(map.get("space")).unwrap_or(0.0));
        }
        "displace" => {
            // Icon (i32), RenderSource (string), Size, X, Y
            let rs = map.get("render_source").and_then(Json::as_str).unwrap_or("");
            w.write_i32(icon_id);
            w.write_mapped_string_field(Some(rs), str_tid);
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(1.0));
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(0.0));
        }
        "drop_shadow" => {
            // Color (Color), Offset, Size, X, Y
            let col = parse_filter_rgba_f32(map.get("color"), [0.0, 0.0, 0.0, 128.0 / 255.0]);
            w.write_color_rgba_f32(col[0], col[1], col[2], col[3]);
            w.write_f32(json_num_f32(map.get("offset")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(1.0));
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(1.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(-1.0));
        }
        "greyscale" => {}
        "layer" => {
            // BlendMode, Color, Flags, Icon, RenderSource, Transform (Matrix3x2), X, Y
            let col = parse_filter_rgba_f32(map.get("color"), [0.0, 0.0, 0.0, 128.0 / 255.0]);
            let rs = map.get("render_source").and_then(Json::as_str).unwrap_or("");
            let mat = map
                .get("transform")
                .and_then(Json::as_array)
                .filter(|a| a.len() == 6)
                .map(|a| {
                    // BYOND 6-element affine [a, b, c, d, e, f] -> OpenDream Matrix3x2(A, D, B, E, C, F).
                    let tf = |i: usize| json_num_f32(a.get(i)).unwrap_or(0.0);
                    [tf(0), tf(3), tf(1), tf(4), tf(2), tf(5)]
                })
                .unwrap_or(IDENTITY_TRANSFORM);
            w.write_f32(json_num_f32(map.get("blend_mode")).unwrap_or(0.0));
            w.write_color_rgba_f32(col[0], col[1], col[2], col[3]);
            w.write_f32(json_num_f32(map.get("flags")).unwrap_or(0.0));
            w.write_i32(icon_id);
            w.write_mapped_string_field(Some(rs), str_tid);
            w.write_matrix3x2(mat);
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(0.0));
        }
        "motion_blur" => {
            // X, Y
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(0.0));
        }
        "outline" => {
            // Color, Flags, Size
            let col = parse_filter_rgba_f32(map.get("color"), [0.0, 0.0, 0.0, 1.0]);
            w.write_color_rgba_f32(col[0], col[1], col[2], col[3]);
            w.write_f32(json_num_f32(map.get("flags")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(1.0));
        }
        "radial_blur" => {
            // Size, X, Y
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(0.01));
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(0.0));
        }
        "rays" => {
            // Color, Density, Factor, Flags, Offset, Size, Threshold, X, Y
            let col = parse_filter_rgba_f32(map.get("color"), [1.0, 1.0, 1.0, 1.0]);
            w.write_color_rgba_f32(col[0], col[1], col[2], col[3]);
            w.write_f32(json_num_f32(map.get("density")).unwrap_or(10.0));
            w.write_f32(json_num_f32(map.get("factor")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("flags")).unwrap_or(3.0));
            w.write_f32(json_num_f32(map.get("offset")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(16.0));
            w.write_f32(json_num_f32(map.get("threshold")).unwrap_or(0.5));
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(0.0));
        }
        "ripple" => {
            // Falloff, Flags, Radius, Repeat, Size, X, Y
            w.write_f32(json_num_f32(map.get("falloff")).unwrap_or(1.0));
            w.write_f32(json_num_f32(map.get("flags")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("radius")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("repeat")).unwrap_or(2.0));
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(1.0));
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(0.0));
        }
        "wave" => {
            // Flags, Offset, Size, X, Y
            w.write_f32(json_num_f32(map.get("flags")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("offset")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("size")).unwrap_or(1.0));
            w.write_f32(json_num_f32(map.get("x")).unwrap_or(0.0));
            w.write_f32(json_num_f32(map.get("y")).unwrap_or(0.0));
        }
        _ => return None,
    }

    Some(w.into_bytes())
}

/// Transparent, non-clickable placeholder appearance with a guaranteed non-zero
/// interned ID (`alpha = 0, mouse_opacity = 0`), placed under the eye when no
/// real turf exists at `(eye_tile_x, eye_tile_y)` so `OpenDreamClient`'s
/// `DreamViewOverlay.DrawAll` (`_mapSystem.TryFindGridAt(eyeCoords)`) always
/// succeeds and renders `client.screen` HUD (lobby, empty space, 0-turf worlds).
fn empty_grid_placeholder_appearance() -> DreamAppearance {
    DreamAppearance {
        alpha: 0,
        mouse_opacity: 0,
        ..DreamAppearance::default()
    }
}

/// `OpenDreamShared.Dream.AtomMouseEvents` bitflags.
#[allow(dead_code)]
mod atom_mouse_events {
    pub const DOWN: u8 = 1 << 0;
    pub const UP: u8 = 1 << 1;
    pub const DRAG: u8 = 1 << 2;
    pub const ENTER: u8 = 1 << 3;
    pub const EXIT: u8 = 1 << 4;
    pub const MOVE: u8 = 1 << 5;
    pub const WHEEL: u8 = 1 << 6;
    pub const HOVER: u8 = ENTER | EXIT;
}

/// BYOND `/sound.status` bitflags.
mod byond_sound_status {
    pub const MUTE: i32 = 1;
    pub const PAUSED: i32 = 2;
    pub const UPDATE: i32 = 16;
}

#[cfg(test)]
thread_local! {
    static TEST_CONVERT_APPEARANCE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TEST_UID_APPEARANCE_CACHE_HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TEST_PARSE_PARTICLES_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TEST_BROWSE_HASH_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TEST_RSC_CACHE_LOCKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TEST_DISK_ICON_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn reset_convert_appearance_calls() {
    TEST_CONVERT_APPEARANCE_CALLS.with(|c| c.set(0));
}

#[cfg(test)]
fn get_convert_appearance_calls() -> usize {
    TEST_CONVERT_APPEARANCE_CALLS.with(|c| c.get())
}

#[cfg(test)]
fn reset_uid_appearance_cache_hits() {
    TEST_UID_APPEARANCE_CACHE_HITS.with(|c| c.set(0));
}

#[cfg(test)]
fn get_uid_appearance_cache_hits() -> usize {
    TEST_UID_APPEARANCE_CACHE_HITS.with(|c| c.get())
}

#[cfg(test)]
fn reset_parse_particles_calls() {
    TEST_PARSE_PARTICLES_CALLS.with(|c| c.set(0));
}

#[cfg(test)]
fn get_parse_particles_calls() -> usize {
    TEST_PARSE_PARTICLES_CALLS.with(|c| c.get())
}

#[cfg(test)]
fn reset_browse_hash_calls() {
    TEST_BROWSE_HASH_CALLS.with(|c| c.set(0));
}

#[cfg(test)]
fn get_browse_hash_calls() -> usize {
    TEST_BROWSE_HASH_CALLS.with(|c| c.get())
}

#[cfg(test)]
fn reset_dyn_icon_io_counters() {
    TEST_RSC_CACHE_LOCKS.with(|c| c.set(0));
    TEST_DISK_ICON_READS.with(|c| c.set(0));
}

#[cfg(test)]
fn get_dyn_icon_io_counters() -> (usize, usize) {
    (
        TEST_RSC_CACHE_LOCKS.with(|c| c.get()),
        TEST_DISK_ICON_READS.with(|c| c.get()),
    )
}

/// Downscale an oversized PNG `browse_rsc` asset (e.g. a 31 MiB 10,000x5,588 lobby banner)
/// into a crisp `<= max_w x max_h` PNG that fits safely within RobustToolbox's 16 MiB Lidgren
/// fragmented message limit.
fn downscale_oversized_browse_png(
    raw: &[u8],
    max_w: usize,
    max_h: usize,
) -> Option<(Vec<u8>, (usize, usize), (usize, usize))> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if raw.len() < PNG_SIG.len() || &raw[..8] != PNG_SIG {
        return None;
    }
    let decoded = lodepng::decode32(raw).ok()?;
    let src_w = decoded.width;
    let src_h = decoded.height;
    if src_w == 0 || src_h == 0 || decoded.buffer.len() < src_w * src_h {
        return None;
    }

    let (dst_w, dst_h) = if src_w > max_w || src_h > max_h {
        let scale_w = max_w as f64 / src_w as f64;
        let scale_h = max_h as f64 / src_h as f64;
        let scale = scale_w.min(scale_h);
        (
            ((src_w as f64 * scale).round() as usize).clamp(1, max_w),
            ((src_h as f64 * scale).round() as usize).clamp(1, max_h),
        )
    } else {
        (src_w, src_h)
    };

    let mut downsampled = Vec::with_capacity(dst_w * dst_h);
    let mut all_opaque = true;
    for dy in 0..dst_h {
        let sy0 = (dy * src_h) / dst_h;
        let sy1 = (((dy + 1) * src_h) / dst_h).max(sy0 + 1).min(src_h);
        for dx in 0..dst_w {
            let sx0 = (dx * src_w) / dst_w;
            let sx1 = (((dx + 1) * src_w) / dst_w).max(sx0 + 1).min(src_w);
            let mut r_acc: u64 = 0;
            let mut g_acc: u64 = 0;
            let mut b_acc: u64 = 0;
            let mut a_acc: u64 = 0;
            let mut count: u64 = 0;
            for sy in sy0..sy1 {
                let row_off = sy * src_w;
                for sx in sx0..sx1 {
                    let px = decoded.buffer[row_off + sx];
                    r_acc += u64::from(px.r);
                    g_acc += u64::from(px.g);
                    b_acc += u64::from(px.b);
                    a_acc += u64::from(px.a);
                    count += 1;
                }
            }
            let r = (r_acc / count) as u8;
            let g = (g_acc / count) as u8;
            let b = (b_acc / count) as u8;
            let a = (a_acc / count) as u8;
            if a != 255 {
                all_opaque = false;
            }
            downsampled.push(lodepng::RGBA::new(r, g, b, a));
        }
    }

    let encoded = if all_opaque {
        let rgb: Vec<lodepng::RGB<u8>> = downsampled
            .iter()
            .map(|p| lodepng::RGB::new(p.r, p.g, p.b))
            .collect();
        lodepng::encode24(&rgb, dst_w, dst_h).ok()?
    } else {
        lodepng::encode32(&downsampled, dst_w, dst_h).ok()?
    };

    if encoded.len() >= raw.len() {
        return None;
    }
    Some((encoded, (src_w, src_h), (dst_w, dst_h)))
}

fn send_deduped_browse_resource(
    server: &mut Ss14Server,
    peer_id: PeerId,
    filename: String,
    data: Arc<[u8]>,
    browse_cache: &mut BrowseRscCache,
) -> Result<bool> {
    if data.len() > OVERSIZED_BROWSE_PNG_THRESHOLD_BYTES {
        let raw_hash = blake2b_256_bytes(&data);
        if let Some(entry) = browse_cache.get(&filename) {
            if entry.raw_source == Some((data.len(), raw_hash)) {
                return server.queue_browse_resource_shared(
                    peer_id,
                    filename,
                    Arc::clone(&entry.wire_data),
                    entry.wire_hash,
                );
            }
        }
        if let Some((optimized, (sw, sh), (dw, dh))) = downscale_oversized_browse_png(
            &data,
            OVERSIZED_BROWSE_PNG_MAX_WIDTH,
            OVERSIZED_BROWSE_PNG_MAX_HEIGHT,
        ) {
            eprintln!(
                "[ss14] downscaled oversized browse_rsc PNG \"{filename}\" ({sw}x{sh}, {:.2} MiB -> {dw}x{dh}, {:.2} MiB)",
                data.len() as f64 / (1024.0 * 1024.0),
                optimized.len() as f64 / (1024.0 * 1024.0),
            );
            let wire_hash = blake2b_256_bytes(&optimized);
            let wire_data: Arc<[u8]> = Arc::from(optimized);
            if browse_cache.len() >= MAX_BROWSE_RSC_CACHE_ENTRIES {
                browse_cache.clear();
            }
            browse_cache.insert(
                filename.clone(),
                BrowseRscCacheEntry {
                    wire_data: Arc::clone(&wire_data),
                    wire_hash,
                    raw_source: Some((data.len(), raw_hash)),
                },
            );
            return server.queue_browse_resource_shared(peer_id, filename, wire_data, wire_hash);
        }
    }

    let (shared_data, hash) = if let Some(entry) = browse_cache.get(&filename) {
        if entry.raw_source.is_none()
            && (Arc::ptr_eq(&entry.wire_data, &data) || entry.wire_data.as_ref() == data.as_ref())
        {
            (Arc::clone(&entry.wire_data), entry.wire_hash)
        } else {
            #[cfg(test)]
            TEST_BROWSE_HASH_CALLS.with(|c| c.set(c.get().saturating_add(1)));
            let hash = blake2b_256_bytes(&data);
            browse_cache.insert(
                filename.clone(),
                BrowseRscCacheEntry {
                    wire_data: Arc::clone(&data),
                    wire_hash: hash,
                    raw_source: None,
                },
            );
            (data, hash)
        }
    } else {
        #[cfg(test)]
        TEST_BROWSE_HASH_CALLS.with(|c| c.set(c.get().saturating_add(1)));
        let hash = blake2b_256_bytes(&data);
        if browse_cache.len() >= MAX_BROWSE_RSC_CACHE_ENTRIES {
            browse_cache.clear();
        }
        browse_cache.insert(
            filename.clone(),
            BrowseRscCacheEntry {
                wire_data: Arc::clone(&data),
                wire_hash: hash,
                raw_source: None,
            },
        );
        (data, hash)
    };
    server.queue_browse_resource_shared(peer_id, filename, shared_data, hash)
}

/// Clickable `vis_contents` child entity spawned in nullspace for an `"o"`/`"u"` layer
/// carrying `"vi": child_dm_id`.
#[derive(Clone, Debug)]
struct VisChildEntry {
    key: SceneEntityKey,
    net_entity: i32,
    app_id: u32,
    name: String,
    particles: Option<ParticleData>,
}

/// Allocates/reuses nullspace `NetEntity` IDs for clickable `"vi"` `vis_contents` children
/// belonging to a single parent row during `convert_appearance_json`.
struct VisChildCollector<'a> {
    owner_id: u32,
    owner_is_screen: bool,
    entity_key_to_net: &'a mut HashMap<SceneEntityKey, i32>,
    net_entity_to_obj: &'a mut HashMap<i32, u32>,
    next_net_entity: &'a mut i32,
    ordinals: HashMap<u32, u16>,
    entries: Vec<VisChildEntry>,
}

impl<'a> VisChildCollector<'a> {
    fn alloc_vis_child(
        &mut self,
        child_dm_id: u32,
        app_id: u32,
        name: String,
        particles: Option<ParticleData>,
    ) -> i32 {
        let ord = self.ordinals.entry(child_dm_id).or_insert(0);
        let ordinal = *ord;
        *ord = ord.saturating_add(1);
        let key = SceneEntityKey::VisChild {
            owner_id: self.owner_id,
            child_dm_id,
            ordinal,
            is_screen: self.owner_is_screen,
        };
        let net_entity = if let Some(&existing) = self.entity_key_to_net.get(&key) {
            self.net_entity_to_obj.insert(existing, child_dm_id);
            existing
        } else {
            let id = *self.next_net_entity;
            *self.next_net_entity = self
                .next_net_entity
                .saturating_add(1)
                .max(FIRST_DYNAMIC_NET_ENTITY);
            self.entity_key_to_net.insert(key, id);
            self.net_entity_to_obj.insert(id, child_dm_id);
            id
        };
        self.entries.push(VisChildEntry {
            key,
            net_entity,
            app_id,
            name,
            particles,
        });
        net_entity
    }
}

/// Fast-check whether a DMRun appearance JSON tree contains clickable `"vi"` children,
/// animations (`"an"`), particles (`"particles"`), or dynamic icon paths that must bypass
/// the cross-peer static appearance reuse cache.
fn appearance_json_is_static_cacheable(obj: &Json, depth: u8) -> bool {
    let Some(map) = obj.as_object() else {
        return true;
    };
    if depth == 0 && (map.contains_key("an") || map.contains_key("particles")) {
        return false;
    }
    if depth > 0 && (map.contains_key("vi") || map.contains_key("particles")) {
        return false;
    }
    if let Some(icon_path) = map.get("i").and_then(Json::as_str) {
        let norm = normalize_dm_asset_path(icon_path);
        if is_dynamic_resource_path(&norm) {
            return false;
        }
    }
    if let Some(filters) = map
        .get("filters")
        .or_else(|| map.get("flt"))
        .and_then(Json::as_array)
    {
        for flt in filters {
            if let Some(icon_path) = flt.get("icon").and_then(Json::as_str) {
                let norm = normalize_dm_asset_path(icon_path);
                if is_dynamic_resource_path(&norm) {
                    return false;
                }
            }
        }
    }
    if depth < 4 {
        for key in ["o", "u", "vc"] {
            if let Some(arr) = map.get(key).and_then(Json::as_array) {
                for child in arr {
                    if !appearance_json_is_static_cacheable(child, depth + 1) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// Zero-alloc scanner for top-level `"step":[sx,sy]` in a DMRun appearance JSON object.
/// Scans only brace depth 1 (respecting string escapes) so nested overlay/underlay `"step"`
/// fields are never mistaken for the root atom's step offset.
fn parse_top_level_step_xy_fast(raw: &str) -> Option<(f32, f32)> {
    let bytes = raw.as_bytes();
    if bytes.first() != Some(&b'{') {
        return None;
    }
    let mut i = 1usize;
    let mut depth = 1i32;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => {
                if depth == 1 && bytes[i..].starts_with(b"\"step\":") {
                    let mut j = i + 7;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if bytes.get(j) != Some(&b'[') {
                        return None;
                    }
                    j += 1;
                    let end = bytes[j..].iter().position(|&c| c == b']')? + j;
                    let inner = &raw[j..end];
                    let (xs, ys) = inner.split_once(',')?;
                    let sx = xs.trim().parse::<f32>().ok()?;
                    let sy = ys.trim().parse::<f32>().ok()?;
                    if sx.is_finite() && sy.is_finite() {
                        return Some((sx, sy));
                    }
                    return None;
                }
                in_str = true;
                i += 1;
            }
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                if depth <= 0 {
                    break;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    Some((0.0, 0.0))
}

/// Pre-package a serialized DMRun appearance JSON slice once on a Phase 2 worker WITHOUT
/// retaining a `serde_json::Value` DOM tree inside `CachedAppearance` (preventing Phase 3
/// drop spikes and RSS bloat). `dmrun-ss14` hits `uid_entries`, `raw_entries`, or its
/// per-tick `tick_parsed_json` cache in O(1), avoiding repeated JSON parsing across peers.
pub(crate) fn build_ss14_app_data(uid: u64, raw: &str) -> Option<Ss14AppData> {
    if raw.is_empty() {
        return None;
    }
    let mut raw_hash = FNV1A_OFFSET_BASIS;
    fnv_write_bytes(&mut raw_hash, raw.as_bytes());
    let has_step_key = raw.contains("\"step\":");
    let has_img_key = raw.contains("\"img\":");
    let (step_xy, has_img_flag, img_json_loc) = if !has_img_key {
        let step_xy = if has_step_key {
            match parse_top_level_step_xy_fast(raw) {
                Some(xy) => xy,
                None => {
                    let json = serde_json::from_str::<Json>(raw).ok()?;
                    extract_step_xy(&json)
                }
            }
        } else {
            (0.0, 0.0)
        };
        (step_xy, false, None)
    } else {
        let json = serde_json::from_str::<Json>(raw).ok()?;
        let step_xy = if has_step_key {
            extract_step_xy(&json)
        } else {
            (0.0, 0.0)
        };
        let has_img_flag = json_truthy(json.get("img"));
        let img_json_loc = if has_img_flag {
            json.get("loc")
                .and_then(Json::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n != 0)
        } else {
            None
        };
        (step_xy, has_img_flag, img_json_loc)
    };
    Some(Ss14AppData {
        uid,
        raw_json: Arc::from(raw),
        raw_hash,
        step_xy,
        has_img_flag,
        img_json_loc,
    })
}

pub(crate) fn build_ss14_app_data_from_value(uid: u64, json: Json) -> Ss14AppData {
    let step_xy = extract_step_xy(&json);
    let has_img_flag = json_truthy(json.get("img"));
    let img_json_loc = if has_img_flag {
        json.get("loc")
            .and_then(Json::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n != 0)
    } else {
        None
    };
    let raw = json.to_string();
    let mut raw_hash = FNV1A_OFFSET_BASIS;
    fnv_write_bytes(&mut raw_hash, raw.as_bytes());
    Ss14AppData {
        uid,
        raw_json: Arc::from(raw),
        raw_hash,
        step_xy,
        has_img_flag,
        img_json_loc,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SharedAppearanceCacheEntry {
    name: String,
    glide_bits: u32,
    flags: u8,
    image_loc_plane: Option<i32>,
    image_mouse: Option<u8>,
    icon_size: (i32, i32),
    app_json: Json,
    app_id: u32,
    held_ids: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct UidAppearanceCacheEntry {
    app_uid: u64,
    name: String,
    glide_bits: u32,
    flags: u8,
    image_loc_plane: Option<i32>,
    image_mouse: Option<u8>,
    icon_size: (i32, i32),
    app_id: u32,
    held_ids: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RawAppearanceCacheEntry {
    name: String,
    glide_bits: u32,
    flags: u8,
    image_loc_plane: Option<i32>,
    image_mouse: Option<u8>,
    icon_size: (i32, i32),
    raw_json: Arc<str>,
    app_id: u32,
    held_ids: Vec<u32>,
}

/// Bounded cross-peer static appearance conversion cache.
/// Holds ZERO appearance refcounts of its own; on lookup, acquires every held ID via
/// `server.acquire_appearance(id)` (rolling back & evicting if any ID was GC-swept) so
/// 50–100 peers viewing shared turfs/mobs convert each appearance ONCE with zero refcount leaks.
///
/// Maintains O(1) `uid_entries` (keyed by `CachedAppearance::uid`) and `raw_entries`
/// (keyed by raw appearance JSON bytes `Arc<str>`) so structured `WsPayload::Ss14View`
/// hits never parse JSON or compare `serde_json::Value` trees.
#[derive(Default)]
struct SharedAppearanceCache {
    entries: HashMap<u64, SharedAppearanceCacheEntry>,
    uid_entries: HashMap<u64, UidAppearanceCacheEntry>,
    raw_entries: HashMap<u64, RawAppearanceCacheEntry>,
    /// Short-lived per-tick parsed JSON cache (cleared every 50 ms tick on `dmrun-ss14`)
    /// so non-static mobs (with `"vi"` `vis_contents` or `animate()`) seen by 25+ peers
    /// in the same tick are parsed ONCE without retaining DOM trees in `CachedAppearance`.
    tick_parsed: HashMap<u64, (Arc<Json>, bool)>,
}

const MAX_TICK_PARSED_JSON_ENTRIES: usize = 512;

impl SharedAppearanceCache {
    #[inline]
    fn clear_tick_parsed(&mut self) {
        if !self.tick_parsed.is_empty() {
            self.tick_parsed.clear();
        }
    }

    fn get_or_parse_tick_json(&mut self, uid: u64, raw_json: &str) -> (Arc<Json>, bool) {
        if let Some((json, cacheable)) = self.tick_parsed.get(&uid) {
            return (Arc::clone(json), *cacheable);
        }
        let parsed = Arc::new(serde_json::from_str::<Json>(raw_json).unwrap_or(Json::Null));
        let cacheable = appearance_json_is_static_cacheable(&parsed, 0);
        if self.tick_parsed.len() >= MAX_TICK_PARSED_JSON_ENTRIES {
            self.tick_parsed.clear();
        }
        self.tick_parsed.insert(uid, (Arc::clone(&parsed), cacheable));
        (parsed, cacheable)
    }
    #[inline]
    fn hash_common_fields(
        h: &mut u64,
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
    ) {
        fnv_write_bytes(h, &(name.len() as u64).to_le_bytes());
        fnv_write_bytes(h, name.as_bytes());
        fnv_write_bytes(h, &glide_bits.to_le_bytes());
        fnv_write_bytes(h, &[flags]);
        match image_loc_plane {
            Some(p) => {
                fnv_write_bytes(h, &[1]);
                fnv_write_bytes(h, &p.to_le_bytes());
            }
            None => fnv_write_bytes(h, &[0]),
        }
        match image_mouse {
            Some(m) => fnv_write_bytes(h, &[1, m]),
            None => fnv_write_bytes(h, &[0]),
        }
        fnv_write_bytes(h, &icon_size.0.to_le_bytes());
        fnv_write_bytes(h, &icon_size.1.to_le_bytes());
    }

    #[inline]
    fn compute_key_hash_with_app_hash(
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
        app_json_hash: u64,
    ) -> u64 {
        let mut h = FNV1A_OFFSET_BASIS;
        Self::hash_common_fields(
            &mut h,
            name,
            glide_bits,
            flags,
            image_loc_plane,
            image_mouse,
            icon_size,
        );
        fnv_write_bytes(&mut h, &app_json_hash.to_le_bytes());
        h
    }

    fn compute_key_hash(
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
        app_json: &Json,
    ) -> u64 {
        Self::compute_key_hash_with_app_hash(
            name,
            glide_bits,
            flags,
            image_loc_plane,
            image_mouse,
            icon_size,
            hash_json_value_deterministic(app_json),
        )
    }

    #[inline]
    fn compute_uid_key_hash(
        app_uid: u64,
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
    ) -> u64 {
        let mut h = FNV1A_OFFSET_BASIS;
        fnv_write_bytes(&mut h, &app_uid.to_le_bytes());
        Self::hash_common_fields(
            &mut h,
            name,
            glide_bits,
            flags,
            image_loc_plane,
            image_mouse,
            icon_size,
        );
        h
    }

    #[allow(clippy::too_many_arguments)]
    fn try_acquire_by_uid(
        &mut self,
        server: &mut Ss14Server,
        app_uid: u64,
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
    ) -> Option<(u32, Vec<u32>)> {
        let key_hash = Self::compute_uid_key_hash(
            app_uid,
            name,
            glide_bits,
            flags,
            image_loc_plane,
            image_mouse,
            icon_size,
        );
        let hit_ids = {
            let entry = self.uid_entries.get(&key_hash)?;
            if entry.app_uid != app_uid
                || entry.name != name
                || entry.glide_bits != glide_bits
                || entry.flags != flags
                || entry.image_loc_plane != image_loc_plane
                || entry.image_mouse != image_mouse
                || entry.icon_size != icon_size
            {
                return None;
            }
            (entry.app_id, entry.held_ids.clone())
        };
        let (app_id, held_ids) = hit_ids;
        let mut acquired = 0usize;
        for &id in &held_ids {
            if server.acquire_appearance(id) {
                acquired += 1;
            } else {
                for &prev in &held_ids[..acquired] {
                    server.release_appearance(prev);
                }
                self.uid_entries.remove(&key_hash);
                return None;
            }
        }
        #[cfg(test)]
        TEST_UID_APPEARANCE_CACHE_HITS.with(|c| c.set(c.get().saturating_add(1)));
        Some((app_id, held_ids))
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_uid(
        &mut self,
        app_uid: u64,
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
        app_id: u32,
        held_ids: &[u32],
    ) {
        let key_hash = Self::compute_uid_key_hash(
            app_uid,
            name,
            glide_bits,
            flags,
            image_loc_plane,
            image_mouse,
            icon_size,
        );
        if self.uid_entries.len() >= MAX_SHARED_APPEARANCE_CACHE_ENTRIES
            && !self.uid_entries.contains_key(&key_hash)
        {
            self.uid_entries.clear();
        }
        self.uid_entries.insert(
            key_hash,
            UidAppearanceCacheEntry {
                app_uid,
                name: name.to_string(),
                glide_bits,
                flags,
                image_loc_plane,
                image_mouse,
                icon_size,
                app_id,
                held_ids: held_ids.to_vec(),
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn try_acquire_by_raw(
        &mut self,
        server: &mut Ss14Server,
        raw_hash: u64,
        raw_json: &str,
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
    ) -> Option<(u32, Vec<u32>)> {
        let key_hash = Self::compute_key_hash_with_app_hash(
            name,
            glide_bits,
            flags,
            image_loc_plane,
            image_mouse,
            icon_size,
            raw_hash,
        );
        let hit_ids = {
            let entry = self.raw_entries.get(&key_hash)?;
            if entry.name != name
                || entry.glide_bits != glide_bits
                || entry.flags != flags
                || entry.image_loc_plane != image_loc_plane
                || entry.image_mouse != image_mouse
                || entry.icon_size != icon_size
                || &*entry.raw_json != raw_json
            {
                return None;
            }
            (entry.app_id, entry.held_ids.clone())
        };
        let (app_id, held_ids) = hit_ids;
        let mut acquired = 0usize;
        for &id in &held_ids {
            if server.acquire_appearance(id) {
                acquired += 1;
            } else {
                for &prev in &held_ids[..acquired] {
                    server.release_appearance(prev);
                }
                self.raw_entries.remove(&key_hash);
                return None;
            }
        }
        Some((app_id, held_ids))
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_raw(
        &mut self,
        raw_hash: u64,
        raw_json: &Arc<str>,
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
        app_id: u32,
        held_ids: &[u32],
    ) {
        let key_hash = Self::compute_key_hash_with_app_hash(
            name,
            glide_bits,
            flags,
            image_loc_plane,
            image_mouse,
            icon_size,
            raw_hash,
        );
        if self.raw_entries.len() >= MAX_SHARED_APPEARANCE_CACHE_ENTRIES
            && !self.raw_entries.contains_key(&key_hash)
        {
            self.raw_entries.clear();
        }
        self.raw_entries.insert(
            key_hash,
            RawAppearanceCacheEntry {
                name: name.to_string(),
                glide_bits,
                flags,
                image_loc_plane,
                image_mouse,
                icon_size,
                raw_json: Arc::clone(raw_json),
                app_id,
                held_ids: held_ids.to_vec(),
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn try_acquire(
        &mut self,
        server: &mut Ss14Server,
        key_hash: u64,
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
        app_json: &Json,
    ) -> Option<(u32, Vec<u32>)> {
        let hit_ids = {
            let entry = self.entries.get(&key_hash)?;
            if entry.name != name
                || entry.glide_bits != glide_bits
                || entry.flags != flags
                || entry.image_loc_plane != image_loc_plane
                || entry.image_mouse != image_mouse
                || entry.icon_size != icon_size
                || &entry.app_json != app_json
            {
                return None;
            }
            (entry.app_id, entry.held_ids.clone())
        };
        let (app_id, held_ids) = hit_ids;
        let mut acquired = 0usize;
        for &id in &held_ids {
            if server.acquire_appearance(id) {
                acquired += 1;
            } else {
                for &prev in &held_ids[..acquired] {
                    server.release_appearance(prev);
                }
                self.entries.remove(&key_hash);
                return None;
            }
        }
        Some((app_id, held_ids))
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        &mut self,
        key_hash: u64,
        name: &str,
        glide_bits: u32,
        flags: u8,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        icon_size: (i32, i32),
        app_json: &Json,
        app_id: u32,
        held_ids: &[u32],
    ) {
        if self.entries.len() >= MAX_SHARED_APPEARANCE_CACHE_ENTRIES
            && !self.entries.contains_key(&key_hash)
        {
            self.entries.clear();
        }
        self.entries.insert(
            key_hash,
            SharedAppearanceCacheEntry {
                name: name.to_string(),
                glide_bits,
                flags,
                image_loc_plane,
                image_mouse,
                icon_size,
                app_json: app_json.clone(),
                app_id,
                held_ids: held_ids.to_vec(),
            },
        );
    }
}

/// Rewrite DMRun's inline icon HTML tags (`<img class="icon dmrun-inline-icon" src="/rsc/..." alt="">`)
/// inside `maptext` into OpenDream client resource tags (`<img rsc="{res_id}">`) so the SS14 client
/// can resolve and draw crisp inline keybind/hint icons alongside maptext.
fn rewrite_ss14_inline_icons<'a>(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    missing: &mut HashSet<String>,
    dyn_cache: &mut DynamicIconCache,
    text: &'a str,
) -> std::borrow::Cow<'a, str> {
    const MAX_INLINE_ICONS: usize = 64;
    use crate::icons::{INLINE_ICON_HEAD, INLINE_ICON_TAIL};

    if !text.contains(INLINE_ICON_HEAD) {
        return std::borrow::Cow::Borrowed(text);
    }

    let mut parts = text.split(INLINE_ICON_HEAD);
    let start = parts.next().unwrap_or_default();
    let mut out = String::with_capacity(text.len());
    out.push_str(start);

    let mut seen: HashMap<&str, Option<i32>> = HashMap::new();
    let mut icons = 0usize;
    for part in parts {
        let Some((path, rest)) = part.split_once(INLINE_ICON_TAIL) else {
            out.push_str(INLINE_ICON_HEAD);
            out.push_str(part);
            continue;
        };

        if icons < MAX_INLINE_ICONS {
            icons += 1;
            let resolved = *seen
                .entry(path)
                .or_insert_with(|| resolve_icon_resource(server, rsc_ctx, missing, dyn_cache, path));
            if let Some(res_id) = resolved.filter(|&id| id > 0) {
                use std::fmt::Write as _;
                let _ = write!(out, "<img rsc=\"{res_id}\">");
            } else {
                out.push_str(INLINE_ICON_HEAD);
                out.push_str(path);
                out.push_str(INLINE_ICON_TAIL);
            }
        } else {
            out.push_str(INLINE_ICON_HEAD);
            out.push_str(path);
            out.push_str(INLINE_ICON_TAIL);
        }
        out.push_str(rest);
    }

    std::borrow::Cow::Owned(out)
}

/// Recursively convert a DMRun JSON appearance object into an OpenDream [`DreamAppearance`],
/// interning nested overlays and underlays first and recording all interned IDs in `held`.
#[allow(clippy::too_many_arguments)]
fn convert_appearance_json(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    verb_catalog: &WorldVerbCatalog,
    missing: &mut HashSet<String>,
    dyn_cache: &mut DynamicIconCache,
    held: &mut Vec<u32>,
    mut vis_collector: Option<&mut VisChildCollector<'_>>,
    name: &str,
    obj: &Json,
    glide_20hz: f32,
    icon_size: (i32, i32),
    is_screen: bool,
    is_image: bool,
    image_mouse: Option<u8>,
    depth: u8,
) -> DreamAppearance {
    #[cfg(test)]
    TEST_CONVERT_APPEARANCE_CALLS.with(|c| c.set(c.get().saturating_add(1)));

    let mut app = DreamAppearance {
        name: name.to_string(),
        glide_size: if glide_20hz > 0.0 { glide_20hz } else { 0.0 },
        // `appearance.rs` omits `"p"` when `plane == 0.0` at `depth == 0` for non-images,
        // while `client.images` and child layers (`depth > 0`) default to `FLOAT_PLANE`
        // (`-32767`) so `image_loc_plane` (`arr[11]`) or parent plane inheritance applies.
        plane: if depth == 0 && !is_image { 0 } else { -32767 },
        ..DreamAppearance::default()
    };
    let Some(map) = obj.as_object() else {
        return app;
    };

    if let Some(icon_path) = map.get("i").and_then(Json::as_str) {
        app.icon = resolve_icon_resource(server, rsc_ctx, missing, dyn_cache, icon_path);
    }
    if let Some(state) = map.get("s").and_then(Json::as_str) {
        app.icon_state = Some(state.to_string());
    }
    if let Some(dir) = json_num_u8(map.get("d")) {
        app.direction = dir;
        if depth > 0 {
            // DMRun only emits `"d"` on child layers when the child has an explicit
            // direction (rather than inheriting the parent's direction).
            app.inherits_direction = false;
        }
    }
    if let Some(mo) = json_num_u8(map.get("m")) {
        app.mouse_opacity = mo.min(2);
    } else if depth == 0 && is_image {
        if let Some(mo) = image_mouse {
            app.mouse_opacity = mo.min(2);
        }
    }
    if let Some(dp) = json_num_i32(map.get("dp")) {
        app.mouse_drag_pointer = dp;
    }
    if json_truthy(map.get("dz").or_else(|| map.get("mouse_drop_zone"))) {
        app.mouse_drop_zone = true;
    }
    if let Some(mop) = json_num_i32(map.get("mouse_over_pointer")) {
        app.mouse_over_pointer = mop;
    }
    if let Some(mdp) = json_num_i32(map.get("mouse_drop_pointer")) {
        app.mouse_drop_pointer = mdp;
    }
    if depth == 0 {
        if let Some(me) = json_num_u8(map.get("me").or_else(|| map.get("mouse_events"))) {
            app.enabled_mouse_events = me;
        } else if app.mouse_opacity != 0 {
            // Enable hover Enter/Exit events on all mouse-interactive atoms (world
            // objects, turfs, mobs, and HUD controls) so `/atom/MouseEntered()`
            // hover tooltips work without enabling per-pixel Move spam.
            app.enabled_mouse_events = atom_mouse_events::HOVER;
        }
    }
    if let Some(layer) = json_num_f32(map.get("l")) {
        app.layer = layer;
    }
    if let Some(plane) = json_num_i32(map.get("p")) {
        app.plane = plane;
    }

    // Critical TianGuan13 pixel-movement rule:
    // At depth 0, DMRun emits `"x" = pixel_x + step_x` and `"y" = pixel_y + step_y`
    // alongside `"step": [step_x, step_y]`. Subtract `step_x`/`step_y` here because
    // sub-tile `step_x`/`step_y` is already placed into Transform `LocalPosition`!
    let (step_x, step_y) = if depth == 0 {
        extract_step_xy(obj)
    } else {
        (0.0, 0.0)
    };
    let raw_px = json_num_f32(map.get("x")).unwrap_or(0.0) - step_x;
    let raw_py = json_num_f32(map.get("y")).unwrap_or(0.0) - step_y;
    let pw = json_num_f32(map.get("w")).unwrap_or(0.0);
    let pz = json_num_f32(map.get("z")).unwrap_or(0.0);
    app.pixel_offset = ((raw_px + pw).round() as i32, (raw_py + pz).round() as i32);

    if let Some(alpha) = json_num_u8(map.get("a")) {
        app.alpha = alpha;
    }
    if let Some(inv) = json_num_i32(map.get("inv").or_else(|| map.get("invisibility"))) {
        app.invisibility = inv.clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8;
    }
    if let Some(c) = map.get("c") {
        if let Some(s) = c.as_str() {
            if let Some(rgba) = parse_byond_color_str(s) {
                app.color = rgba;
            }
        } else if let Some(arr) = c.as_array() {
            app.color_matrix = parse_color_matrix(arr);
        }
    }
    if let Some(flags) = json_num_i32(map.get("f")) {
        app.appearance_flags = flags;
    }
    if let Some(vf) = json_num_u8(map.get("vf").or_else(|| map.get("vis_flags"))) {
        app.vis_flags = vf;
    }
    if let Some(blend) = json_num_u8(map.get("b")) {
        app.blend_mode = blend;
    }
    if json_truthy(map.get("override").or_else(|| map.get("ov"))) {
        app.override_flag = true;
    }
    if json_truthy(map.get("opacity").or_else(|| map.get("op"))) {
        app.opacity = true;
    }
    if let Some(tr) = map.get("tr").and_then(Json::as_array) {
        if tr.len() == 6 {
            // DMRun `"tr"` is [a, b, c, d, e, f]; OpenDream `Transform` is [a, d, b, e, c, f].
            let tf = |i: usize| json_num_f32(tr.get(i)).unwrap_or(0.0);
            app.transform = [tf(0), tf(3), tf(1), tf(4), tf(2), tf(5)];
        }
    }
    if let Some(mt) = map.get("mt").and_then(Json::as_str) {
        if !mt.is_empty() {
            app.maptext = Some(
                rewrite_ss14_inline_icons(server, rsc_ctx, missing, dyn_cache, mt).into_owned(),
            );
        }
    }
    let mw = json_num_i32(map.get("mw")).unwrap_or(icon_size.0.max(1));
    let mh = json_num_i32(map.get("mh")).unwrap_or(icon_size.1.max(1));
    app.maptext_size = (mw, mh);
    let mx = json_num_i32(map.get("mx")).unwrap_or(0);
    let my = json_num_i32(map.get("my")).unwrap_or(0);
    app.maptext_offset = (mx, my);

    if let Some(rs) = map.get("rs").and_then(Json::as_str) {
        if !rs.is_empty() {
            app.render_source = Some(rs.to_string());
        }
    }
    if let Some(rt) = map.get("rt").and_then(Json::as_str) {
        if !rt.is_empty() {
            app.render_target = Some(rt.to_string());
        }
    }

    if depth == 0 {
        if let Some(verbs_arr) = map.get("verbs").and_then(Json::as_array) {
            app.verbs.reserve(verbs_arr.len());
            for v in verbs_arr {
                let Some(raw_name) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let key = normalize_dm_verb_key(raw_name);
                if key.is_empty() {
                    continue;
                }
                let info = verb_catalog
                    .by_key
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| VerbInfo {
                        accessibility: VerbAccessibility::View,
                        arguments: Vec::new(),
                        category: Some("Object".into()),
                        hidden_attribute: false,
                        invisibility: 0,
                        name: Some(raw_name.replace('_', " ")),
                        range: 0,
                        show_in_popup_attribute: true,
                    });
                if let Ok(vid) = server.register_verb(info) {
                    if !app.verbs.contains(&vid) {
                        app.verbs.push(vid);
                    }
                }
            }
        }
    }

    if let Some(filters) = map
        .get("filters")
        .or_else(|| map.get("flt"))
        .and_then(Json::as_array)
    {
        app.filters.reserve(filters.len());
        for flt in filters {
            if let Some(blob) = encode_dream_filter_json(server, rsc_ctx, missing, dyn_cache, flt) {
                app.filters.push(blob);
            }
        }
    }

    if depth < 4 {
        if let Some(overlays) = map.get("o").and_then(Json::as_array) {
            app.overlays.reserve(overlays.len());
            for child in overlays {
                let child_vi = vis_child_id(child);
                let child_name = child
                    .get("n")
                    .or_else(|| child.get("name"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let mut child_app = convert_appearance_json(
                    server,
                    rsc_ctx,
                    verb_catalog,
                    missing,
                    dyn_cache,
                    held,
                    vis_collector.as_deref_mut(),
                    child_name,
                    child,
                    0.0,
                    icon_size,
                    is_screen,
                    false,
                    None,
                    depth + 1,
                );
                if let (Some(child_dm_id), Some(vc)) = (child_vi, vis_collector.as_deref_mut()) {
                    // Overlay vis_contents child: ensure VIS_UNDERLAY (0x40) is cleared,
                    // enable hover events on mouse-interactive children, spawn a
                    // dedicated nullspace NetEntity mapped to `child_dm_id`, and reference
                    // it in `app.vis_contents` so clicks route straight to `child_dm_id`.
                    child_app.vis_flags &= !0x40;
                    if child.get("vi").is_none() {
                        child_app.vis_flags |= crate::appearance::VIS_INHERIT_ID as u8;
                    }
                    if child_app.mouse_opacity != 0 && child_app.enabled_mouse_events == 0 {
                        child_app.enabled_mouse_events = atom_mouse_events::HOVER;
                    }
                    let id = server.intern_appearance(child_app);
                    held.push(id);
                    let particles = child.get("particles").and_then(|p| {
                        parse_particles_json(server, rsc_ctx, missing, dyn_cache, held, p)
                    });
                    let net_id =
                        vc.alloc_vis_child(child_dm_id, id, child_name.to_string(), particles);
                    app.vis_contents.push(net_id);
                } else {
                    let id = server.intern_appearance(child_app);
                    held.push(id);
                    app.overlays.push(id);
                }
            }
        }
        if let Some(underlays) = map.get("u").and_then(Json::as_array) {
            app.underlays.reserve(underlays.len());
            for child in underlays {
                let child_vi = vis_child_id(child);
                let child_name = child
                    .get("n")
                    .or_else(|| child.get("name"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let mut child_app = convert_appearance_json(
                    server,
                    rsc_ctx,
                    verb_catalog,
                    missing,
                    dyn_cache,
                    held,
                    vis_collector.as_deref_mut(),
                    child_name,
                    child,
                    0.0,
                    icon_size,
                    is_screen,
                    false,
                    None,
                    depth + 1,
                );
                if let (Some(child_dm_id), Some(vc)) = (child_vi, vis_collector.as_deref_mut()) {
                    // Underlay vis_contents child: set VIS_UNDERLAY (0x40) so OpenDreamClient
                    // renders it behind parent underlays while routing clicks to `child_dm_id`.
                    child_app.vis_flags |= 0x40;
                    if child.get("vi").is_none() {
                        child_app.vis_flags |= crate::appearance::VIS_INHERIT_ID as u8;
                    }
                    if child_app.mouse_opacity != 0 && child_app.enabled_mouse_events == 0 {
                        child_app.enabled_mouse_events = atom_mouse_events::HOVER;
                    }
                    let id = server.intern_appearance(child_app);
                    held.push(id);
                    let particles = child.get("particles").and_then(|p| {
                        parse_particles_json(server, rsc_ctx, missing, dyn_cache, held, p)
                    });
                    let net_id =
                        vc.alloc_vis_child(child_dm_id, id, child_name.to_string(), particles);
                    app.vis_contents.push(net_id);
                } else {
                    let id = server.intern_appearance(child_app);
                    held.push(id);
                    app.underlays.push(id);
                }
            }
        }
        // DMRun normally flattens `vis_contents` into `"o"` / `"u"`, but if an explicit
        // `"vc"` array is ever present, render nested appearance objects cleanly as
        // overlays/underlays (respecting `VIS_UNDERLAY = 0x40`) and pass integer entity IDs.
        if let Some(vc) = map.get("vc").and_then(Json::as_array) {
            for item in vc {
                if item.is_object() {
                    let child_app = convert_appearance_json(
                        server,
                        rsc_ctx,
                        verb_catalog,
                        missing,
                        dyn_cache,
                        held,
                        vis_collector.as_deref_mut(),
                        "",
                        item,
                        0.0,
                        icon_size,
                        is_screen,
                        false,
                        None,
                        depth + 1,
                    );
                    let is_underlay = (child_app.vis_flags & 0x40) != 0;
                    let id = server.intern_appearance(child_app);
                    held.push(id);
                    if is_underlay {
                        app.underlays.push(id);
                    } else {
                        app.overlays.push(id);
                    }
                } else if let Some(net_id) = json_num_i32(Some(item)) {
                    app.vis_contents.push(net_id);
                }
            }
        }
    }

    app
}

fn extract_step_xy(app_obj: &Json) -> (f32, f32) {
    let Some(step) = app_obj.get("step").and_then(Json::as_array) else {
        return (0.0, 0.0);
    };
    let sx = step.first().and_then(Json::as_f64).unwrap_or(0.0) as f32;
    let sy = step.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32;
    (sx, sy)
}

/// A particle emitter needs its own entity even when clicks on it go to the parent, then only `"oid"` names it.
fn vis_child_id(child: &Json) -> Option<u32> {
    child
        .get("vi")
        .or_else(|| child.get("particles").and_then(|_| child.get("oid")))
        .and_then(Json::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n != 0)
}

// ============================================================================
// BYOND `animate()` ("an") -> OpenDream `AnimationEvent` Translation
// ============================================================================

const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01b3;

#[inline]
fn fnv_write_bytes(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(FNV1A_PRIME);
    }
}

#[inline]
fn hash_json_value_deterministic(v: &Json) -> u64 {
    let mut h = FNV1A_OFFSET_BASIS;
    hash_json_deterministic(&mut h, v);
    h
}

fn hash_json_deterministic(h: &mut u64, v: &Json) {
    match v {
        Json::Null => fnv_write_bytes(h, b"N"),
        Json::Bool(b) => fnv_write_bytes(h, if *b { b"T" } else { b"F" }),
        Json::Number(n) => {
            fnv_write_bytes(h, b"#");
            if let Some(f) = n.as_f64() {
                let normalized = if f == 0.0 { 0.0f64 } else { f };
                fnv_write_bytes(h, &normalized.to_bits().to_le_bytes());
            }
        }
        Json::String(s) => {
            fnv_write_bytes(h, b"S");
            fnv_write_bytes(h, &(s.len() as u64).to_le_bytes());
            fnv_write_bytes(h, s.as_bytes());
        }
        Json::Array(arr) => {
            fnv_write_bytes(h, b"[");
            fnv_write_bytes(h, &(arr.len() as u64).to_le_bytes());
            for item in arr {
                hash_json_deterministic(h, item);
            }
            fnv_write_bytes(h, b"]");
        }
        Json::Object(map) => {
            fnv_write_bytes(h, b"{");
            fnv_write_bytes(h, &(map.len() as u64).to_le_bytes());
            // `serde_json::Map` preserves insertion order; sort keys only if needed for determinism.
            let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
            keys.sort_unstable();
            for k in keys {
                fnv_write_bytes(h, &(k.len() as u64).to_le_bytes());
                fnv_write_bytes(h, k.as_bytes());
                if let Some(val) = map.get(k) {
                    hash_json_deterministic(h, val);
                }
            }
            fnv_write_bytes(h, b"}");
        }
    }
}

/// Compute a deterministic signature for an appearance's `"an"` animation tracks array.
/// Returns `None` when no active animation steps exist.
fn compute_anim_signature(app_obj: &Json) -> Option<u64> {
    let tracks = app_obj.get("an").and_then(Json::as_array)?;
    let has_steps = tracks.iter().any(|tr| {
        tr.get("st")
            .and_then(Json::as_array)
            .is_some_and(|st| !st.is_empty())
    });
    if !has_steps {
        return None;
    }
    let mut h = FNV1A_OFFSET_BASIS;
    hash_json_deterministic(&mut h, app_obj.get("an")?);
    Some(h)
}

/// Compute a deterministic signature for an appearance's `"particles"` JSON object.
/// Returns `None` when `"particles"` is absent or not an object.
fn compute_particles_signature(app_obj: &Json) -> Option<u64> {
    let particles = app_obj.get("particles").filter(|v| v.is_object())?;
    let mut h = FNV1A_OFFSET_BASIS;
    hash_json_deterministic(&mut h, particles);
    Some(h)
}

// ============================================================================
// BYOND `particles` ("particles") -> OpenDream `ParticleData` Translation
// ============================================================================

/// Map DMRun `generator.rs` `"rand"` values (`0=UNIFORM`, `1=NORMAL`, `2=LINEAR`, `3=SQUARE`)
/// or string distribution names onto OpenDream's [`GeneratorDistribution`].
fn parse_particle_distribution(val: Option<&Json>) -> GeneratorDistribution {
    if let Some(s) = val.and_then(Json::as_str) {
        return match s.trim().to_ascii_lowercase().as_str() {
            "constant" => GeneratorDistribution::Constant,
            "uniform" | "uniform_rand" => GeneratorDistribution::Uniform,
            "normal" | "normal_rand" => GeneratorDistribution::Normal,
            "linear" | "linear_rand" => GeneratorDistribution::Linear,
            "square" | "square_rand" => GeneratorDistribution::Square,
            _ => GeneratorDistribution::Uniform,
        };
    }
    match val.and_then(Json::as_i64) {
        Some(0) | None => GeneratorDistribution::Uniform,
        Some(1) => GeneratorDistribution::Normal,
        Some(2) => GeneratorDistribution::Linear,
        Some(3) => GeneratorDistribution::Square,
        Some(_) => GeneratorDistribution::Uniform,
    }
}

fn parse_particle_vec2(val: Option<&Json>, default: [f32; 2]) -> [f32; 2] {
    let Some(v) = val else {
        return default;
    };
    if let Some(arr) = v.as_array() {
        let x = json_num_f32(arr.first()).unwrap_or(default[0]);
        let y = json_num_f32(arr.get(1)).unwrap_or(default[1]);
        return [x, y];
    }
    if let Some(n) = json_num_f32(Some(v)) {
        return [n, n];
    }
    default
}

fn parse_particle_vec3(val: Option<&Json>, default: [f32; 3]) -> [f32; 3] {
    let Some(v) = val else {
        return default;
    };
    if let Some(arr) = v.as_array() {
        let x = json_num_f32(arr.first()).unwrap_or(default[0]);
        let y = json_num_f32(arr.get(1)).unwrap_or(default[1]);
        let z = json_num_f32(arr.get(2)).unwrap_or(default[2]);
        return [x, y, z];
    }
    if let Some(n) = json_num_f32(Some(v)) {
        return [n, n, n];
    }
    default
}

fn apply_num_op(g: GeneratorNum, op: &str, x: f32) -> GeneratorNum {
    let (low, high) = match op {
        "+" => (g.low + x, g.high + x),
        "-" => (g.low - x, g.high - x),
        "*" => {
            if x >= 0.0 {
                (g.low * x, g.high * x)
            } else {
                (g.high * x, g.low * x)
            }
        }
        "/" if x != 0.0 => {
            if x > 0.0 {
                (g.low / x, g.high / x)
            } else {
                (g.high / x, g.low / x)
            }
        }
        _ => (g.low, g.high),
    };
    GeneratorNum { low, high, ..g }
}

fn parse_generator_num(val: &Json) -> Option<GeneratorNum> {
    if let Some(n) = json_num_f32(Some(val)) {
        return Some(GeneratorNum::constant(n));
    }
    let obj = val.as_object()?;
    if let Some(op) = obj.get("op").and_then(Json::as_str) {
        let inner = obj.get("of").and_then(parse_generator_num)?;
        let rhs = json_num_f32(obj.get("x")).unwrap_or(0.0);
        return Some(apply_num_op(inner, op, rhs));
    }
    let kind = obj
        .get("gen")
        .or_else(|| obj.get("type"))
        .and_then(Json::as_str)?
        .trim()
        .to_ascii_lowercase();
    if kind != "num" {
        return None;
    }
    let low = json_num_f32(obj.get("a")).unwrap_or(0.0);
    let high = json_num_f32(obj.get("b")).unwrap_or(low);
    let dist = parse_particle_distribution(obj.get("rand"));
    Some(GeneratorNum::new(low, high, dist))
}

fn apply_vec2_op(low: [f32; 2], high: [f32; 2], op: &str, rhs: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let apply = |a: f32, b: f32, c: f32| match op {
        "+" => (a + c, b + c),
        "-" => (a - c, b - c),
        "*" => {
            if c >= 0.0 {
                (a * c, b * c)
            } else {
                (b * c, a * c)
            }
        }
        "/" if c != 0.0 => {
            if c > 0.0 {
                (a / c, b / c)
            } else {
                (b / c, a / c)
            }
        }
        _ => (a, b),
    };
    let (lx, hx) = apply(low[0], high[0], rhs[0]);
    let (ly, hy) = apply(low[1], high[1], rhs[1]);
    ([lx, ly], [hx, hy])
}

fn apply_vec3_op(low: [f32; 3], high: [f32; 3], op: &str, rhs: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let apply = |a: f32, b: f32, c: f32| match op {
        "+" => (a + c, b + c),
        "-" => (a - c, b - c),
        "*" => {
            if c >= 0.0 {
                (a * c, b * c)
            } else {
                (b * c, a * c)
            }
        }
        "/" if c != 0.0 => {
            if c > 0.0 {
                (a / c, b / c)
            } else {
                (b / c, a / c)
            }
        }
        _ => (a, b),
    };
    let (lx, hx) = apply(low[0], high[0], rhs[0]);
    let (ly, hy) = apply(low[1], high[1], rhs[1]);
    let (lz, hz) = apply(low[2], high[2], rhs[2]);
    ([lx, ly, lz], [hx, hy, hz])
}

fn rotate_vec2_cw_deg(v: [f32; 2], angle_deg: f32) -> [f32; 2] {
    let rad = angle_deg.to_radians();
    let (s, c) = rad.sin_cos();
    [v[0] * c + v[1] * s, -v[0] * s + v[1] * c]
}

fn parse_particle_vector_generator(val: &Json) -> Option<ParticleVectorGenerator> {
    if let Some(n) = json_num_f32(Some(val)) {
        return Some(ParticleVectorGenerator::constant_num(n));
    }
    if let Some(arr) = val.as_array() {
        return match arr.len() {
            0 => None,
            1 => Some(ParticleVectorGenerator::constant_num(
                json_num_f32(arr.first()).unwrap_or(0.0),
            )),
            2 => Some(ParticleVectorGenerator::constant_vec2([
                json_num_f32(arr.first()).unwrap_or(0.0),
                json_num_f32(arr.get(1)).unwrap_or(0.0),
            ])),
            _ => Some(ParticleVectorGenerator::constant_vec3([
                json_num_f32(arr.first()).unwrap_or(0.0),
                json_num_f32(arr.get(1)).unwrap_or(0.0),
                json_num_f32(arr.get(2)).unwrap_or(0.0),
            ])),
        };
    }
    let obj = val.as_object()?;
    if let Some(angle) = json_num_f32(obj.get("turn")) {
        let inner = obj.get("of").and_then(parse_particle_vector_generator)?;
        return Some(match inner {
            ParticleVectorGenerator::Vector2 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => ParticleVectorGenerator::Vector2 {
                low: rotate_vec2_cw_deg(low, angle),
                high: rotate_vec2_cw_deg(high, angle),
                distribution,
                prefers_vector3,
            },
            ParticleVectorGenerator::Box2 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => ParticleVectorGenerator::Box2 {
                low: rotate_vec2_cw_deg(low, angle),
                high: rotate_vec2_cw_deg(high, angle),
                distribution,
                prefers_vector3,
            },
            ParticleVectorGenerator::Square {
                low,
                high,
                distribution,
                prefers_vector3,
            } => ParticleVectorGenerator::Square {
                low: rotate_vec2_cw_deg(low, angle),
                high: rotate_vec2_cw_deg(high, angle),
                distribution,
                prefers_vector3,
            },
            other => other,
        });
    }
    if let Some(op) = obj.get("op").and_then(Json::as_str) {
        let inner = obj.get("of").and_then(parse_particle_vector_generator)?;
        let rhs_val = obj.get("x");
        return Some(match inner {
            ParticleVectorGenerator::Num(n) => {
                if let Some(s) = json_num_f32(rhs_val) {
                    ParticleVectorGenerator::Num(apply_num_op(n, op, s))
                } else {
                    ParticleVectorGenerator::Num(n)
                }
            }
            ParticleVectorGenerator::Vector2 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                let rhs = parse_particle_vec2(rhs_val, [0.0, 0.0]);
                let (low, high) = apply_vec2_op(low, high, op, rhs);
                ParticleVectorGenerator::Vector2 {
                    low,
                    high,
                    distribution,
                    prefers_vector3,
                }
            }
            ParticleVectorGenerator::Vector3 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                let rhs = parse_particle_vec3(rhs_val, [0.0, 0.0, 0.0]);
                let (low, high) = apply_vec3_op(low, high, op, rhs);
                ParticleVectorGenerator::Vector3 {
                    low,
                    high,
                    distribution,
                    prefers_vector3,
                }
            }
            ParticleVectorGenerator::Box2 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                let rhs = parse_particle_vec2(rhs_val, [0.0, 0.0]);
                let (low, high) = apply_vec2_op(low, high, op, rhs);
                ParticleVectorGenerator::Box2 {
                    low,
                    high,
                    distribution,
                    prefers_vector3,
                }
            }
            ParticleVectorGenerator::Box3 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                let rhs = parse_particle_vec3(rhs_val, [0.0, 0.0, 0.0]);
                let (low, high) = apply_vec3_op(low, high, op, rhs);
                ParticleVectorGenerator::Box3 {
                    low,
                    high,
                    distribution,
                    prefers_vector3,
                }
            }
            ParticleVectorGenerator::Square {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                let rhs = parse_particle_vec2(rhs_val, [0.0, 0.0]);
                let (low, high) = apply_vec2_op(low, high, op, rhs);
                ParticleVectorGenerator::Square {
                    low,
                    high,
                    distribution,
                    prefers_vector3,
                }
            }
            ParticleVectorGenerator::Cube {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                let rhs = parse_particle_vec3(rhs_val, [0.0, 0.0, 0.0]);
                let (low, high) = apply_vec3_op(low, high, op, rhs);
                ParticleVectorGenerator::Cube {
                    low,
                    high,
                    distribution,
                    prefers_vector3,
                }
            }
            ParticleVectorGenerator::Circle {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                if let Some(s) = json_num_f32(rhs_val) {
                    let scaled = apply_num_op(GeneratorNum::new(low, high, distribution), op, s);
                    ParticleVectorGenerator::Circle {
                        low: scaled.low,
                        high: scaled.high,
                        distribution,
                        prefers_vector3,
                    }
                } else {
                    ParticleVectorGenerator::Circle {
                        low,
                        high,
                        distribution,
                        prefers_vector3,
                    }
                }
            }
            ParticleVectorGenerator::Sphere {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                if let Some(s) = json_num_f32(rhs_val) {
                    let scaled = apply_num_op(GeneratorNum::new(low, high, distribution), op, s);
                    ParticleVectorGenerator::Sphere {
                        low: scaled.low,
                        high: scaled.high,
                        distribution,
                        prefers_vector3,
                    }
                } else {
                    ParticleVectorGenerator::Sphere {
                        low,
                        high,
                        distribution,
                        prefers_vector3,
                    }
                }
            }
        });
    }

    let kind = obj
        .get("gen")
        .or_else(|| obj.get("type"))
        .and_then(Json::as_str)?
        .trim()
        .to_ascii_lowercase();
    let dist = parse_particle_distribution(obj.get("rand"));
    let a = obj.get("a");
    let b = obj.get("b");
    let is_vec3 = |v: Option<&Json>| v.and_then(Json::as_array).is_some_and(|arr| arr.len() >= 3);

    match kind.as_str() {
        "num" => {
            let low = json_num_f32(a).unwrap_or(0.0);
            let high = json_num_f32(b).unwrap_or(low);
            Some(ParticleVectorGenerator::Num(GeneratorNum::new(
                low, high, dist,
            )))
        }
        "vector" => {
            if is_vec3(a) || is_vec3(b) {
                let low = parse_particle_vec3(a, [0.0, 0.0, 0.0]);
                let high = parse_particle_vec3(b, low);
                Some(ParticleVectorGenerator::vector3(low, high, dist))
            } else {
                let low = parse_particle_vec2(a, [0.0, 0.0]);
                let high = parse_particle_vec2(b, low);
                Some(ParticleVectorGenerator::vector2(low, high, dist))
            }
        }
        "box" => {
            if is_vec3(a) || is_vec3(b) {
                let low = parse_particle_vec3(a, [0.0, 0.0, 0.0]);
                let high = parse_particle_vec3(b, low);
                Some(ParticleVectorGenerator::box3(low, high, dist))
            } else {
                let low = parse_particle_vec2(a, [0.0, 0.0]);
                let high = parse_particle_vec2(b, low);
                Some(ParticleVectorGenerator::box2(low, high, dist))
            }
        }
        "square" => {
            let low = parse_particle_vec2(a, [0.0, 0.0]);
            let high = parse_particle_vec2(b, low);
            Some(ParticleVectorGenerator::square(low, high, dist))
        }
        "cube" => {
            let low = parse_particle_vec3(a, [0.0, 0.0, 0.0]);
            let high = parse_particle_vec3(b, low);
            Some(ParticleVectorGenerator::cube(low, high, dist))
        }
        "circle" => {
            let low = json_num_f32(a).unwrap_or(0.0);
            let high = json_num_f32(b).unwrap_or(low);
            Some(ParticleVectorGenerator::circle(low, high, dist))
        }
        "sphere" => {
            let low = json_num_f32(a).unwrap_or(0.0);
            let high = json_num_f32(b).unwrap_or(low);
            Some(ParticleVectorGenerator::sphere(low, high, dist))
        }
        _ => None,
    }
}

fn extract_particle_string_choices(val: Option<&Json>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(v) = val else {
        return out;
    };
    match v {
        Json::String(s) if !s.is_empty() => out.push(s.clone()),
        Json::Array(arr) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    if !s.is_empty() {
                        out.push(s.to_string());
                    }
                }
            }
        }
        Json::Object(obj) => {
            if let Some(choices) = obj.get("choices").and_then(Json::as_array) {
                for entry in choices {
                    if let Some(pair) = entry.as_array() {
                        let weight = json_num_f32(pair.get(1)).unwrap_or(1.0);
                        if weight <= 0.0 {
                            continue;
                        }
                        if let Some(s) = pair.first().and_then(Json::as_str) {
                            if !s.is_empty() {
                                out.push(s.to_string());
                            }
                        }
                    } else if let Some(s) = entry.as_str() {
                        if !s.is_empty() {
                            out.push(s.to_string());
                        }
                    }
                }
            }
        }
        _ => {}
    }
    out
}

fn extract_particle_gradient(val: Option<&Json>, color_fallback: Option<&Json>) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    let push_color_str = |s: &str, dst: &mut Vec<[f32; 4]>| {
        if let Some([r, g, b, a]) = parse_byond_color_str(s) {
            dst.push([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                f32::from(a) / 255.0,
            ]);
        }
    };
    if let Some(v) = val {
        match v {
            Json::String(s) => push_color_str(s, &mut out),
            Json::Array(arr) => {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        push_color_str(s, &mut out);
                    }
                }
            }
            Json::Object(obj) => {
                if let Some(stops) = obj.get("stops").and_then(Json::as_array) {
                    for item in stops {
                        if let Some(s) = item.as_str() {
                            push_color_str(s, &mut out);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if out.is_empty() {
        if let Some(s) = color_fallback.and_then(Json::as_str) {
            push_color_str(s, &mut out);
        }
    }
    out
}

/// Convert DMRun's `"particles"` JSON object into an OpenDream [`ParticleData`],
/// interning any `icon` / `icon_state` particle textures and recording their
/// refcounted IDs into `particle_held_ids`.
fn parse_particles_json(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    missing: &mut HashSet<String>,
    dyn_cache: &mut DynamicIconCache,
    particle_held_ids: &mut Vec<u32>,
    particles_val: &Json,
) -> Option<ParticleData> {
    let map = particles_val.as_object()?;
    #[cfg(test)]
    TEST_PARSE_PARTICLES_CALLS.with(|c| c.set(c.get().saturating_add(1)));

    let mut data = ParticleData::default();

    if let Some(w) = json_num_i32(map.get("width")) {
        data.width = w.max(0);
    }
    if let Some(h) = json_num_i32(map.get("height")) {
        data.height = h.max(0);
    }
    if let Some(cnt) = json_num_i32(map.get("count")) {
        data.count = cnt.max(0);
    }
    if let Some(sp) = json_num_f32(map.get("spawning")) {
        data.spawning = sp;
    }
    if map.contains_key("bound1") {
        data.bound1 = parse_particle_vec3(map.get("bound1"), data.bound1);
    }
    if map.contains_key("bound2") {
        data.bound2 = parse_particle_vec3(map.get("bound2"), data.bound2);
    }
    if map.contains_key("gravity") {
        data.gravity = parse_particle_vec3(map.get("gravity"), data.gravity);
    }

    data.gradient = extract_particle_gradient(map.get("gradient"), map.get("color"));

    if let Some(tr) = map.get("transform").and_then(Json::as_array) {
        let tf = |i: usize| json_num_f32(tr.get(i)).unwrap_or(0.0);
        if tr.len() == 6 {
            // 6-element BYOND 2D affine [a, b, c, d, e, f] -> OpenDream Matrix3x2(A, D, B, E, C, F).
            data.transform = [tf(0), tf(3), tf(1), tf(4), tf(2), tf(5)];
        } else if tr.len() == 16 {
            // 16-element BYOND 4x4 row-vector particle matrix -> 2D Matrix3x2 [m00, m01, m10, m11, m30, m31]
            data.transform = [tf(0), tf(1), tf(4), tf(5), tf(12), tf(13)];
        }
    }

    data.lifespan = map.get("lifespan").and_then(parse_generator_num);
    data.fade_in = map
        .get("fadein")
        .or_else(|| map.get("fade_in"))
        .and_then(parse_generator_num);
    data.fade_out = map
        .get("fade")
        .or_else(|| map.get("fade_out"))
        .and_then(parse_generator_num);
    data.spawn_position = map
        .get("position")
        .or_else(|| map.get("spawn_position"))
        .and_then(parse_particle_vector_generator);
    data.spawn_velocity = map
        .get("velocity")
        .or_else(|| map.get("spawn_velocity"))
        .and_then(parse_particle_vector_generator);
    data.friction = map.get("friction").and_then(parse_particle_vector_generator);
    if let Some(scale) = map.get("scale").and_then(parse_particle_vector_generator) {
        data.scale = Some(scale);
    }
    data.rotation = map.get("rotation").and_then(parse_generator_num);
    data.growth = map
        .get("grow")
        .or_else(|| map.get("growth"))
        .and_then(parse_particle_vector_generator);
    data.spin = map.get("spin").and_then(parse_generator_num);
    data.drift = map.get("drift").and_then(parse_particle_vector_generator);

    // Intern particle `icon` / `icon_state` choices into `texture_list` & `particle_held_ids`.
    const MAX_PARTICLE_TEXTURES: usize = 64;
    let icons = extract_particle_string_choices(map.get("icon"));
    if !icons.is_empty() {
        let states = extract_particle_string_choices(map.get("icon_state"));
        'outer: for icon_path in &icons {
            let Some(icon_id) =
                resolve_icon_resource(server, rsc_ctx, missing, dyn_cache, icon_path)
            else {
                continue;
            };
            if states.is_empty() {
                if data.texture_list.len() >= MAX_PARTICLE_TEXTURES {
                    break;
                }
                let tex_id = server.intern_appearance(DreamAppearance {
                    icon: Some(icon_id),
                    ..DreamAppearance::default()
                });
                particle_held_ids.push(tex_id);
                data.texture_list.push(tex_id);
            } else {
                for state in &states {
                    if data.texture_list.len() >= MAX_PARTICLE_TEXTURES {
                        break 'outer;
                    }
                    let tex_id = server.intern_appearance(DreamAppearance {
                        icon: Some(icon_id),
                        icon_state: Some(state.clone()),
                        ..DreamAppearance::default()
                    });
                    particle_held_ids.push(tex_id);
                    data.texture_list.push(tex_id);
                }
            }
        }
    }

    Some(data)
}

#[derive(Clone, Copy, Debug)]
struct PixelParts {
    px: f32,
    py: f32,
    pw: f32,
    pz: f32,
}

impl PixelParts {
    fn from_app_json(app_obj: &Json, step_xy: (f32, f32)) -> Self {
        let Some(map) = app_obj.as_object() else {
            return Self {
                px: 0.0,
                py: 0.0,
                pw: 0.0,
                pz: 0.0,
            };
        };
        Self {
            px: json_num_f32(map.get("x")).unwrap_or(0.0) - step_xy.0,
            py: json_num_f32(map.get("y")).unwrap_or(0.0) - step_xy.1,
            pw: json_num_f32(map.get("w")).unwrap_or(0.0),
            pz: json_num_f32(map.get("z")).unwrap_or(0.0),
        }
    }

    fn combined(self) -> (i32, i32) {
        (
            (self.px + self.pw).round() as i32,
            (self.py + self.pz).round() as i32,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_anim_var_to_appearance(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    missing: &mut HashSet<String>,
    dyn_cache: &mut DynamicIconCache,
    app: &mut DreamAppearance,
    pixels: &mut PixelParts,
    key: &str,
    val: &Json,
) {
    match key {
        "a" => {
            if let Some(alpha) = json_num_u8(Some(val)) {
                app.alpha = alpha;
            }
        }
        "x" => {
            if let Some(v) = json_num_f32(Some(val)) {
                pixels.px = v;
                app.pixel_offset = pixels.combined();
            }
        }
        "y" => {
            if let Some(v) = json_num_f32(Some(val)) {
                pixels.py = v;
                app.pixel_offset = pixels.combined();
            }
        }
        "w" => {
            if let Some(v) = json_num_f32(Some(val)) {
                pixels.pw = v;
                app.pixel_offset = pixels.combined();
            }
        }
        "z" => {
            if let Some(v) = json_num_f32(Some(val)) {
                pixels.pz = v;
                app.pixel_offset = pixels.combined();
            }
        }
        "c" => {
            if val.is_null() {
                app.color = [255, 255, 255, 255];
                app.color_matrix = IDENTITY_COLOR_MATRIX;
            } else if let Some(s) = val.as_str() {
                if let Some(rgba) = parse_byond_color_str(s) {
                    app.color = rgba;
                    app.color_matrix = IDENTITY_COLOR_MATRIX;
                }
            } else if let Some(arr) = val.as_array() {
                app.color = [255, 255, 255, 255];
                app.color_matrix = parse_color_matrix(arr);
            }
        }
        "tr" => {
            if let Some(tr) = val.as_array() {
                if tr.len() == 6 {
                    let tf = |i: usize| json_num_f32(tr.get(i)).unwrap_or(0.0);
                    app.transform = [tf(0), tf(3), tf(1), tf(4), tf(2), tf(5)];
                }
            } else if val.is_null() {
                app.transform = IDENTITY_TRANSFORM;
            }
        }
        "l" => {
            if let Some(layer) = json_num_f32(Some(val)) {
                app.layer = layer;
            }
        }
        "p" => {
            if let Some(plane) = json_num_i32(Some(val)) {
                app.plane = plane;
            }
        }
        "is" | "s" => {
            if val.is_null() {
                app.icon_state = None;
            } else if let Some(s) = val.as_str() {
                app.icon_state = Some(s.to_string());
            }
        }
        "i" => {
            if val.is_null() {
                app.icon = None;
            } else if let Some(path) = val.as_str() {
                app.icon = resolve_icon_resource(server, rsc_ctx, missing, dyn_cache, path);
            }
        }
        "d" => {
            if let Some(dir) = json_num_u8(Some(val)) {
                app.direction = dir;
            }
        }
        "mx" => {
            if let Some(mx) = json_num_i32(Some(val)) {
                app.maptext_offset.0 = mx;
            }
        }
        "my" => {
            if let Some(my) = json_num_i32(Some(val)) {
                app.maptext_offset.1 = my;
            }
        }
        "mw" => {
            if let Some(mw) = json_num_i32(Some(val)) {
                app.maptext_size.0 = mw;
            }
        }
        "mh" => {
            if let Some(mh) = json_num_i32(Some(val)) {
                app.maptext_size.1 = mh;
            }
        }
        _ => {}
    }
}

/// Build an animated row's starting appearance (`from` values of step 0) and, when
/// `emit_events` is `true`, intern every step's target `DreamAppearance` and produce
/// chained `AnimationEvent` specs (with placeholder `entity = 0, turf_id = None` to
/// be filled with the target entity/turf ID by the caller).
#[allow(clippy::too_many_arguments)]
fn build_row_animations(
    server: &mut Ss14Server,
    rsc_ctx: &ResourceLookupCtx<'_>,
    missing: &mut HashSet<String>,
    dyn_cache: &mut DynamicIconCache,
    base_app: &DreamAppearance,
    app_obj: &Json,
    step_xy: (f32, f32),
    world_time: Option<f32>,
    emit_events: bool,
    anim_held_out: &mut Vec<u32>,
    events_out: &mut Vec<AnimationEvent>,
) -> DreamAppearance {
    let Some(tracks) = app_obj.get("an").and_then(Json::as_array) else {
        return base_app.clone();
    };

    let base_pixels = PixelParts::from_app_json(app_obj, step_xy);

    // 1. Reconstruct initial starting appearance from the first `from` value per key
    //    (because DMRun immediately writes final vars to the atom's JSON row).
    let mut start_app = base_app.clone();
    let mut start_pixels = base_pixels;
    let mut seen_start_keys: HashSet<&str> = HashSet::new();
    for track in tracks {
        let Some(steps) = track.get("st").and_then(Json::as_array) else {
            continue;
        };
        for step in steps {
            let Some(vars) = step.get("v").and_then(Json::as_array) else {
                continue;
            };
            for entry in vars {
                let Some(arr) = entry.as_array() else {
                    continue;
                };
                let Some(k) = arr.first().and_then(Json::as_str) else {
                    continue;
                };
                if seen_start_keys.insert(k) {
                    if let Some(from_val) = arr.get(1) {
                        apply_anim_var_to_appearance(
                            server,
                            rsc_ctx,
                            missing,
                            dyn_cache,
                            &mut start_app,
                            &mut start_pixels,
                            k,
                            from_val,
                        );
                    }
                }
            }
        }
    }

    if !emit_events {
        return start_app;
    }

    // 2. For each track and step, mutate a stepping appearance, intern its target ID,
    //    hold its refcount in `anim_held_out`, and construct `AnimationEvent`.
    let mut emitted_tracks = 0usize;
    for track in tracks {
        let Some(steps) = track.get("st").and_then(Json::as_array) else {
            continue;
        };
        if steps.is_empty() {
            continue;
        }
        let raw_loops = json_num_i32(track.get("l")).unwrap_or(1);
        // BYOND `loop = 1` plays once, `2` plays twice, `-1` loops infinitely.
        // OpenDreamClient `loops = 0` plays once, `1` plays twice, `-1` loops infinitely.
        let loop_count = if raw_loops < 0 {
            -1
        } else {
            raw_loops.saturating_sub(1)
        };
        let parallel = json_truthy(track.get("parallel"));
        let track_delay_ds = json_num_i32(track.get("d")).unwrap_or_else(|| {
            match (world_time, json_num_f32(track.get("s"))) {
                (Some(wt), Some(s)) if s > wt => (s - wt).round() as i32,
                _ => 0,
            }
        });

        let mut cur_app = start_app.clone();
        let mut cur_pixels = start_pixels;

        for (step_idx, step) in steps.iter().enumerate() {
            if let Some(vars) = step.get("v").and_then(Json::as_array) {
                for entry in vars {
                    let Some(arr) = entry.as_array() else {
                        continue;
                    };
                    if let (Some(k), Some(to_val)) = (arr.first().and_then(Json::as_str), arr.get(2))
                    {
                        apply_anim_var_to_appearance(
                            server,
                            rsc_ctx,
                            missing,
                            dyn_cache,
                            &mut cur_app,
                            &mut cur_pixels,
                            k,
                            to_val,
                        );
                    }
                }
            }

            let target_id = server.intern_appearance(cur_app.clone());
            anim_held_out.push(target_id);

            let time_ds = json_num_f32(step.get("t")).unwrap_or(0.0).max(0.0);
            // Clamp strictly >= 1 tick (100ns) so zero-duration steps never trigger 0/0 = NaN on client.
            let duration_ticks_100ns = ((f64::from(time_ds) * 1_000_000.0).round() as i64).max(1);
            let easing = json_num_i32(step.get("e")).unwrap_or(0);
            let mut flags = json_num_i32(step.get("f")).unwrap_or(0);
            if step_idx > 0 {
                // Within a single track, steps after step 0 MUST chain sequentially.
                flags &= !4;
            } else if parallel {
                flags |= 4; // AnimationFlags.AnimationParallel (start step 0 in parallel with prior track)
            }
            let delay = json_num_i32(step.get("d"))
                .unwrap_or(if step_idx == 0 { track_delay_ds } else { 0 })
                .max(0);

            events_out.push(AnimationEvent {
                chain_anim: step_idx > 0 || (emitted_tracks > 0 && parallel),
                delay,
                duration_ticks_100ns,
                easing,
                entity: 0,
                flags,
                loop_count,
                target_appearance_id: target_id,
                turf_id: None,
            });
        }
        emitted_tracks += 1;
    }

    start_app
}

/// The part of every `"an"` track that is still ahead at `now`, starting from the values reached by then.
/// `None` when a track loops or has no start time.
fn animation_from_now(app_obj: &Json, now: f32) -> Option<Json> {
    let mut obj = app_obj.as_object()?.clone();
    let mut left = Vec::new();
    for track in obj.get("an")?.as_array()? {
        if json_num_i32(track.get("l")).unwrap_or(1) != 1 {
            return None;
        }
        let mut elapsed = now - json_num_f32(track.get("s"))?;
        let steps = track.get("st")?.as_array()?;
        let mut steps_left = Vec::new();
        for (idx, step) in steps.iter().enumerate() {
            if elapsed <= 0.0 {
                steps_left.extend_from_slice(&steps[idx..]);
                break;
            }
            elapsed -= json_num_f32(step.get("d")).unwrap_or(0.0).max(0.0);
            let time = json_num_f32(step.get("t")).unwrap_or(0.0);
            if elapsed < time {
                steps_left.push(step_from_progress(step, elapsed, time));
                steps_left.extend_from_slice(&steps[idx + 1..]);
                break;
            }
            elapsed -= time;
        }
        if !steps_left.is_empty() {
            let mut track = track.clone();
            track["st"] = Json::Array(steps_left);
            left.push(track);
        }
    }
    obj.insert("an".into(), Json::Array(left));
    Some(Json::Object(obj))
}

/// `elapsed` is negative while the step still waits for its own delay.
fn step_from_progress(step: &Json, elapsed: f32, time: f32) -> Json {
    let mut step = step.clone();
    let Some(map) = step.as_object_mut() else {
        return step;
    };
    if elapsed < 0.0 {
        map.insert("d".into(), json!((-elapsed).round()));
        return step;
    }
    map.remove("d");
    map.insert("t".into(), json!(time - elapsed));
    map.insert("e".into(), json!(0));
    if let Some(vars) = map.get_mut("v").and_then(Json::as_array_mut) {
        for var in vars.iter_mut().filter_map(Json::as_array_mut).filter(|v| v.len() > 2) {
            if let Some(reached) = blend_json(&var[1], &var[2], f64::from(elapsed / time)) {
                var[1] = reached;
            }
        }
    }
    step
}

fn blend_json(from: &Json, to: &Json, part: f64) -> Option<Json> {
    match (from, to) {
        (Json::Number(a), Json::Number(b)) => {
            let (a, b) = (a.as_f64()?, b.as_f64()?);
            Some(json!(a + (b - a) * part))
        }
        (Json::Array(a), Json::Array(b)) if a.len() == b.len() => {
            a.iter().zip(b).map(|(a, b)| blend_json(a, b, part)).collect()
        }
        _ => None,
    }
}

// ============================================================================
// Per-Client View & Session State
// ============================================================================

#[derive(Clone, Debug)]
struct BuiltAnim {
    base: DreamAppearance,
    start: DreamAppearance,
}

#[derive(Debug)]
struct CachedAppearance {
    /// Interned appearance ID for this row (also present in `held_ids`).
    app_id: u32,
    /// All interned appearance IDs held by this row's base appearance tree (including `vis_children`).
    held_ids: Vec<u32>,
    /// All interned target appearance IDs held by this row's active `"an"` animation.
    anim_held_ids: Vec<u32>,
    /// All interned texture appearance IDs held by this row's active `"particles"` emitter.
    particle_held_ids: Vec<u32>,
    /// Dedicated nullspace entities spawned for clickable `"vi"` `vis_contents` children of this row.
    vis_children: Vec<VisChildEntry>,
    /// Sub-tile `(step_x, step_y)` extracted from `app["step"]`.
    step_xy: (f32, f32),
    /// Deterministic signature of active `"an"` tracks, if any.
    anim_sig: Option<u64>,
    /// What an animated row was last built from and sent as.
    anim_built: Option<Box<BuiltAnim>>,
    /// Deterministic signature of active `"particles"` JSON, if any.
    particles_sig: Option<u64>,
    /// Cached OpenDream `ParticleData` parsed from `"particles"`, if any.
    particles: Option<ParticleData>,
}

impl CachedAppearance {
    fn drain_held_into(&mut self, out: &mut Vec<u32>) {
        out.append(&mut self.held_ids);
        out.append(&mut self.anim_held_ids);
        out.append(&mut self.particle_held_ids);
    }
}

#[derive(Debug)]
struct RawAtomRow {
    id: u32,
    x: i32,
    y: i32,
    rank: u8,
    name: String,
    is_image: bool,
    image_loc_id: Option<u32>,
    image_anchor_x: f32,
    image_anchor_y: f32,
    /// Standalone-safe fallback appearance ID when an image with `plane = -32767`
    /// and omitted `arr[11]` renders without a live parent entity/turf.
    standalone_app_id: Option<u32>,
    cached: CachedAppearance,
}

impl RawAtomRow {
    #[inline]
    fn is_turf(&self) -> bool {
        self.rank == 0 && !self.is_image
    }

    #[inline]
    fn is_movable(&self) -> bool {
        !self.is_turf() && !self.is_image
    }

    fn drain_all_held_into(&mut self, out: &mut Vec<u32>) {
        self.cached.drain_held_into(out);
        if let Some(id) = self.standalone_app_id.take() {
            out.push(id);
        }
    }

    fn drain_non_base_held_into(&mut self, out: &mut Vec<u32>) {
        out.append(&mut self.cached.anim_held_ids);
        out.append(&mut self.cached.particle_held_ids);
        if let Some(id) = self.standalone_app_id.take() {
            out.push(id);
        }
    }
}

/// Extra tile margin retained around the active `[cx-rx..=cx+rx] x [cy-ry..=cy+ry]` view
/// for scrolled-off trailing-edge turfs and movables while `AtomGlideSystem` smoothly glides
/// the client camera away from the previous tile (prevents black border flicker on movement).
const TRAILING_EDGE_MARGIN_TILES: i32 = 2;

#[inline]
fn is_in_trailing_edge_ring(x: i32, y: i32, cx: i32, cy: i32, rx: i32, ry: i32) -> bool {
    let dx = (x - cx).abs();
    let dy = (y - cy).abs();
    (dx > rx || dy > ry)
        && dx <= rx + TRAILING_EDGE_MARGIN_TILES
        && dy <= ry + TRAILING_EDGE_MARGIN_TILES
}

#[derive(Debug)]
struct TrailingTurf {
    app_id: u32,
    held_ids: Vec<u32>,
    vis_children: Vec<VisChildEntry>,
}

#[derive(Debug)]
struct TrailingMovable {
    net_entity: i32,
    x: i32,
    y: i32,
    held_ids: Vec<u32>,
    vis_children: Vec<VisChildEntry>,
}

#[derive(Debug)]
struct RawScreenRow {
    id: u32,
    name: String,
    /// Raw parsed `ScreenLocation` prior to viewport-relative cross-anchor expansion.
    parsed_screen_loc: Option<ScreenLocation>,
    /// True when `parsed_screen_loc` uses a cross-anchor range whose coordinates depend on `view_dims`.
    depends_on_view_dims: bool,
    cached: CachedAppearance,
}

#[derive(Clone, Debug)]
struct ActiveSoundChannel {
    file: String,
    res_id: i32,
    format: SoundFormat,
    volume: f32,
    last_sent_eff_volume: f32,
    offset: f32,
    started_at: Instant,
    repeat: u8,
    x: f32,
    y: f32,
    z: f32,
    falloff: f32,
    status: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SceneEntityKey {
    Atom(u32),
    ClientImage(u32),
    /// Standalone `SceneAtom` fallback for overriding `client.images` on hidden turfs/movables.
    StandaloneImage(u32),
    Screen(u32),
    /// Dedicated nullspace entity for a clickable `"vi"` `vis_contents` child layer.
    VisChild {
        owner_id: u32,
        child_dm_id: u32,
        ordinal: u16,
        is_screen: bool,
    },
}

#[derive(Clone, Debug)]
struct PendingFlick {
    dm_id: u32,
    icon_id: i32,
    icon_state: Option<String>,
}

#[derive(Clone, Debug)]
enum PendingPromptKind {
    Prompt {
        dm_id: u64,
        kind: String,
        choices: Vec<String>,
    },
    WinGet {
        dm_id: u64,
        controls: Vec<String>,
        props: Vec<String>,
    },
    WinExists {
        dm_id: u64,
    },
}

struct ClientSession {
    conn: u64,
    rx: Receiver<WsPayload>,

    atoms: HashMap<u32, RawAtomRow>,
    screen: HashMap<u32, RawScreenRow>,

    /// Currently placed real turfs `(x, y) -> (dm_id, app_id)` on the active Z-level.
    active_turfs: HashMap<(i32, i32), (u32, u32)>,
    turf_coords_to_obj: HashMap<(i32, i32, i32), u32>,
    active_turf_coords: HashSet<(i32, i32)>,
    /// Scrolled-off trailing-edge turfs retained in the outer glide ring so moving never flashes black.
    trailing_turfs: HashMap<(i32, i32), TrailingTurf>,
    /// Scrolled-off trailing-edge movables retained in the outer glide ring (keyed by DM atom ID).
    trailing_movables: HashMap<u32, TrailingMovable>,
    /// Active transparent placeholder tile `(x, y, app_id)` placed under eye when no real turf exists.
    placeholder_tile: Option<(i32, i32, u32)>,
    /// Currently attached BYOND `client.images`: `dm_img_id -> (net_entity, target)`.
    active_client_images: HashMap<u32, (i32, ClientImageTarget)>,
    /// Overriding/unattached `client.images` spawned as standalone `SceneAtom`s: `dm_img_id -> net_entity`.
    active_standalone_images: HashMap<u32, i32>,
    /// Active nullspace `NetEntity` IDs spawned for clickable `"vi"` `vis_contents` children.
    active_vis_entities: HashSet<i32>,

    entity_key_to_net: HashMap<SceneEntityKey, i32>,
    net_entity_to_obj: HashMap<i32, u32>,
    next_net_entity: i32,

    last_cx: i32,
    last_cy: i32,
    last_cz: i32,
    last_eye_dm_id: u32,
    /// True when `eye_entity (3)` directly carries `last_eye_dm_id`'s sprite (i.e. no `eyePixel` offset).
    last_eye_rendered_as_entity3: bool,
    icon_size: (i32, i32),
    last_view: (i32, i32),
    show_popup_menus: bool,
    cursor_resource: i32,

    /// Queued `AnimationEvent`s emitted after the next `flush_all_states()` / `flush_peer_state()`.
    /// Each entry holds an acquired refcount on `ev.target_appearance_id` until flushed or cleaned up.
    pending_animations: Vec<AnimationEvent>,
    /// Queued `flick()` requests emitted strictly after the next `flush_all_states()`.
    pending_flicks: Vec<PendingFlick>,

    /// Tracked non-zero playing sound channels for `SOUND_UPDATE` and stop-all.
    active_sound_channels: HashMap<u16, ActiveSoundChannel>,
    /// Monotonic generation per sound channel to cancel stale async transcodes after stop/overwrite.
    sound_channel_gen: HashMap<u16, u64>,
    next_sound_gen: u64,

    pending_prompts: HashMap<i32, PendingPromptKind>,
    next_prompt_id: i32,

    /// Most recent click `(dm_id, button_code, timestamp)` for 250ms `DblClick` synthesis.
    last_click: Option<(u32, u8, Instant)>,

    repeating_verbs: HashMap<i32, (String, ClientObjectReference)>,
    repeating_commands: HashSet<String>,
    skipped_winset_controls: HashSet<String>,
    /// Dynamically opened windows/cloned windows/created macros for safe DMF `winset` filtering.
    dynamic_winset_controls: HashSet<String>,

    /// Reusable per-tick scratch buffers to avoid steady-state allocations on delta ticks.
    scratch_keep_ids: HashSet<u32>,
    scratch_dirty_turfs: HashSet<(i32, i32)>,
    scratch_dirty_movables: Vec<(u32, bool)>,
    scratch_dirty_client_images: Vec<u32>,
    scratch_dirty_screens: Vec<u32>,
    scratch_release_ids: Vec<u32>,
}

impl ClientSession {
    fn new(
        conn: u64,
        rx: Receiver<WsPayload>,
        icon_size: (i32, i32),
        default_view: (i32, i32),
    ) -> Self {
        Self {
            conn,
            rx,
            atoms: HashMap::new(),
            screen: HashMap::new(),
            active_turfs: HashMap::new(),
            turf_coords_to_obj: HashMap::new(),
            active_turf_coords: HashSet::new(),
            trailing_turfs: HashMap::new(),
            trailing_movables: HashMap::new(),
            placeholder_tile: None,
            active_client_images: HashMap::new(),
            active_standalone_images: HashMap::new(),
            active_vis_entities: HashSet::new(),
            entity_key_to_net: HashMap::new(),
            net_entity_to_obj: HashMap::new(),
            next_net_entity: FIRST_DYNAMIC_NET_ENTITY, // 1..9999 reserved for Map/Grid/Eye infra entities
            last_cx: 1,
            last_cy: 1,
            last_cz: 1,
            last_eye_dm_id: 0,
            last_eye_rendered_as_entity3: false,
            icon_size,
            last_view: default_view,
            show_popup_menus: true,
            cursor_resource: 0,
            pending_animations: Vec::new(),
            pending_flicks: Vec::new(),
            active_sound_channels: HashMap::new(),
            sound_channel_gen: HashMap::new(),
            next_sound_gen: 1,
            pending_prompts: HashMap::new(),
            next_prompt_id: 1,
            last_click: None,
            repeating_verbs: HashMap::new(),
            repeating_commands: HashSet::new(),
            skipped_winset_controls: HashSet::new(),
            dynamic_winset_controls: HashSet::new(),
            scratch_keep_ids: HashSet::new(),
            scratch_dirty_turfs: HashSet::new(),
            scratch_dirty_movables: Vec::new(),
            scratch_dirty_client_images: Vec::new(),
            scratch_dirty_screens: Vec::new(),
            scratch_release_ids: Vec::new(),
        }
    }

    fn bump_sound_channel_gen(&mut self, channel: u16) -> u64 {
        let g = self.next_sound_gen;
        self.next_sound_gen = self.next_sound_gen.wrapping_add(1).max(1);
        if channel != 0 {
            self.sound_channel_gen.insert(channel, g);
        }
        g
    }

    fn invalidate_all_sound_channels(&mut self) {
        self.next_sound_gen = self.next_sound_gen.wrapping_add(1).max(1);
        self.sound_channel_gen.clear();
    }

    fn alloc_net_entity(&mut self, key: SceneEntityKey, dm_id: u32) -> i32 {
        if let Some(&existing) = self.entity_key_to_net.get(&key) {
            self.net_entity_to_obj.insert(existing, dm_id);
            return existing;
        }
        let id = self.next_net_entity;
        self.next_net_entity = self
            .next_net_entity
            .saturating_add(1)
            .max(FIRST_DYNAMIC_NET_ENTITY);
        self.entity_key_to_net.insert(key, id);
        self.net_entity_to_obj.insert(id, dm_id);
        id
    }

    fn alloc_prompt_id(&mut self) -> i32 {
        let id = self.next_prompt_id;
        self.next_prompt_id = self.next_prompt_id.wrapping_add(1).max(1);
        id
    }

    fn resolve_client_ref(&self, r: &ClientObjectReference) -> Option<u32> {
        match r.ref_type {
            ClientObjectRefType::Entity => {
                if r.entity == 3 && self.last_eye_rendered_as_entity3 && self.last_eye_dm_id != 0 {
                    return Some(self.last_eye_dm_id);
                }
                self.net_entity_to_obj.get(&r.entity).copied()
            }
            ClientObjectRefType::Turf => {
                let z = if r.turf_z > 0 { r.turf_z } else { self.last_cz };
                self.turf_coords_to_obj
                    .get(&(r.turf_x, r.turf_y, z))
                    .or_else(|| self.turf_coords_to_obj.get(&(r.turf_x, r.turf_y, self.last_cz)))
                    .copied()
            }
            ClientObjectRefType::Client => None,
        }
    }

    fn resolve_dm_id_to_client_ref(&self, dm_id: u32) -> Option<ClientObjectReference> {
        if dm_id == 0 {
            return None;
        }
        if let Some(&net_id) = self.entity_key_to_net.get(&SceneEntityKey::Atom(dm_id)) {
            return Some(ClientObjectReference::entity(net_id));
        }
        if dm_id == self.last_eye_dm_id && self.last_eye_rendered_as_entity3 {
            return Some(ClientObjectReference::entity(3));
        }
        if let Some(&net_id) = self
            .entity_key_to_net
            .get(&SceneEntityKey::ClientImage(dm_id))
        {
            return Some(ClientObjectReference::entity(net_id));
        }
        if let Some(&net_id) = self
            .entity_key_to_net
            .get(&SceneEntityKey::StandaloneImage(dm_id))
        {
            return Some(ClientObjectReference::entity(net_id));
        }
        if let Some(&net_id) = self.entity_key_to_net.get(&SceneEntityKey::Screen(dm_id)) {
            return Some(ClientObjectReference::entity(net_id));
        }
        self.turf_coords_to_obj
            .iter()
            .find_map(|(&(x, y, z), &tid)| {
                (tid == dm_id).then_some(ClientObjectReference::turf(x, y, z))
            })
    }
}

/// Borrowed view over a wire atom row `[id, x, y, rank, name, app_json, (glide), (loc, anchor_x, anchor_y, mouse, [loc_plane])]`
/// with zero `serde_json::Value` cloning.
struct BorrowedAtomRow<'a> {
    id: u32,
    x: i32,
    y: i32,
    rank: u8,
    name: &'a str,
    app: &'a Json,
    glide: f32,
    is_image: bool,
    image_loc_id: Option<u32>,
    image_anchor_x: f32,
    image_anchor_y: f32,
    image_mouse: Option<u8>,
    image_loc_plane: Option<i32>,
}

fn borrow_atom_row(val: &Json) -> Option<BorrowedAtomRow<'_>> {
    let arr = val.as_array()?;
    if arr.len() < 6 {
        return None;
    }
    let id = u32::try_from(arr[0].as_u64()?).ok()?;
    let x = arr[1].as_i64()? as i32;
    let y = arr[2].as_i64()? as i32;
    let rank = arr[3].as_u64().unwrap_or(1) as u8;
    let name = arr[4].as_str().unwrap_or("");
    let app = &arr[5];
    let glide = arr.get(6).and_then(Json::as_f64).unwrap_or(0.0) as f32;
    let (is_image, image_loc_id, image_anchor_x, image_anchor_y, image_mouse, image_loc_plane) =
        if arr.len() >= 8 {
            let loc_id = arr
                .get(7)
                .and_then(Json::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n != 0);
            let anchor_x = json_num_f32(arr.get(8)).unwrap_or(0.0);
            let anchor_y = json_num_f32(arr.get(9)).unwrap_or(0.0);
            let mouse = json_num_u8(arr.get(10)).map(|m| m.min(2));
            let loc_plane = json_num_i32(arr.get(11));
            (true, loc_id, anchor_x, anchor_y, mouse, loc_plane)
        } else if json_truthy(app.get("img")) {
            let loc_id = app
                .get("loc")
                .and_then(Json::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n != 0);
            (true, loc_id, 0.0, 0.0, None, None)
        } else {
            (false, None, 0.0, 0.0, None, None)
        };
    Some(BorrowedAtomRow {
        id,
        x,
        y,
        rank,
        name,
        app,
        glide,
        is_image,
        image_loc_id,
        image_anchor_x,
        image_anchor_y,
        image_mouse,
        image_loc_plane,
    })
}

/// Borrowed view over a wire screen row `[id, screen_loc, name, app_json]`
/// with zero `serde_json::Value` cloning.
struct BorrowedScreenRow<'a> {
    id: u32,
    screen_loc: &'a str,
    name: &'a str,
    app: &'a Json,
}

fn borrow_screen_row(val: &Json) -> Option<BorrowedScreenRow<'_>> {
    let arr = val.as_array()?;
    if arr.len() < 4 {
        return None;
    }
    let id = u32::try_from(arr[0].as_u64()?).ok()?;
    let screen_loc = arr[1].as_str().unwrap_or("");
    let name = arr[2].as_str().unwrap_or("");
    let app = &arr[3];
    Some(BorrowedScreenRow {
        id,
        screen_loc,
        name,
        app,
    })
}

fn screen_loc_depends_on_view_dims(loc: &ScreenLocation) -> bool {
    loc.range.as_ref().is_some_and(|end| {
        loc.horizontal_anchor != end.horizontal_anchor
            || loc.vertical_anchor != end.vertical_anchor
    })
}

// ============================================================================
// Adapter Thread & Handle
// ============================================================================

/// Live world metadata pushed periodically into [`Ss14Handle::update_status`].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Ss14LiveStatus<'a> {
    pub name: &'a str,
    pub players: u32,
    pub map: Option<&'a str>,
    pub round_id: Option<u32>,
    pub run_level: u8,
}

/// Live handle to the running SS14/OpenDream background session thread.
pub(crate) struct Ss14Handle {
    local_addr: SocketAddr,
    status: Arc<std::sync::RwLock<Ss14StatusSnapshot>>,
    explicit_server_name: Option<String>,
    server_pub_key_b64: String,
    auth_mode: AuthMode,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Ss14Handle {
    /// Bound shared TCP+UDP socket address.
    #[allow(dead_code)]
    pub(crate) fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Update the live server status snapshot served on `/status` and `/info`.
    /// An explicitly configured `--server-name` / `DMRUN_SERVER_NAME` takes
    /// precedence over DM's `world.name`.
    pub(crate) fn update_status(&self, live: Ss14LiveStatus<'_>) {
        let mut guard = match self.status.write() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(explicit) = self
            .explicit_server_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            guard.name = explicit.to_string();
        } else if !live.name.trim().is_empty() {
            guard.name = live.name.to_string();
        }
        guard.players = live.players;
        if let Some(m) = live.map.map(str::trim).filter(|s| !s.is_empty()) {
            guard.map = Some(m.to_string());
        }
        if live.round_id.is_some() {
            guard.round_id = live.round_id;
        }
        let prev_level = guard.run_level;
        guard.run_level = live.run_level;
        if live.run_level == 0 {
            guard.round_start_time = None;
        } else if live.run_level == 1 && (prev_level != 1 || guard.round_start_time.is_none()) {
            guard.round_start_time = Some(now_utc_iso8601());
        }
        guard.server_pub_key_b64 = self.server_pub_key_b64.clone();
        guard.auth_mode = self.auth_mode;
    }

    /// Gracefully stop the SS14 server thread, disconnect peers, and close sockets.
    pub(crate) fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Ss14Handle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Start the SS14/OpenDream HTTP+UDP listener and background bridge thread.
pub(crate) fn spawn(
    cfg: Ss14RuntimeConfig,
    net_tx: Sender<NetEvent>,
    next_conn: Arc<AtomicU64>,
) -> Result<Ss14Handle> {
    let data_dir = cfg
        .cli
        .data_dir
        .clone()
        .unwrap_or_else(|| cfg.dme_dir.join("data").join("ss14"));
    let reserved_ckeys = load_reserved_ckeys(&cfg.dme_dir);
    let account_store = Ss14AccountStore::open_with_options(
        &data_dir,
        cfg.cli.auth_mode,
        cfg.cli.ckey_policy,
        reserved_ckeys,
    )?;

    let static_resources = if cfg.cli.preload_rsc {
        let scanned = scan_static_resources(&cfg.rsc_root, &cfg.declared_resources);
        let total_bytes: usize = scanned.iter().map(|(_, _, b)| b.len()).sum();
        eprintln!(
            "[ss14] preloaded {} static DM resource(s) ({:.2} MiB) into ACZ Rsc/<id> manifest",
            scanned.len(),
            total_bytes as f64 / (1024.0 * 1024.0),
        );
        scanned
    } else {
        Vec::new()
    };

    let explicit_server_name = cfg
        .explicit_server_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let initial_name = explicit_server_name
        .as_deref()
        .or_else(|| {
            let trimmed = cfg.server_name.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        })
        .unwrap_or("DMRun Server");

    let mut server_cfg = Ss14ServerConfig::new(cfg.bind_ip, cfg.cli.port, &cfg.cli.client_pack);
    server_cfg.auth_mode = cfg.cli.auth_mode;
    server_cfg.auth_server_url = cfg.cli.auth_server_url.clone();
    server_cfg.hub_urls = cfg.cli.hub_urls.clone();
    server_cfg.public_address = cfg.cli.public_address.clone();
    server_cfg.tick_rate = cfg.tick_rate.max(1);
    server_cfg.max_peers = cfg.max_players.max(1);
    server_cfg.icon_size = cfg.icon_size.0.max(1);
    server_cfg.default_view = (
        (cfg.default_view.0 * 2 + 1).clamp(1, MAX_VIEW_DIMENSION),
        (cfg.default_view.1 * 2 + 1).clamp(1, MAX_VIEW_DIMENSION),
    );
    server_cfg.dmf_source = cfg.dmf_source.clone();
    server_cfg.initial_verbs = cfg.verb_catalog.initial_verbs.clone();
    server_cfg.static_resources = static_resources;
    server_cfg.status = Ss14StatusSnapshot::new(initial_name, "");
    server_cfg.status.soft_max_players = cfg.max_players.min(u32::MAX as usize) as u32;
    server_cfg.status.tags = cfg.cli.tags.clone();
    server_cfg.status.desc = cfg.cli.desc.clone();
    server_cfg.status.map = cfg
        .initial_map
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    server_cfg.status.round_id = cfg.initial_round_id;
    server_cfg.status.run_level = cfg.initial_run_level;
    server_cfg.status.round_start_time = (cfg.initial_run_level == 1).then(now_utc_iso8601);

    let default_view = server_cfg.default_view;
    let server = Ss14Server::start(server_cfg)?;
    let local_addr = server.local_addr();
    let status = Arc::clone(server.status());
    let server_pub_key_b64 = server.keypair().public_key_b64();
    let auth_mode = cfg.cli.auth_mode;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let rsc_root = cfg.rsc_root;
    let dme_dir = cfg.dme_dir;
    let rsc_cache = cfg.rsc_cache;
    let web_icons = cfg.web_icons;
    let dmf_controls = extract_dmf_controls(cfg.dmf_source.as_deref());
    let verb_catalog = cfg.verb_catalog;
    let icon_size = (cfg.icon_size.0.max(1), cfg.icon_size.1.max(1));
    let tick_interval = Duration::from_secs_f64(1.0 / f64::from(cfg.tick_rate.max(1)));

    let join = thread::Builder::new()
        .name("dmrun-ss14".into())
        .spawn(move || {
            run_bridge_loop(
                server,
                account_store,
                rsc_root,
                dme_dir,
                rsc_cache,
                web_icons,
                dmf_controls,
                verb_catalog,
                icon_size,
                default_view,
                tick_interval,
                net_tx,
                next_conn,
                stop_flag,
            );
        })
        .context("spawn dmrun-ss14 bridge thread")?;

    Ok(Ss14Handle {
        local_addr,
        status,
        explicit_server_name,
        server_pub_key_b64,
        auth_mode,
        stop,
        join: Some(join),
    })
}

/// Extract all lowercased window, control, macro-set, macro-elem, and menu IDs
/// declared in a parsed BYOND `.dmf` skin so `sanitize_winset` can safely filter
/// phantom TG theme targets (`info.*`, `emotes.*`, `chat.*`, `character.*`) that
/// are absent from the active DMF skin.
fn extract_dmf_controls(dmf_source: Option<&str>) -> Option<HashSet<String>> {
    let raw = dmf_source?.trim();
    if raw.is_empty() {
        return None;
    }
    let parsed = crate::skin::parse(raw).ok()?;
    let mut controls: HashSet<String> = crate::skin::collect_controls(&parsed)
        .into_keys()
        .collect();
    for section_key in ["macros", "menus"] {
        if let Some(sections) = parsed.get(section_key).and_then(Json::as_object) {
            for (sec_name, sec_val) in sections {
                let sec_lower = sec_name.to_ascii_lowercase();
                if !sec_lower.is_empty() {
                    controls.insert(sec_lower.clone());
                }
                if let Some(elems) = sec_val.get("elems").and_then(Json::as_array) {
                    for elem in elems {
                        if let Some(id) = elem.get("id").and_then(Json::as_str) {
                            let id_lower = id.to_ascii_lowercase();
                            if !id_lower.is_empty() {
                                controls.insert(id_lower.clone());
                                if !sec_lower.is_empty() {
                                    controls.insert(format!("{sec_lower}.{id_lower}"));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    (!controls.is_empty()).then_some(controls)
}

#[allow(clippy::too_many_arguments)]
fn run_bridge_loop(
    mut server: Ss14Server,
    mut account_store: Ss14AccountStore,
    rsc_root: PathBuf,
    dme_dir: PathBuf,
    rsc_cache: RscCache,
    web_icons: WebIcons,
    dmf_controls: Option<HashSet<String>>,
    verb_catalog: WorldVerbCatalog,
    icon_size: (i32, i32),
    default_view: (i32, i32),
    tick_interval: Duration,
    net_tx: Sender<NetEvent>,
    next_conn: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
) {
    let mut sessions: HashMap<PeerId, ClientSession> = HashMap::new();
    let mut missing_resources: HashSet<String> = HashSet::new();
    let mut dyn_icon_cache = DynamicIconCache::new();
    let mut shared_app_cache = SharedAppearanceCache::default();
    let mut browse_rsc_cache: BrowseRscCache = HashMap::new();
    let mut audio_worker = AudioTranscodeWorker::spawn();
    let mut next_tick = Instant::now() + tick_interval;
    let mut last_gc = Instant::now();
    let mut last_burst_flush = Instant::now();
    let mut peer_ids: Vec<PeerId> = Vec::new();
    let mut disconnected_peers: Vec<(PeerId, &'static str)> = Vec::new();
    let mut peers_pending_flush: HashSet<PeerId> = HashSet::new();
    let mut batch: Vec<WsPayload> = Vec::with_capacity(64);
    let rsc_ctx = ResourceLookupCtx {
        rsc_root: &rsc_root,
        dme_dir: &dme_dir,
        rsc_cache: &rsc_cache,
        web_icons: &web_icons,
    };

    while !stop.load(Ordering::Acquire) {
        let mut did_work = false;

        // 0. Drain any completed async audio transcodes
        if audio_worker.drain_completed(&mut server, &mut sessions, &mut missing_resources) > 0 {
            did_work = true;
        }

        // 1. Poll Lidgren UDP packets & completed auth verifications
        let events = server.poll();
        if !events.is_empty() {
            did_work = true;
            for ev in events {
                if let Ss14ClientEvent::ResourceRefLookup { peer_id, reference } = ev {
                    let found = resolve_icon_resource(
                        &mut server,
                        &rsc_ctx,
                        &mut missing_resources,
                        &mut dyn_icon_cache,
                        &reference,
                    );
                    server.answer_resource_lookup(peer_id, reference, found);
                    continue;
                }
                handle_ss14_client_event(
                    ev,
                    &mut server,
                    &mut account_store,
                    &mut sessions,
                    &verb_catalog,
                    &net_tx,
                    &next_conn,
                    icon_size,
                    default_view,
                );
            }
        }

        // 2. Drain outbound DMRun payloads for every active SS14 client
        peer_ids.clear();
        peer_ids.extend(sessions.keys().copied());
        disconnected_peers.clear();
        for &peer_id in &peer_ids {
            batch.clear();
            let mut closed = false;
            if let Some(session) = sessions.get_mut(&peer_id) {
                for _ in 0..256 {
                    match session.rx.try_recv() {
                        Ok(payload) => batch.push(payload),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            closed = true;
                            break;
                        }
                    }
                }
            }
            if !batch.is_empty() {
                did_work = true;
                for payload in batch.drain(..) {
                    let should_close = handle_dmrun_outbound_payload_queued(
                        peer_id,
                        payload,
                        &mut server,
                        &mut sessions,
                        &rsc_ctx,
                        dmf_controls.as_ref(),
                        &verb_catalog,
                        &net_tx,
                        &mut missing_resources,
                        &mut dyn_icon_cache,
                        &mut shared_app_cache,
                        &mut browse_rsc_cache,
                        Some(&mut audio_worker),
                    );
                    if should_close {
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    peers_pending_flush.insert(peer_id);
                }
            }
            if closed {
                peers_pending_flush.remove(&peer_id);
                disconnected_peers.push((peer_id, "Disconnected by server"));
            }
        }

        for (peer_id, reason) in disconnected_peers.drain(..) {
            cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
            server.disconnect_peer(peer_id, reason);
        }

        // 3. Emit repeating held commands, flush ECS MsgState diffs, animations, flicks, and GC at fixed-step tick cadence
        let now = Instant::now();
        if now >= next_tick {
            if now.saturating_duration_since(next_tick) > tick_interval.saturating_mul(2) {
                next_tick = now + tick_interval;
            } else {
                next_tick += tick_interval;
            }
            for session in sessions.values() {
                for (name, src) in session.repeating_verbs.values() {
                    dispatch_verb_to_dmrun(session, src, name, &[], &verb_catalog, &net_tx);
                }
                for cmd in &session.repeating_commands {
                    emit_command_text_to_dmrun(session.conn, cmd, &net_tx);
                }
            }
            let mut queued_any = false;
            match server.queue_all_states() {
                Ok(n) if n > 0 => {
                    did_work = true;
                    queued_any = true;
                }
                Ok(_) => {}
                Err(e) => eprintln!("[ss14] queue_all_states error: {e:#}"),
            }
            // Emit queued BYOND `animate()` & `flick()` events strictly AFTER `MsgState`
            // so all newly spawned target entities/screen objects exist on the client first,
            // packing state + coalesced appearances + animations + flicks into one MTU flush.
            if queue_all_pending_animations(&mut server, &mut sessions) > 0 {
                did_work = true;
                queued_any = true;
            }
            if queue_all_pending_flicks(&mut server, &mut sessions) > 0 {
                did_work = true;
                queued_any = true;
            }
            if queued_any || !peers_pending_flush.is_empty() {
                server.flush_all_peers();
                peers_pending_flush.clear();
                last_burst_flush = now;
            }
            shared_app_cache.clear_tick_parsed();
            // 4. Periodic appearance refcount GC sweep strictly INSIDE the tick block
            //    after `flush_all_states()`, `flush_all_pending_animations()`, and `flush_all_pending_flicks()`
            //    so newly interned appearances are never raced against un-flushed state!
            if now.saturating_duration_since(last_gc) >= APPEARANCE_GC_INTERVAL {
                last_gc = now;
                if let Err(e) = server.sweep_unused_appearances() {
                    eprintln!("[ss14] sweep_unused_appearances error: {e:#}");
                }
            }
        } else if !peers_pending_flush.is_empty()
            && (!did_work || now.saturating_duration_since(last_burst_flush) >= Duration::from_millis(2))
        {
            for pid in peers_pending_flush.drain() {
                server.flush_peer_now(pid);
            }
            last_burst_flush = now;
        }

        if !did_work {
            let sleep_dur = next_tick
                .saturating_duration_since(Instant::now())
                .min(LOOP_IDLE_SLEEP);
            if !sleep_dur.is_zero() {
                thread::sleep(sleep_dur);
            }
        }
    }

    // Graceful shutdown: notify DMRun world of any remaining peers before closing server.
    let remaining: Vec<PeerId> = sessions.keys().copied().collect();
    for peer_id in remaining {
        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, true);
    }
    drop(audio_worker);
    drop(account_store);
    server.shutdown();
}

fn queue_peer_animations(
    peer_id: PeerId,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
) -> usize {
    let Some(session) = sessions.get_mut(&peer_id) else {
        return 0;
    };
    if session.pending_animations.is_empty() {
        return 0;
    }
    let queued = std::mem::take(&mut session.pending_animations);
    let mut live: Vec<AnimationEvent> = Vec::with_capacity(queued.len());
    let mut release_ids: Vec<u32> = Vec::with_capacity(queued.len());
    for ev in queued {
        release_ids.push(ev.target_appearance_id);
        // Skip animations targeting an entity that was already evicted before flush.
        let target_alive = ev.turf_id.is_some()
            || (ev.entity == 3 && session.last_eye_rendered_as_entity3)
            || session.net_entity_to_obj.contains_key(&ev.entity);
        if target_alive {
            live.push(ev);
        }
    }
    let sent = if !live.is_empty() {
        server.queue_animations(peer_id, &live).unwrap_or(0)
    } else {
        0
    };
    // Release the queue pins acquired when pushing onto `pending_animations`.
    for app_id in release_ids {
        server.release_appearance(app_id);
    }
    sent
}

#[cfg(test)]
fn flush_peer_animations(
    peer_id: PeerId,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
) -> usize {
    let sent = queue_peer_animations(peer_id, server, sessions);
    if sent > 0 {
        server.flush_peer_now(peer_id);
    }
    sent
}

fn queue_all_pending_animations(
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
) -> usize {
    let peer_ids: Vec<PeerId> = sessions
        .iter()
        .filter(|(_, s)| !s.pending_animations.is_empty())
        .map(|(&pid, _)| pid)
        .collect();
    let mut total = 0usize;
    for peer_id in peer_ids {
        total += queue_peer_animations(peer_id, server, sessions);
    }
    total
}

fn queue_peer_flicks(
    peer_id: PeerId,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
) -> usize {
    let Some(session) = sessions.get_mut(&peer_id) else {
        return 0;
    };
    if session.pending_flicks.is_empty() {
        return 0;
    }
    let queued = std::mem::take(&mut session.pending_flicks);
    let mut live: Vec<FlickEvent> = Vec::with_capacity(queued.len());
    for flick in queued {
        let Some(client_ref) = session.resolve_dm_id_to_client_ref(flick.dm_id) else {
            continue;
        };
        live.push(FlickEvent {
            client_ref,
            icon_id: flick.icon_id,
            icon_state: flick.icon_state,
        });
    }
    if !live.is_empty() {
        server.queue_flicks(peer_id, &live).unwrap_or(0)
    } else {
        0
    }
}

fn queue_all_pending_flicks(
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
) -> usize {
    let peer_ids: Vec<PeerId> = sessions
        .iter()
        .filter(|(_, s)| !s.pending_flicks.is_empty())
        .map(|(&pid, _)| pid)
        .collect();
    let mut total = 0usize;
    for peer_id in peer_ids {
        total += queue_peer_flicks(peer_id, server, sessions);
    }
    total
}

#[cfg(test)]
fn flush_all_pending_flicks(
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
) -> usize {
    let total = queue_all_pending_flicks(server, sessions);
    if total > 0 {
        server.flush_all_peers();
    }
    total
}

fn cleanup_session(
    peer_id: PeerId,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    net_tx: &Sender<NetEvent>,
    send_disconnect_to_vm: bool,
) {
    if let Some(session) = sessions.remove(&peer_id) {
        for (_, row) in session.atoms {
            for id in row.cached.held_ids {
                server.release_appearance(id);
            }
            for id in row.cached.anim_held_ids {
                server.release_appearance(id);
            }
            for id in row.cached.particle_held_ids {
                server.release_appearance(id);
            }
            if let Some(id) = row.standalone_app_id {
                server.release_appearance(id);
            }
        }
        for (_, row) in session.screen {
            for id in row.cached.held_ids {
                server.release_appearance(id);
            }
            for id in row.cached.anim_held_ids {
                server.release_appearance(id);
            }
            for id in row.cached.particle_held_ids {
                server.release_appearance(id);
            }
        }
        for ev in session.pending_animations {
            server.release_appearance(ev.target_appearance_id);
        }
        for (_, tt) in session.trailing_turfs {
            for id in tt.held_ids {
                server.release_appearance(id);
            }
        }
        for (_, tm) in session.trailing_movables {
            for id in tm.held_ids {
                server.release_appearance(id);
            }
        }
        if let Some((_, _, pid)) = session.placeholder_tile {
            server.release_appearance(pid);
        }
        if send_disconnect_to_vm {
            let _ = net_tx.send(NetEvent::Disconnect { conn: session.conn });
        }
    }
}

// ============================================================================
// Inbound SS14 Client Event -> DMRun NetEvent::Input Translation
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn handle_ss14_client_event(
    event: Ss14ClientEvent,
    server: &mut Ss14Server,
    account_store: &mut Ss14AccountStore,
    sessions: &mut HashMap<PeerId, ClientSession>,
    verb_catalog: &WorldVerbCatalog,
    net_tx: &Sender<NetEvent>,
    next_conn: &Arc<AtomicU64>,
    icon_size: (i32, i32),
    default_view: (i32, i32),
) {
    match event {
        Ss14ClientEvent::Joined {
            peer_id,
            username,
            user_id,
            ip,
            auth_verified,
            hwids: _,
        } => {
            let (display_key, _ckey, cid) =
                account_store.resolve_identity(user_id, &username, auth_verified);
            let conn = next_conn.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = channel();
            let out = WsOut::from_ss14(tx, auth_verified);
            sessions.insert(
                peer_id,
                ClientSession::new(conn, rx, icon_size, default_view),
            );
            let login = Login {
                key: display_key,
                locale: "en".to_string(),
                token: String::new(),
                cid,
                address: ip.to_string(),
                view_delta: true,
            };
            let _ = net_tx.send(NetEvent::Connect { conn, login, out });
        }
        Ss14ClientEvent::Disconnected { peer_id, .. } => {
            cleanup_session(peer_id, server, sessions, net_tx, true);
        }
        Ss14ClientEvent::ResourceRefLookup { .. } => {} // Answered in run_bridge_loop
        Ss14ClientEvent::Topic { peer_id, query } => {
            if let Some(session) = sessions.get(&peer_id) {
                let text = json!({ "t": "topic", "href": query }).to_string();
                let _ = net_tx.send(NetEvent::Input {
                    conn: session.conn,
                    text,
                });
            }
        }
        Ss14ClientEvent::SelectStatPanel {
            peer_id,
            stat_panel,
        } => {
            if let Some(session) = sessions.get(&peer_id) {
                let text = json!({ "t": "statpanel", "name": stat_panel }).to_string();
                let _ = net_tx.send(NetEvent::Input {
                    conn: session.conn,
                    text,
                });
            }
        }
        Ss14ClientEvent::PromptResponse {
            peer_id,
            prompt_id,
            value,
        } => {
            let Some(session) = sessions.get_mut(&peer_id) else {
                return;
            };
            let Some(pending) = session.pending_prompts.remove(&prompt_id) else {
                return;
            };
            match pending {
                PendingPromptKind::Prompt {
                    dm_id,
                    kind,
                    choices,
                } => {
                    let json_val = if kind == "list" {
                        match &value {
                            PromptValue::Num(n) if n.is_finite() && *n >= 0.0 => {
                                let idx = n.round() as usize;
                                choices
                                    .get(idx)
                                    .cloned()
                                    .map(Json::String)
                                    .unwrap_or(Json::Null)
                            }
                            PromptValue::Text(s) | PromptValue::Message(s) => {
                                Json::String(s.clone())
                            }
                            _ => Json::Null,
                        }
                    } else {
                        prompt_value_to_dmrun_json(&value, &kind)
                    };
                    let text = json!({
                        "t": "prompt_reply",
                        "id": dm_id,
                        "value": json_val,
                    })
                    .to_string();
                    let _ = net_tx.send(NetEvent::Input {
                        conn: session.conn,
                        text,
                    });
                }
                PendingPromptKind::WinGet {
                    dm_id,
                    controls,
                    props,
                } => {
                    let raw_reply = match value {
                        PromptValue::Text(s) | PromptValue::Message(s) => s,
                        PromptValue::Num(n) => format_f32_compact(n),
                        PromptValue::Null => String::new(),
                        PromptValue::Color([r, g, b, _]) => {
                            format!("#{r:02x}{g:02x}{b:02x}")
                        }
                    };
                    let values = parse_winget_response_map(&controls, &props, &raw_reply);
                    let text = json!({
                        "t": "winget_reply",
                        "id": dm_id,
                        "values": values,
                    })
                    .to_string();
                    let _ = net_tx.send(NetEvent::Input {
                        conn: session.conn,
                        text,
                    });
                }
                PendingPromptKind::WinExists { dm_id } => {
                    let raw_reply = match value {
                        PromptValue::Text(s) => s,
                        _ => String::new(),
                    };
                    let mut values = serde_json::Map::new();
                    values.insert("exists".into(), Json::String(raw_reply));
                    let text = json!({
                        "t": "winget_reply",
                        "id": dm_id,
                        "values": values,
                    })
                    .to_string();
                    let _ = net_tx.send(NetEvent::Input {
                        conn: session.conn,
                        text,
                    });
                }
            }
        }
        Ss14ClientEvent::SoundQueryResponse {
            peer_id,
            prompt_id,
            sounds,
        } => {
            let Some(session) = sessions.get_mut(&peer_id) else {
                return;
            };
            let Some(PendingPromptKind::WinGet { dm_id, .. }) =
                session.pending_prompts.remove(&prompt_id)
            else {
                return;
            };
            let sound_arr: Vec<Json> = sounds
                .into_iter()
                .map(|s| {
                    json!({
                        "file": s.file,
                        "channel": s.channel,
                        "repeat": s.repeat,
                        "offset": s.offset,
                        "len": s.length,
                    })
                })
                .collect();
            let text = json!({
                "t": "winget_reply",
                "id": dm_id,
                "values": { "sounds": sound_arr },
            })
            .to_string();
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text,
            });
        }
        Ss14ClientEvent::AtomClicked { peer_id, event } => {
            let Some(session) = sessions.get_mut(&peer_id) else {
                return;
            };
            let Some(dm_id) = session.resolve_client_ref(&event.clicked_atom) else {
                return;
            };
            let now = Instant::now();
            let btn = if event.params.right {
                2u8
            } else if event.params.middle {
                1u8
            } else {
                0u8
            };
            let is_double = session.last_click.is_some_and(|(prev_id, prev_btn, prev_at)| {
                prev_id == dm_id
                    && prev_btn == btn
                    && now.saturating_duration_since(prev_at) <= DBLCLICK_WINDOW
            });
            if is_double {
                session.last_click = None;
                let mut dbl = build_mouse_json("click", dm_id, &event.params);
                dbl["double"] = Json::Bool(true);
                let _ = net_tx.send(NetEvent::Input {
                    conn: session.conn,
                    text: dbl.to_string(),
                });
            } else {
                session.last_click = Some((dm_id, btn, now));
            }
            let text = build_mouse_json("click", dm_id, &event.params).to_string();
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text,
            });
        }
        Ss14ClientEvent::AtomDragged { peer_id, event } => {
            let Some(session) = sessions.get(&peer_id) else {
                return;
            };
            let Some(src_id) = session.resolve_client_ref(&event.src_atom) else {
                return;
            };
            let over_id = event
                .over_atom
                .as_ref()
                .and_then(|o| session.resolve_client_ref(o))
                .unwrap_or(0);
            let params = &event.params;
            // DMRun's `mouse_drop` requires an established `mouse_down` record on the client,
            // and `mouse_up` releases `vm.mouse_down` immediately after drop so it never leaks.
            let down = build_mouse_json("mouse_down", src_id, params).to_string();
            let drop_msg = build_mouse_json("mouse_drop", over_id, params).to_string();
            let up_msg = build_mouse_json("mouse_up", over_id, params).to_string();
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text: down,
            });
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text: drop_msg,
            });
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text: up_msg,
            });
        }
        Ss14ClientEvent::StatClicked { peer_id, event } => {
            let Some(session) = sessions.get(&peer_id) else {
                return;
            };
            if let Some(dm_id) = parse_atom_ref_id(&event.atom_ref) {
                let button = if event.params.right {
                    "right"
                } else if event.params.middle {
                    "middle"
                } else {
                    "left"
                };
                let text = json!({
                    "t": "stat_click",
                    "id": dm_id,
                    "button": button,
                    "right": event.params.right,
                    "middle": event.params.middle,
                    "shift": event.params.shift,
                    "ctrl": event.params.ctrl,
                    "alt": event.params.alt,
                })
                .to_string();
                let _ = net_tx.send(NetEvent::Input {
                    conn: session.conn,
                    text,
                });
            }
        }
        Ss14ClientEvent::MouseEntered { peer_id, event } => {
            if let Some(session) = sessions.get(&peer_id) {
                if let Some(dm_id) = session.resolve_client_ref(&event.atom) {
                    let text = build_mouse_json("mouse_entered", dm_id, &event.params).to_string();
                    let _ = net_tx.send(NetEvent::Input {
                        conn: session.conn,
                        text,
                    });
                }
            }
        }
        Ss14ClientEvent::MouseExited { peer_id, event } => {
            if let Some(session) = sessions.get(&peer_id) {
                if let Some(dm_id) = session.resolve_client_ref(&event.atom) {
                    let text = build_mouse_json("mouse_exited", dm_id, &event.params).to_string();
                    let _ = net_tx.send(NetEvent::Input {
                        conn: session.conn,
                        text,
                    });
                }
            }
        }
        Ss14ClientEvent::MouseMove { peer_id, event } => {
            if let Some(session) = sessions.get(&peer_id) {
                if let Some(dm_id) = session.resolve_client_ref(&event.atom) {
                    let text = build_mouse_json("mouse_move", dm_id, &event.params).to_string();
                    let _ = net_tx.send(NetEvent::Input {
                        conn: session.conn,
                        text,
                    });
                }
            }
        }
        Ss14ClientEvent::ExecuteVerb {
            peer_id,
            event,
            verb_name,
        } => {
            let Some(session) = sessions.get(&peer_id) else {
                return;
            };
            if let Some(name) = verb_name {
                dispatch_verb_to_dmrun(
                    session,
                    &event.src,
                    &name,
                    &event.arguments,
                    verb_catalog,
                    net_tx,
                );
            }
        }
        Ss14ClientEvent::RegisterRepeatVerb {
            peer_id,
            event,
            verb_name,
        } => {
            if let (Some(session), Some(name)) = (sessions.get_mut(&peer_id), verb_name) {
                // OpenDreamClient already sends `ExecuteVerb` on initial keypress; only
                // register `(name, src)` for subsequent ticks so keypresses never double-fire.
                session.repeating_verbs.insert(event.verb_id, (name, event.src));
            }
        }
        Ss14ClientEvent::UnregisterRepeatVerb { peer_id, event, .. } => {
            if let Some(session) = sessions.get_mut(&peer_id) {
                session.repeating_verbs.remove(&event.verb_id);
            }
        }
        Ss14ClientEvent::CommandRepeat {
            peer_id,
            start,
            command,
        } => {
            if let Some(session) = sessions.get_mut(&peer_id) {
                let cmd = command.trim().to_string();
                if start {
                    if !cmd.is_empty() {
                        emit_command_text_to_dmrun(session.conn, &cmd, net_tx);
                        session.repeating_commands.insert(cmd);
                    }
                } else {
                    session.repeating_commands.remove(&cmd);
                }
            }
        }
    }
}

fn build_mouse_json(kind: &str, dm_id: u32, params: &ClickParams) -> Json {
    let button = if params.right {
        "right"
    } else if params.middle {
        "middle"
    } else {
        "left"
    };
    let mut obj = json!({
        "t": kind,
        "id": dm_id,
        "button": button,
        "ix": params.icon_x,
        "iy": params.icon_y,
        "shift": params.shift,
        "ctrl": params.ctrl,
        "alt": params.alt,
        "control": "mapwindow.map",
    });
    if let Some(sl) = &params.screen_loc {
        obj["sl"] = Json::String(format_click_screen_loc(sl));
    }
    obj
}

fn direction_for_verb(verb: &str) -> Option<i32> {
    match verb.trim().to_ascii_lowercase().as_str() {
        ".north" | "north" => Some(1),
        ".south" | "south" => Some(2),
        ".east" | "east" => Some(4),
        ".west" | "west" => Some(8),
        ".northeast" | "northeast" => Some(5),
        ".southeast" | "southeast" => Some(6),
        ".northwest" | "northwest" => Some(9),
        ".southwest" | "southwest" => Some(10),
        _ => None,
    }
}

fn dispatch_verb_to_dmrun(
    session: &ClientSession,
    src: &ClientObjectReference,
    verb_name: &str,
    args: &[VerbArgValue],
    verb_catalog: &WorldVerbCatalog,
    net_tx: &Sender<NetEvent>,
) {
    if src.ref_type != ClientObjectRefType::Client {
        if let Some(dm_id) = session.resolve_client_ref(src) {
            let proc_name = verb_catalog.proc_name_for(verb_name);
            let mut payload = json!({
                "t": "invoke_obj_verb",
                "id": dm_id,
                "proc": proc_name,
            });
            if !args.is_empty() {
                let raw_args: Vec<String> = args
                    .iter()
                    .map(|a| format_verb_arg_raw(session, a))
                    .collect();
                payload["args"] = json!(raw_args);
            }
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text: payload.to_string(),
            });
            return;
        }
    }
    emit_verb_to_dmrun(session, verb_name, args, net_tx);
}

fn emit_verb_to_dmrun(
    session: &ClientSession,
    verb_name: &str,
    args: &[VerbArgValue],
    net_tx: &Sender<NetEvent>,
) {
    let cmd_name = verb_name.trim().replace(' ', "-");
    if args.is_empty() {
        if let Some(dir) = direction_for_verb(&cmd_name) {
            let text = json!({ "t": "move", "dir": dir }).to_string();
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text,
            });
            return;
        }
    }
    let mut line = cmd_name;
    for arg in args {
        let formatted = format_verb_arg(session, arg);
        line.push(' ');
        line.push_str(&formatted);
    }
    emit_command_text_to_dmrun(session.conn, &line, net_tx);
}

fn emit_command_text_to_dmrun(conn: u64, command: &str, net_tx: &Sender<NetEvent>) {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return;
    }
    if !trimmed.contains(' ') {
        if let Some(dir) = direction_for_verb(trimmed) {
            let text = json!({ "t": "move", "dir": dir }).to_string();
            let _ = net_tx.send(NetEvent::Input { conn, text });
            return;
        }
    }
    let text = json!({ "t": "command", "text": trimmed }).to_string();
    let _ = net_tx.send(NetEvent::Input { conn, text });
}

fn format_verb_arg(session: &ClientSession, arg: &VerbArgValue) -> String {
    match arg {
        VerbArgValue::Null => "\"\"".to_string(),
        VerbArgValue::String(s) => {
            // OpenDreamClient's `RunCommand` may retain literal surrounding quotes
            // on macro arguments like `KeyDown "W" ...`. Unwrap once and re-quote
            // cleanly when empty or containing whitespace so positional args never shift.
            let inner = s
                .strip_prefix('"')
                .and_then(|r| r.strip_suffix('"'))
                .unwrap_or(s);
            if inner.is_empty() || inner.contains(char::is_whitespace) || inner.contains('"') {
                format!("\"{}\"", inner.replace('"', ""))
            } else {
                inner.to_string()
            }
        }
        VerbArgValue::Int(v) => v.to_string(),
        VerbArgValue::Float(v) => format_f32_compact(*v),
        VerbArgValue::Double(v) => format_f64_compact(*v),
        VerbArgValue::Bool(v) => if *v { "1" } else { "0" }.to_string(),
        VerbArgValue::Color([r, g, b, _]) => format!(
            "#{:02x}{:02x}{:02x}",
            (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (b.clamp(0.0, 1.0) * 255.0).round() as u8,
        ),
        VerbArgValue::ObjectRef(r) => session
            .resolve_client_ref(r)
            .map(|id| format!("[0x{id:x}]"))
            .unwrap_or_else(|| "\"\"".to_string()),
    }
}

/// Unquoted argument formatting for structured JSON `"args"` arrays on `"invoke_obj_verb"`.
fn format_verb_arg_raw(session: &ClientSession, arg: &VerbArgValue) -> String {
    match arg {
        VerbArgValue::Null => String::new(),
        VerbArgValue::String(s) => s
            .strip_prefix('"')
            .and_then(|r| r.strip_suffix('"'))
            .unwrap_or(s)
            .to_string(),
        VerbArgValue::Int(v) => v.to_string(),
        VerbArgValue::Float(v) => format_f32_compact(*v),
        VerbArgValue::Double(v) => format_f64_compact(*v),
        VerbArgValue::Bool(v) => if *v { "1" } else { "0" }.to_string(),
        VerbArgValue::Color([r, g, b, _]) => format!(
            "#{:02x}{:02x}{:02x}",
            (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (b.clamp(0.0, 1.0) * 255.0).round() as u8,
        ),
        VerbArgValue::ObjectRef(r) => session
            .resolve_client_ref(r)
            .map(|id| format!("[0x{id:x}]"))
            .unwrap_or_default(),
    }
}

fn format_f32_compact(v: f32) -> String {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        format!("{}", v as i64)
    } else {
        v.to_string()
    }
}

fn format_f64_compact(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e12 {
        format!("{}", v as i64)
    } else {
        v.to_string()
    }
}

fn prompt_value_to_dmrun_json(value: &PromptValue, _kind: &str) -> Json {
    match value {
        PromptValue::Null => Json::Null,
        PromptValue::Text(s) | PromptValue::Message(s) => Json::String(s.clone()),
        PromptValue::Num(n) => Json::String(format_f32_compact(*n)),
        PromptValue::Color([r, g, b, _]) => Json::String(format!("#{r:02x}{g:02x}{b:02x}")),
    }
}

fn parse_winget_response_map(
    controls: &[String],
    props: &[String],
    raw: &str,
) -> serde_json::Map<String, Json> {
    let mut map = serde_json::Map::new();
    if controls.len() == 1
        && props.len() == 1
        && !controls[0].contains('*')
        && !controls[0].contains('?')
    {
        let expected_key = format!("{}.{}", controls[0], props[0]);
        if let Some((k, v)) = raw.split_once('=') {
            let kt = k.trim();
            if kt.eq_ignore_ascii_case(&props[0])
                || (!controls[0].is_empty() && kt.eq_ignore_ascii_case(&expected_key))
            {
                map.insert(expected_key, Json::String(v.trim().to_string()));
                return map;
            }
        }
        map.insert(expected_key, Json::String(raw.to_string()));
        return map;
    }
    for part in raw.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k.contains('.') {
            map.insert(k.to_string(), Json::String(v.to_string()));
        } else if let Some(ctrl) = controls.first() {
            map.insert(format!("{ctrl}.{k}"), Json::String(v.to_string()));
        }
    }
    map
}

fn parse_css_font_size_px(css: &str) -> Option<f32> {
    let lower = css.to_ascii_lowercase();
    let idx = lower.find("font-size")?;
    let after = &lower[idx + "font-size".len()..];
    let (_, val_part) = after.split_once(':')?;
    let token = val_part
        .split([';', '"', '\'', '}', '<', '>'])
        .next()?
        .trim();
    if let Some(num) = token.strip_suffix("px") {
        let n = num.trim().parse::<f32>().ok()?;
        return (n.is_finite() && n > 0.0).then_some(n.clamp(4.0, 128.0));
    }
    if let Some(num) = token.strip_suffix("pt") {
        let n = num.trim().parse::<f32>().ok()?;
        return (n.is_finite() && n > 0.0).then_some((n * 1.333_333_4).clamp(4.0, 128.0));
    }
    let n = token.parse::<f32>().ok()?;
    (n.is_finite() && n > 0.0).then_some(n.clamp(4.0, 128.0))
}

/// Fast server-side text bounding box estimator for `client.MeasureText(text, style, width)`
/// (used heavily by TG/TianGuan13 runechat), eliminating 5.1s DM coroutine stalls on SS14.
fn estimate_measure_text_size(text: &str, style: &str, max_width: f32) -> String {
    let font_px = parse_css_font_size_px(style)
        .or_else(|| parse_css_font_size_px(text))
        .unwrap_or(11.0);
    let line_height = (font_px * 1.25).ceil().max(1.0);

    // Strip HTML markup while preserving `<br>` / `<p>` line breaks and decoding common entities.
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                if tag.len() < 16 {
                    tag.push(tc.to_ascii_lowercase());
                }
            }
            let t = tag.trim();
            if t == "br"
                || t.starts_with("br ")
                || t.starts_with("br/")
                || t == "/p"
                || t == "/div"
            {
                plain.push('\n');
            }
        } else if ch == '&' {
            let mut ent = String::new();
            let mut found_semi = false;
            while let Some(&ec) = chars.peek() {
                if ec == ';' {
                    chars.next();
                    found_semi = true;
                    break;
                }
                if ec.is_whitespace() || ec == '<' || ent.len() >= 10 {
                    break;
                }
                ent.push(ec);
                chars.next();
            }
            if found_semi {
                match ent.as_str() {
                    "amp" => plain.push('&'),
                    "lt" => plain.push('<'),
                    "gt" => plain.push('>'),
                    "quot" => plain.push('"'),
                    "apos" | "#39" | "#x27" => plain.push('\''),
                    "nbsp" => plain.push(' '),
                    _ => plain.push(' '),
                }
            } else {
                plain.push('&');
                plain.push_str(&ent);
            }
        } else if ch != '\r' {
            plain.push(ch);
        }
    }

    if plain.trim().is_empty() {
        return "0x0".to_string();
    }

    let char_width = |c: char| -> f32 {
        if c == ' ' || c == '\t' {
            font_px * 0.35
        } else if c as u32 >= 0x1100 {
            // Full-width / CJK / emoji glyphs
            font_px * 1.05
        } else if matches!(c, 'i' | 'l' | 'I' | '1' | '.' | ',' | ':' | ';' | '\'' | '!' | '|') {
            font_px * 0.40
        } else {
            font_px * 0.58
        }
    };

    let wrap_w = if max_width.is_finite() && max_width > 0.0 {
        Some(max_width)
    } else {
        None
    };

    let mut max_line_w = 0.0f32;
    let mut line_count = 0usize;
    for raw_line in plain.split('\n') {
        line_count += 1;
        let mut cur_w = 0.0f32;
        if let Some(limit) = wrap_w {
            for word in raw_line.split_inclusive(|c: char| c.is_whitespace()) {
                let word_w: f32 = word.chars().map(char_width).sum();
                if cur_w > 0.0 && cur_w + word_w > limit {
                    max_line_w = max_line_w.max(cur_w);
                    line_count += 1;
                    cur_w = 0.0;
                }
                if word_w > limit {
                    for c in word.chars() {
                        let cw = char_width(c);
                        if cur_w > 0.0 && cur_w + cw > limit {
                            max_line_w = max_line_w.max(cur_w);
                            line_count += 1;
                            cur_w = cw;
                        } else {
                            cur_w += cw;
                        }
                    }
                } else {
                    cur_w += word_w;
                }
            }
        } else {
            cur_w = raw_line.chars().map(char_width).sum();
        }
        max_line_w = max_line_w.max(cur_w);
    }

    let final_w = match wrap_w {
        Some(limit) => max_line_w.min(limit).ceil().max(1.0) as i32,
        None => max_line_w.ceil().max(1.0) as i32,
    };
    let final_h = ((line_count.max(1) as f32) * line_height).ceil().max(1.0) as i32;
    format!("{final_w}x{final_h}")
}

fn parse_atom_ref_id(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if let Some(hex) = inner
            .strip_prefix("0x")
            .or_else(|| inner.strip_prefix("0X"))
        {
            return u32::from_str_radix(hex, 16).ok();
        }
    }
    trimmed.parse::<u32>().ok()
}

// ============================================================================
// Outbound DMRun WsPayload -> OpenDream SS14 Protocol Translation
// ============================================================================

/// Fast-path prefix check for high-frequency DMRun JSON payloads that have no
/// SS14 equivalent, skipping `serde_json::from_str` allocations completely.
fn is_ignored_dmrun_json(raw: &str) -> bool {
    let s = raw.trim_start();
    s.starts_with("{\"t\":\"clock\"")
        || s.starts_with("{\"t\":\"stats\"")
        || s.starts_with("{\"t\":\"server_stats\"")
        || s.starts_with("{\"t\":\"preload\"")
        || s.starts_with("{\"t\":\"map_format\"")
        || s.starts_with("{\"t\": \"clock\"")
        || s.starts_with("{\"t\": \"stats\"")
        || s.starts_with("{\"t\": \"server_stats\"")
        || s.starts_with("{\"t\": \"preload\"")
        || s.starts_with("{\"t\": \"map_format\"")
}

/// Returns `true` if this peer should be disconnected.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn handle_dmrun_outbound_payload(
    peer_id: PeerId,
    payload: WsPayload,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_ctx: &ResourceLookupCtx<'_>,
    dmf_controls: Option<&HashSet<String>>,
    verb_catalog: &WorldVerbCatalog,
    net_tx: &Sender<NetEvent>,
    missing_resources: &mut HashSet<String>,
    dyn_icon_cache: &mut DynamicIconCache,
    shared_app_cache: &mut SharedAppearanceCache,
    browse_rsc_cache: &mut BrowseRscCache,
    audio_worker: Option<&mut AudioTranscodeWorker>,
) -> bool {
    let should_close = handle_dmrun_outbound_payload_queued(
        peer_id,
        payload,
        server,
        sessions,
        rsc_ctx,
        dmf_controls,
        verb_catalog,
        net_tx,
        missing_resources,
        dyn_icon_cache,
        shared_app_cache,
        browse_rsc_cache,
        audio_worker,
    );
    if !should_close {
        server.flush_peer_now(peer_id);
    }
    should_close
}

#[allow(clippy::too_many_arguments)]
fn handle_dmrun_outbound_payload_queued(
    peer_id: PeerId,
    payload: WsPayload,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_ctx: &ResourceLookupCtx<'_>,
    dmf_controls: Option<&HashSet<String>>,
    verb_catalog: &WorldVerbCatalog,
    net_tx: &Sender<NetEvent>,
    missing_resources: &mut HashSet<String>,
    dyn_icon_cache: &mut DynamicIconCache,
    shared_app_cache: &mut SharedAppearanceCache,
    browse_rsc_cache: &mut BrowseRscCache,
    audio_worker: Option<&mut AudioTranscodeWorker>,
) -> bool {
    match payload {
        WsPayload::Ss14View(pkt) => {
            apply_ss14_view_packet(
                peer_id,
                &pkt,
                server,
                sessions,
                rsc_ctx,
                verb_catalog,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
            );
            false
        }
        WsPayload::Ss14BrowseResource { filename, data } => {
            if let Err(e) =
                send_deduped_browse_resource(server, peer_id, filename, data, browse_rsc_cache)
            {
                eprintln!("[ss14] send_browse_resource_shared error: {e:#}");
            }
            false
        }
        WsPayload::Json(raw) => {
            if raw == CLOSE {
                return true;
            }
            if is_ignored_dmrun_json(&raw) {
                return false;
            }
            let Ok(msg) = serde_json::from_str::<Json>(&raw) else {
                return false;
            };
            handle_dmrun_json_queued(
                peer_id,
                &msg,
                server,
                sessions,
                rsc_ctx,
                dmf_controls,
                verb_catalog,
                net_tx,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
                browse_rsc_cache,
                audio_worker,
            )
        }
        WsPayload::SharedJson(raw) => {
            if &*raw == CLOSE {
                return true;
            }
            if is_ignored_dmrun_json(&raw) {
                return false;
            }
            let Ok(msg) = serde_json::from_str::<Json>(&raw) else {
                return false;
            };
            handle_dmrun_json_queued(
                peer_id,
                &msg,
                server,
                sessions,
                rsc_ctx,
                dmf_controls,
                verb_catalog,
                net_tx,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
                browse_rsc_cache,
                audio_worker,
            )
        }
        WsPayload::Native(_, _)
        | WsPayload::NativeShared(_, _)
        | WsPayload::NativeBatch(_)
        | WsPayload::BrowserResource(_) => false,
    }
}

/// Compute BYOND inverse-distance spatial attenuation (`falloff` default `1.0`).
///
/// In BYOND `/sound`, `(x, y, z)` are relative 3D tile offsets from the listener
/// (`x` east/west, `y` vertical/Z-level, `z` north/south). Within `falloff` tiles,
/// attenuation is `1.0`; beyond `falloff`, volume scales by `falloff / distance`.
fn compute_spatial_sound_volume(
    base_volume: f32,
    x: f32,
    y: f32,
    z: f32,
    falloff: f32,
    status: i32,
) -> f32 {
    if (status & (byond_sound_status::MUTE | byond_sound_status::PAUSED)) != 0 {
        return 0.0;
    }
    let vol = base_volume.clamp(0.0, 100.0);
    if vol <= 0.0 {
        return 0.0;
    }
    if x == 0.0 && y == 0.0 && z == 0.0 {
        return vol;
    }
    let dist = (x * x + y * y + z * z).sqrt();
    if !dist.is_finite() || dist <= 0.0 {
        return vol;
    }
    let ref_dist = if falloff.is_finite() && falloff > 0.0 {
        falloff.max(0.1)
    } else {
        0.1
    };
    let atten = if dist <= ref_dist {
        1.0
    } else {
        (ref_dist / dist).clamp(0.0, 1.0)
    };
    (vol * atten).clamp(0.0, 100.0)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn handle_dmrun_json(
    peer_id: PeerId,
    msg: &Json,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_ctx: &ResourceLookupCtx<'_>,
    dmf_controls: Option<&HashSet<String>>,
    verb_catalog: &WorldVerbCatalog,
    net_tx: &Sender<NetEvent>,
    missing_resources: &mut HashSet<String>,
    dyn_icon_cache: &mut DynamicIconCache,
    shared_app_cache: &mut SharedAppearanceCache,
    browse_rsc_cache: &mut BrowseRscCache,
    audio_worker: Option<&mut AudioTranscodeWorker>,
) -> bool {
    let should_close = handle_dmrun_json_queued(
        peer_id,
        msg,
        server,
        sessions,
        rsc_ctx,
        dmf_controls,
        verb_catalog,
        net_tx,
        missing_resources,
        dyn_icon_cache,
        shared_app_cache,
        browse_rsc_cache,
        audio_worker,
    );
    if !should_close {
        server.flush_peer_now(peer_id);
    }
    should_close
}

#[allow(clippy::too_many_arguments)]
fn handle_dmrun_json_queued(
    peer_id: PeerId,
    msg: &Json,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_ctx: &ResourceLookupCtx<'_>,
    dmf_controls: Option<&HashSet<String>>,
    verb_catalog: &WorldVerbCatalog,
    net_tx: &Sender<NetEvent>,
    missing_resources: &mut HashSet<String>,
    dyn_icon_cache: &mut DynamicIconCache,
    shared_app_cache: &mut SharedAppearanceCache,
    browse_rsc_cache: &mut BrowseRscCache,
    audio_worker: Option<&mut AudioTranscodeWorker>,
) -> bool {
    let Some(kind) = msg.get("t").and_then(Json::as_str) else {
        return false;
    };
    match kind {
        "view" => {
            apply_view_message(
                peer_id,
                msg,
                false,
                server,
                sessions,
                rsc_ctx,
                verb_catalog,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
            );
        }
        "view_delta" | "vdelta" => {
            apply_view_message(
                peer_id,
                msg,
                true,
                server,
                sessions,
                rsc_ctx,
                verb_catalog,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
            );
        }
        "msg" => {
            let text = msg.get("text").and_then(Json::as_str).unwrap_or("");
            let _ = server.queue_output(
                peer_id,
                &MsgOutput {
                    value: text.to_string(),
                    control: None,
                },
            );
        }
        "output" => {
            let text = msg.get("text").and_then(Json::as_str).unwrap_or("");
            let control = msg
                .get("control")
                .and_then(Json::as_str)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            let _ = server.queue_output(
                peer_id,
                &MsgOutput {
                    value: text.to_string(),
                    control,
                },
            );
        }
        "browse" => {
            let options = msg.get("options").and_then(Json::as_str).unwrap_or("");
            let html = msg.get("html").and_then(Json::as_str);
            let parsed = parse_browse_options(options);
            // Safeguard: `browse(content, "file=<name>;display=0")` is a hidden
            // browse-resource transfer and must NEVER open a browser window.
            if parsed.display_zero {
                if let Some(filename) = parsed.file {
                    let bytes: Arc<[u8]> = Arc::from(html.unwrap_or("").as_bytes());
                    if let Err(e) = send_deduped_browse_resource(
                        server,
                        peer_id,
                        filename,
                        bytes,
                        browse_rsc_cache,
                    ) {
                        eprintln!(
                            "[ss14] send_browse_resource_shared (browse display=0) error: {e:#}"
                        );
                    }
                }
                return false;
            }
            let html_source = html.filter(|s| !s.is_empty()).map(ToOwned::to_owned);
            if let (Some(win), Some(session)) = (parsed.window.as_deref(), sessions.get_mut(&peer_id)) {
                let win_lower = win.trim().to_ascii_lowercase();
                if !win_lower.is_empty() {
                    session.dynamic_winset_controls.insert(win_lower.clone());
                    if let Some((prefix, _)) = win_lower.split_once('.') {
                        if !prefix.is_empty() {
                            session.dynamic_winset_controls.insert(prefix.to_string());
                        }
                    }
                }
            }
            let has_html = html_source.is_some();
            let chrome_window = parsed.window.clone();
            let chrome_params = if has_html {
                build_browse_chrome_winset(&parsed)
            } else {
                None
            };
            let _ = server.queue_browse(
                peer_id,
                &MsgBrowse {
                    window: parsed.window,
                    html_source,
                    size: parsed.size,
                },
            );
            if let (Some(win), Some(params)) = (
                chrome_window
                    .as_deref()
                    .map(str::trim)
                    .filter(|w| !w.is_empty()),
                chrome_params,
            ) {
                let _ = server.queue_winset(peer_id, win.to_string(), params);
            }
        }
        "sound" => {
            let file = msg.get("file").and_then(Json::as_str).unwrap_or("");
            let channel = msg
                .get("channel")
                .and_then(Json::as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, f64::from(u16::MAX)) as u16;
            let status = json_num_i32(msg.get("status")).unwrap_or(0);
            let is_update = (status & byond_sound_status::UPDATE) != 0;

            if is_update {
                let explicit_offset = json_num_f32(msg.get("offset"));
                let now = Instant::now();
                let updated_channels: Vec<(u16, f32, ActiveSoundChannel)> =
                    if let Some(session) = sessions.get_mut(&peer_id) {
                        let apply_update = |entry: &mut ActiveSoundChannel| -> Option<f32> {
                            let prev_muted = (entry.status
                                & (byond_sound_status::MUTE | byond_sound_status::PAUSED))
                                != 0;
                            let prev_repeat = entry.repeat;
                            if let Some(v) = json_num_f32(msg.get("volume")) {
                                entry.volume = v;
                            }
                            if let Some(v) = json_num_f32(msg.get("x")) {
                                entry.x = v;
                            }
                            if let Some(v) = json_num_f32(msg.get("y")) {
                                entry.y = v;
                            }
                            if let Some(v) = json_num_f32(msg.get("z")) {
                                entry.z = v;
                            }
                            if let Some(v) = json_num_f32(msg.get("falloff")) {
                                entry.falloff = v;
                            }
                            if let Some(rep) = msg.get("repeat").and_then(Json::as_f64) {
                                entry.repeat = if rep != 0.0 { 1 } else { 0 };
                            }
                            entry.status = status;

                            let new_muted = (entry.status
                                & (byond_sound_status::MUTE | byond_sound_status::PAUSED))
                                != 0;
                            if let Some(off) = explicit_offset {
                                entry.offset = off.max(0.0);
                            } else if !prev_muted {
                                entry.offset +=
                                    now.saturating_duration_since(entry.started_at).as_secs_f32();
                            }
                            entry.started_at = now;

                            let new_eff_vol = compute_spatial_sound_volume(
                                entry.volume,
                                entry.x,
                                entry.y,
                                entry.z,
                                entry.falloff,
                                entry.status,
                            );
                            let repeat_changed = entry.repeat != prev_repeat;
                            let mute_changed = new_muted != prev_muted;
                            let vol_changed =
                                (new_eff_vol - entry.last_sent_eff_volume).abs() >= 1.0;
                            if explicit_offset.is_none()
                                && !repeat_changed
                                && !mute_changed
                                && !vol_changed
                            {
                                return None;
                            }
                            entry.last_sent_eff_volume = new_eff_vol;
                            Some(new_eff_vol)
                        };
                        if channel != 0 {
                            if let Some(entry) = session.active_sound_channels.get_mut(&channel) {
                                if let Some(eff_vol) = apply_update(entry) {
                                    vec![(channel, eff_vol, entry.clone())]
                                } else {
                                    Vec::new()
                                }
                            } else {
                                Vec::new()
                            }
                        } else {
                            let mut out = Vec::with_capacity(session.active_sound_channels.len());
                            for (&ch, entry) in &mut session.active_sound_channels {
                                if let Some(eff_vol) = apply_update(entry) {
                                    out.push((ch, eff_vol, entry.clone()));
                                }
                            }
                            out
                        }
                    } else {
                        Vec::new()
                    };

                for (ch, eff_vol, entry) in updated_channels {
                    let sound = MsgSound::play_byond(
                        ch,
                        eff_vol,
                        entry.offset,
                        0.0,
                        entry.repeat,
                        entry.file,
                        entry.res_id,
                        entry.format,
                    );
                    let _ = server.queue_sound(peer_id, &sound);
                }
            } else if file.is_empty() {
                if channel == 0 {
                    // BYOND stop-all: stop every tracked active channel in `1..=1024`.
                    // NEVER emit `MsgSound::stop_channel(0)` because unpatched `OpenDreamClient`
                    // indexes `_channels[channel - 1]` and throws `IndexOutOfRangeException`.
                    let mut active_chs: Vec<u16> = sessions
                        .get_mut(&peer_id)
                        .map(|s| {
                            s.invalidate_all_sound_channels();
                            s.active_sound_channels
                                .drain()
                                .map(|(ch, _)| ch)
                                .filter(|&ch| (1..=MAX_OPENDREAM_SOUND_CHANNEL).contains(&ch))
                                .collect()
                        })
                        .unwrap_or_default();
                    active_chs.sort_unstable();
                    for ch in active_chs {
                        let _ = server.queue_sound(peer_id, &MsgSound::stop_channel(ch));
                    }
                } else {
                    if let Some(session) = sessions.get_mut(&peer_id) {
                        session.bump_sound_channel_gen(channel);
                        session.active_sound_channels.remove(&channel);
                    }
                    if (1..=MAX_OPENDREAM_SOUND_CHANNEL).contains(&channel) {
                        let _ = server.queue_sound(peer_id, &MsgSound::stop_channel(channel));
                    }
                }
            } else {
                let raw_volume = msg.get("volume").and_then(Json::as_f64).unwrap_or(100.0) as f32;
                let offset = msg.get("offset").and_then(Json::as_f64).unwrap_or(0.0) as f32;
                let repeat = if msg.get("repeat").and_then(Json::as_f64).unwrap_or(0.0) != 0.0 {
                    1
                } else {
                    0
                };
                let sx = json_num_f32(msg.get("x")).unwrap_or(0.0);
                let sy = json_num_f32(msg.get("y")).unwrap_or(0.0);
                let sz = json_num_f32(msg.get("z")).unwrap_or(0.0);
                let falloff = json_num_f32(msg.get("falloff")).unwrap_or(1.0);
                let eff_volume =
                    compute_spatial_sound_volume(raw_volume, sx, sy, sz, falloff, status);
                let wire_channel = if channel <= MAX_OPENDREAM_SOUND_CHANNEL {
                    channel
                } else {
                    0
                };

                // Skip completely silent ephemeral one-shot sounds (no UDP or resource churn).
                if eff_volume <= 0.0 && wire_channel == 0 && repeat == 0 {
                    return false;
                }

                let channel_gen = sessions
                    .get_mut(&peer_id)
                    .map(|s| s.bump_sound_channel_gen(wire_channel))
                    .unwrap_or(0);
                let delivery = PendingSoundDelivery {
                    peer_id,
                    channel: wire_channel,
                    channel_gen,
                    raw_volume,
                    eff_volume,
                    offset,
                    repeat,
                    file: file.to_string(),
                    x: sx,
                    y: sy,
                    z: sz,
                    falloff,
                    status,
                };
                match resolve_sound_resource_async(
                    server,
                    rsc_ctx,
                    missing_resources,
                    audio_worker,
                    Some(delivery),
                    file,
                ) {
                    SoundResolveOutcome::Ready(res_id, fmt) => {
                        let sound = MsgSound::play_byond(
                            wire_channel,
                            eff_volume,
                            offset,
                            0.0,
                            repeat,
                            file.to_string(),
                            res_id,
                            fmt,
                        );
                        let _ = server.queue_sound(peer_id, &sound);
                        if (1..=MAX_OPENDREAM_SOUND_CHANNEL).contains(&wire_channel) {
                            if let Some(session) = sessions.get_mut(&peer_id) {
                                session.active_sound_channels.insert(
                                    wire_channel,
                                    ActiveSoundChannel {
                                        file: file.to_string(),
                                        res_id,
                                        format: fmt,
                                        volume: raw_volume,
                                        last_sent_eff_volume: eff_volume,
                                        offset,
                                        started_at: Instant::now(),
                                        repeat,
                                        x: sx,
                                        y: sy,
                                        z: sz,
                                        falloff,
                                        status,
                                    },
                                );
                            }
                        }
                    }
                    SoundResolveOutcome::Deferred | SoundResolveOutcome::Unavailable => {}
                }
            }
        }
        "winset" => {
            let control_id = msg.get("control").and_then(Json::as_str).unwrap_or("");
            let params = msg.get("params").and_then(Json::as_str).unwrap_or("");
            let cleaned = if let Some(session) = sessions.get_mut(&peer_id) {
                sanitize_winset_with_allowlist(
                    control_id,
                    params,
                    Some(&mut session.skipped_winset_controls),
                    dmf_controls,
                    Some(&mut session.dynamic_winset_controls),
                )
            } else {
                sanitize_winset_with_allowlist(control_id, params, None, dmf_controls, None)
            };
            if let Some((clean_ctrl, clean_params)) = cleaned {
                let _ = server.queue_winset(peer_id, clean_ctrl, clean_params);
            }
        }
        "winclone" => {
            let control_id = msg
                .get("src")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let clone_id = msg
                .get("id")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(session) = sessions.get_mut(&peer_id) {
                let clone_lower = clone_id.trim().to_ascii_lowercase();
                let src_lower = control_id.trim().to_ascii_lowercase();
                if !clone_lower.is_empty() {
                    session.dynamic_winset_controls.insert(clone_lower.clone());
                    if let Some(dmf) = dmf_controls {
                        let prefix = format!("{src_lower}.");
                        for key in dmf {
                            if let Some(suffix) = key.strip_prefix(&prefix) {
                                session
                                    .dynamic_winset_controls
                                    .insert(format!("{clone_lower}.{suffix}"));
                            }
                        }
                    }
                }
            }
            let _ = server.queue_winclone(peer_id, control_id, clone_id);
        }
        "winget" => {
            let dm_id = msg.get("id").and_then(Json::as_u64).unwrap_or(0);
            let controls: Vec<String> = msg
                .get("controls")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                .collect();
            let props: Vec<String> = msg
                .get("props")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                .collect();
            let Some(session) = sessions.get_mut(&peer_id) else {
                return false;
            };
            // Server-side fast path for `winget(src, "", "focus")`: unimplemented in
            // stock OpenDreamClient and avoids a roundtrip stall on every focus poll.
            // Key MUST be `".focus"` because `natives/client.rs` looks up `format!("{c}.{p}")`
            // with `c = ""`, `p = "focus"`.
            if controls.iter().all(|c| c.trim().is_empty())
                && props.len() == 1
                && props[0].trim().eq_ignore_ascii_case("focus")
            {
                let text = json!({
                    "t": "winget_reply",
                    "id": dm_id,
                    "values": { ".focus": "mapwindow.map" },
                })
                .to_string();
                let _ = net_tx.send(NetEvent::Input {
                    conn: session.conn,
                    text,
                });
                return false;
            }
            let prompt_id = session.alloc_prompt_id();
            let control_id = controls.join(";");
            let query_value = props.join(";");
            session.pending_prompts.insert(
                prompt_id,
                PendingPromptKind::WinGet {
                    dm_id,
                    controls,
                    props,
                },
            );
            let _ = server.send_winget(peer_id, prompt_id, control_id, query_value);
        }
        "winexists" => {
            let dm_id = msg.get("id").and_then(Json::as_u64).unwrap_or(0);
            let control_id = msg
                .get("control")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let Some(session) = sessions.get_mut(&peer_id) else {
                return false;
            };
            let prompt_id = session.alloc_prompt_id();
            session
                .pending_prompts
                .insert(prompt_id, PendingPromptKind::WinExists { dm_id });
            let _ = server.send_winexists(peer_id, prompt_id, control_id);
        }
        "measure" => {
            // Immediate server-side `client.MeasureText(text, style, width)` estimate so
            // TG/TianGuan13 runechat never stalls for 5.1s waiting on an unsupported SS14 query.
            let dm_id = msg.get("id").and_then(Json::as_u64).unwrap_or(0);
            let Some(session) = sessions.get(&peer_id) else {
                return false;
            };
            let raw_text = msg.get("text").and_then(Json::as_str).unwrap_or("");
            let style = msg.get("style").and_then(Json::as_str).unwrap_or("");
            let width = json_num_f32(msg.get("width")).unwrap_or(0.0);
            let size = estimate_measure_text_size(raw_text, style, width);
            let reply = json!({
                "t": "winget_reply",
                "id": dm_id,
                "values": { "size": size },
            })
            .to_string();
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text: reply,
            });
        }
        "render_icon" => {
            // Immediate empty reply for unsupported `client.RenderIcon()` (avoids 5.1s DM stall).
            let dm_id = msg.get("id").and_then(Json::as_u64).unwrap_or(0);
            let Some(session) = sessions.get(&peer_id) else {
                return false;
            };
            let reply = json!({
                "t": "winget_reply",
                "id": dm_id,
                "values": {},
            })
            .to_string();
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text: reply,
            });
        }
        "sound_query" | "soundquery" => {
            let dm_id = msg.get("id").and_then(Json::as_u64).unwrap_or(0);
            let Some(session) = sessions.get_mut(&peer_id) else {
                return false;
            };
            let prompt_id = session.alloc_prompt_id();
            session.pending_prompts.insert(
                prompt_id,
                PendingPromptKind::WinGet {
                    dm_id,
                    controls: Vec::new(),
                    props: vec!["sounds".into()],
                },
            );
            let _ = server.send_sound_query(peer_id, prompt_id);
        }
        "prompt" => {
            let dm_id = msg.get("id").and_then(Json::as_u64).unwrap_or(0);
            let prompt_kind = msg.get("kind").and_then(Json::as_str).unwrap_or("text");
            let message = msg
                .get("message")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let title = msg
                .get("title")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let default_value = msg
                .get("default")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let can_cancel = msg
                .get("cancelable")
                .and_then(Json::as_bool)
                .unwrap_or(true);
            let choices: Vec<String> = msg
                .get("choices")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                .collect();
            let Some(session) = sessions.get_mut(&peer_id) else {
                return false;
            };
            // Empty choice list cannot select anything (and crashes/deadlocks ListPrompt);
            // reply `null` immediately without emitting `MsgPromptList`.
            if prompt_kind == "list" && choices.is_empty() {
                let text = json!({
                    "t": "prompt_reply",
                    "id": dm_id,
                    "value": null,
                })
                .to_string();
                let _ = net_tx.send(NetEvent::Input {
                    conn: session.conn,
                    text,
                });
                return false;
            }
            let prompt_id = session.alloc_prompt_id();
            session.pending_prompts.insert(
                prompt_id,
                PendingPromptKind::Prompt {
                    dm_id,
                    kind: prompt_kind.to_string(),
                    choices: if prompt_kind == "list" {
                        choices.clone()
                    } else {
                        Vec::new()
                    },
                },
            );
            match prompt_kind {
                "alert" => {
                    let button1 = choices.first().cloned().unwrap_or_else(|| "Ok".into());
                    let button2 = choices.get(1).cloned().unwrap_or_default();
                    let button3 = choices.get(2).cloned().unwrap_or_default();
                    let _ = server.send_alert(
                        peer_id,
                        &MsgAlert {
                            prompt_id,
                            title,
                            message,
                            button1,
                            button2,
                            button3,
                        },
                    );
                }
                "list" => {
                    let _ = server.send_prompt_list(
                        peer_id,
                        &MsgPromptList {
                            prompt_id,
                            title,
                            message,
                            default_value,
                            can_cancel,
                            values: choices,
                        },
                    );
                }
                other => {
                    let mut types: u16 = match other {
                        "num" => dream_value_type::NUM as u16,
                        "message" => dream_value_type::MESSAGE as u16,
                        "color" => dream_value_type::COLOR as u16,
                        _ => dream_value_type::TEXT as u16,
                    };
                    if can_cancel {
                        types |= dream_value_type::NULL as u16;
                    }
                    let _ = server.send_prompt(
                        peer_id,
                        &MsgPrompt {
                            prompt_id,
                            types,
                            title,
                            message,
                            default_value,
                        },
                    );
                }
            }
        }
        "statpanels" => {
            let mut panels = Vec::new();
            if let Some(arr) = msg.get("panels").and_then(Json::as_array) {
                for panel in arr {
                    let title = panel
                        .get("name")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string();
                    let mut lines = Vec::new();
                    if let Some(raw_lines) = panel.get("lines").and_then(Json::as_array) {
                        for row in raw_lines {
                            let Some(cols) = row.as_array() else {
                                continue;
                            };
                            let label = cols
                                .first()
                                .and_then(Json::as_str)
                                .unwrap_or("")
                                .to_string();
                            let value = cols
                                .get(1)
                                .and_then(Json::as_str)
                                .unwrap_or("")
                                .to_string();
                            let atom_ref = cols
                                .get(2)
                                .and_then(Json::as_u64)
                                .map(|id| format!("[0x{id:x}]"));
                            lines.push(StatPanelLine {
                                name: label,
                                value,
                                atom_ref,
                            });
                        }
                    }
                    panels.push((title, lines));
                }
            }
            let _ = server.queue_stat_panels(peer_id, &MsgUpdateStatPanels { panels });
            if let Some(active) = msg.get("active").and_then(Json::as_str) {
                if !active.is_empty() {
                    let _ = server.queue_select_stat_panel(peer_id, active.to_string());
                }
            }
        }
        "verbs" => {
            let mut visible: Vec<VerbInfo> = Vec::new();
            let mut seen_keys: HashSet<String> = HashSet::new();

            // Permanently preserve all hidden `/client` verbs (e.g. `keyDown`, `keyUp`,
            // `Reset Held Keys`) alongside the dynamic visible verb list.
            for hv in &verb_catalog.hidden_client_verbs {
                if let Some(name) = hv.name.as_deref() {
                    let key = normalize_dm_verb_key(name);
                    if !key.is_empty() && seen_keys.insert(key) {
                        visible.push(hv.clone());
                    }
                }
            }

            for raw_name in msg
                .get("list")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .filter_map(Json::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let key = normalize_dm_verb_key(raw_name);
                if key.is_empty() || !seen_keys.insert(key.clone()) {
                    continue;
                }
                let info = verb_catalog
                    .by_key
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| VerbInfo {
                        accessibility: VerbAccessibility::Usr,
                        arguments: Vec::new(),
                        category: Some("Commands".into()),
                        hidden_attribute: false,
                        invisibility: 0,
                        name: Some(raw_name.replace('_', " ")),
                        range: 0,
                        show_in_popup_attribute: true,
                    });
                visible.push(info);
            }
            let _ = server.update_peer_verbs(peer_id, &visible);
        }
        "flick" => {
            let dm_id = msg.get("id").and_then(Json::as_u64).unwrap_or(0) as u32;
            let flick_kind = msg.get("kind").and_then(Json::as_str).unwrap_or("state");
            let value = msg.get("value").and_then(Json::as_str).unwrap_or("");
            let icon_path = if flick_kind == "icon" {
                value
            } else {
                msg.get("icon").and_then(Json::as_str).unwrap_or("")
            };
            let Some(icon_id) = resolve_icon_resource(
                server,
                rsc_ctx,
                missing_resources,
                dyn_icon_cache,
                icon_path,
            ) else {
                return false;
            };
            let icon_state = if flick_kind == "state" {
                Some(value.to_string())
            } else {
                None
            };
            // Queue flick strictly after the next `flush_all_states()` so `new /obj/effect(); flick(...)`
            // never delivers `FlickEvent` before the entity exists on the client.
            if let Some(session) = sessions.get_mut(&peer_id) {
                session.pending_flicks.push(PendingFlick {
                    dm_id,
                    icon_id,
                    icon_state,
                });
            }
        }
        "link" => {
            if let Some(url) = msg.get("url").and_then(Json::as_str) {
                let _ = server.send_link(peer_id, url.to_string());
            }
        }
        "ftp" => {
            let suggested_name = msg
                .get("name")
                .and_then(Json::as_str)
                .unwrap_or("download.dat")
                .to_string();
            if let Some(url) = msg.get("url").and_then(Json::as_str) {
                if let Some(bytes) = load_cached_ftp_bytes(url, rsc_ctx.rsc_cache) {
                    let res_id = server.register_dynamic_resource(None, bytes);
                    let _ = server.send_ftp(peer_id, res_id as i32, suggested_name);
                }
            }
        }
        "map_cursor" => {
            let cursor_id = msg
                .get("cursor")
                .and_then(Json::as_str)
                .filter(|s| !s.is_empty())
                .and_then(|p| {
                    resolve_icon_resource(server, rsc_ctx, missing_resources, dyn_icon_cache, p)
                })
                .unwrap_or(0);
            if let Some(session) = sessions.get_mut(&peer_id) {
                if session.cursor_resource != cursor_id {
                    session.cursor_resource = cursor_id;
                    let info = MsgUpdateClientInfo {
                        icon_size: session.icon_size.0,
                        view_x: session.last_view.0,
                        view_y: session.last_view.1,
                        show_popup_menus: session.show_popup_menus,
                        cursor_resource: cursor_id,
                    };
                    let _ = server.update_client_info(peer_id, info);
                }
            }
        }
        "popup_mode" => {
            if let Some(enabled) = msg.get("enabled").and_then(Json::as_bool) {
                if let Some(session) = sessions.get_mut(&peer_id) {
                    if session.show_popup_menus != enabled {
                        session.show_popup_menus = enabled;
                        let info = MsgUpdateClientInfo {
                            icon_size: session.icon_size.0,
                            view_x: session.last_view.0,
                            view_y: session.last_view.1,
                            show_popup_menus: enabled,
                            cursor_resource: session.cursor_resource,
                        };
                        let _ = server.update_client_info(peer_id, info);
                    }
                }
            }
        }
        "denied" | "replaced" | "reboot" => {
            return true;
        }
        _ => {}
    }
    false
}

fn load_cached_ftp_bytes(
    url: &str,
    rsc_cache: &Arc<Mutex<crate::fast::HashMap<String, crate::fast::HashMap<String, CachedFile>>>>,
) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("/cache/")?;
    let (scope, key) = rest.split_once('/')?;
    let file = {
        let guard = rsc_cache.lock().ok()?;
        guard.get(scope)?.get(key)?.clone()
    };
    file.read_vec(MAX_DYNAMIC_RSC_BYTES as usize).ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedBrowseOptions {
    window: Option<String>,
    size: (u16, u16),
    file: Option<String>,
    display_zero: bool,
    titlebar: Option<bool>,
    can_resize: Option<bool>,
    can_minimize: Option<bool>,
    can_close: Option<bool>,
    statusbar: Option<bool>,
    title: Option<String>,
}

fn parse_browse_opt_bool(raw: &str) -> Option<bool> {
    let unquoted = raw.trim().trim_matches('"').trim_matches('\'');
    if unquoted == "0" || unquoted.eq_ignore_ascii_case("false") || unquoted.eq_ignore_ascii_case("no") {
        Some(false)
    } else if unquoted == "1" || unquoted.eq_ignore_ascii_case("true") || unquoted.eq_ignore_ascii_case("yes") {
        Some(true)
    } else {
        None
    }
}

fn unquote_browse_opt_str(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                } else {
                    out.push('\\');
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        trimmed.to_string()
    }
}

fn split_browse_option_parts(options: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in options.char_indices() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if matches!(ch, ';' | '&' | ',') {
            parts.push(&options[start..idx]);
            start = idx + ch.len_utf8();
        }
    }
    if start <= options.len() {
        parts.push(&options[start..]);
    }
    parts
}

fn build_browse_chrome_winset(parsed: &ParsedBrowseOptions) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(v) = parsed.titlebar {
        parts.push(format!("titlebar={}", if v { "true" } else { "false" }));
    }
    if let Some(v) = parsed.can_resize {
        parts.push(format!("can-resize={}", if v { "true" } else { "false" }));
    }
    if let Some(v) = parsed.can_minimize {
        parts.push(format!("can-minimize={}", if v { "true" } else { "false" }));
    }
    if let Some(v) = parsed.can_close {
        parts.push(format!("can-close={}", if v { "true" } else { "false" }));
    }
    if let Some(v) = parsed.statusbar {
        parts.push(format!("statusbar={}", if v { "true" } else { "false" }));
    }
    if let Some(ref title) = parsed.title {
        let mut escaped = String::with_capacity(title.len() + 4);
        for ch in title.chars() {
            match ch {
                '\\' => escaped.push_str("\\\\"),
                '"' => escaped.push_str("\\\""),
                '%' => escaped.push_str("%25"),
                ';' => escaped.push_str("%3B"),
                '&' => escaped.push_str("%26"),
                '+' => escaped.push_str("%2B"),
                _ => escaped.push(ch),
            }
        }
        parts.push(format!("title=\"{escaped}\""));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(";"))
    }
}

fn parse_browse_options(options: &str) -> ParsedBrowseOptions {
    let mut window = None;
    let mut size = DEFAULT_BROWSE_SIZE;
    let mut file = None;
    let mut display_zero = false;
    let mut titlebar = None;
    let mut can_resize = None;
    let mut can_minimize = None;
    let mut can_close = None;
    let mut statusbar = None;
    let mut title = None;
    for part in split_browse_option_parts(options) {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "window" => {
                let unquoted = unquote_browse_opt_str(val);
                if !unquoted.is_empty() {
                    window = Some(unquoted);
                }
            }
            "size" => {
                let clean = val.trim_matches('"');
                if let Some((w_str, h_str)) = clean.split_once(['x', 'X']) {
                    if let (Ok(w), Ok(h)) =
                        (w_str.trim().parse::<u16>(), h_str.trim().parse::<u16>())
                    {
                        size = (w.max(1), h.max(1));
                    }
                }
            }
            "file" => {
                let unquoted = unquote_browse_opt_str(val);
                if !unquoted.is_empty() {
                    file = Some(unquoted);
                }
            }
            "display" if val == "0" => {
                display_zero = true;
            }
            "titlebar" => {
                if let Some(b) = parse_browse_opt_bool(val) {
                    titlebar = Some(b);
                }
            }
            "can_resize" | "can-resize" => {
                if let Some(b) = parse_browse_opt_bool(val) {
                    can_resize = Some(b);
                }
            }
            "can_minimize" | "can-minimize" => {
                if let Some(b) = parse_browse_opt_bool(val) {
                    can_minimize = Some(b);
                }
            }
            "can_close" | "can-close" => {
                if let Some(b) = parse_browse_opt_bool(val) {
                    can_close = Some(b);
                }
            }
            "statusbar" => {
                if let Some(b) = parse_browse_opt_bool(val) {
                    statusbar = Some(b);
                }
            }
            "title" => {
                let unquoted = unquote_browse_opt_str(val);
                if !unquoted.is_empty() {
                    title = Some(unquoted);
                }
            }
            _ => {}
        }
    }
    ParsedBrowseOptions {
        window,
        size,
        file,
        display_zero,
        titlebar,
        can_resize,
        can_minimize,
        can_close,
        statusbar,
        title,
    }
}

/// Split BYOND `winset` params on `;` or `&` outside double-quoted strings,
/// preserving each segment's trailing separator so output keeps original framing.
fn split_winset_segments(params: &str) -> Vec<(&str, Option<char>)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in params.char_indices() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == ';' || ch == '&' {
            out.push((&params[start..idx], Some(ch)));
            start = idx + ch.len_utf8();
        }
    }
    if start <= params.len() {
        out.push((&params[start..], None));
    }
    out
}

fn is_f16_to_f24_keybind(raw_val: &str) -> bool {
    let unquoted = raw_val.trim().trim_matches('"').trim_matches('\'');
    let decoded = unquoted
        .replace("%2B", "+")
        .replace("%2b", "+")
        .replace("%20", " ");
    for part in decoded.split('+') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix('F').or_else(|| p.strip_prefix('f')) {
            if let Ok(num) = rest.parse::<u8>() {
                if (16..=24).contains(&num) {
                    return true;
                }
            }
        }
    }
    false
}

/// Rewrite legacy TG `info.info_child` -> `infowindow.info_child` at token
/// boundaries (never touching already-valid `infowindow.info_child`).
fn rewrite_info_child_tokens(input: &str) -> String {
    const NEEDLE: &str = "info.info_child";
    const REPLACEMENT: &str = "infowindow.info_child";
    let lower = input.to_ascii_lowercase();
    if !lower.contains(NEEDLE) {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 16);
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find(NEEDLE) {
        let idx = pos + rel;
        let prev_is_ident = idx > 0 && {
            let b = bytes[idx - 1];
            b.is_ascii_alphanumeric() || b == b'_'
        };
        let end = idx + NEEDLE.len();
        let next_is_ident = end < bytes.len() && {
            let b = bytes[end];
            b.is_ascii_alphanumeric() || b == b'_'
        };
        out.push_str(&input[pos..idx]);
        if !prev_is_ident && !next_is_ident {
            out.push_str(REPLACEMENT);
        } else {
            out.push_str(&input[idx..end]);
        }
        pos = end;
    }
    out.push_str(&input[pos..]);
    out
}

fn is_ime_release_element(elem_lower: &str) -> bool {
    elem_lower.starts_with("ime_release_") || elem_lower.contains(".ime_release_")
}

fn matches_skipped_control(elem_lower: &str, skipped: &HashSet<String>) -> bool {
    if elem_lower.is_empty() {
        return false;
    }
    if skipped.contains(elem_lower) {
        return true;
    }
    if let Some(stripped) = elem_lower.strip_prefix("default.") {
        if skipped.contains(stripped) {
            return true;
        }
    }
    false
}

fn is_builtin_winset_target(elem_lower: &str) -> bool {
    matches!(
        elem_lower,
        "mainwindow"
            | "mapwindow"
            | "mapwindow.map"
            | "browserwindow"
            | "statwindow"
            | "output"
            | "input"
            | "default"
            | "macro"
            | "status"
    )
}

fn is_known_winset_target(
    elem_lower: &str,
    dmf_controls: Option<&HashSet<String>>,
    dynamic_controls: Option<&HashSet<String>>,
) -> bool {
    let Some(dmf) = dmf_controls else {
        return true;
    };
    if elem_lower.is_empty() {
        return true;
    }
    if dmf.contains(elem_lower) || is_builtin_winset_target(elem_lower) {
        return true;
    }
    if let Some(dyn_c) = dynamic_controls {
        if dyn_c.contains(elem_lower) {
            return true;
        }
        if let Some((prefix, _)) = elem_lower.split_once('.') {
            if dyn_c.contains(prefix) {
                return true;
            }
        }
    }
    false
}

fn is_non_empty_parent_value(raw_val: &str) -> Option<String> {
    let cleaned = raw_val.trim().trim_matches('"').trim_matches('\'').trim();
    if cleaned.is_empty()
        || cleaned.eq_ignore_ascii_case("null")
        || cleaned.eq_ignore_ascii_case("none")
    {
        None
    } else {
        Some(cleaned.to_ascii_lowercase())
    }
}

/// Sanitize outbound DM `winset(control_id, params)` for `OpenDreamClient`
/// (without DMF control allowlist filtering).
#[cfg(test)]
fn sanitize_winset(
    control_id: &str,
    params: &str,
    skipped_controls: Option<&mut HashSet<String>>,
) -> Option<(String, String)> {
    sanitize_winset_with_allowlist(control_id, params, skipped_controls, None, None)
}

/// Sanitize outbound DM `winset(control_id, params)` for `OpenDreamClient`:
/// - Drops empty/whitespace-only `params` (including `winset("", "")`) or anything
///   that becomes empty after stripping unsupported attributes.
/// - Drops global `winset("", "browser-options=...")` calls.
/// - Drops TianGuan13 BYOND-IME `ime_release_*` / `*.ime_release_*` macro bindings
///   and teardowns (both as `control_id` and as `default.ime_release_*.parent=...`
///   segments inside global `winset("", ...)`), plus any F16..F24 macro bindings
///   and subsequent teardowns (with or without `"default."` macro-set prefix).
/// - Rewrites legacy TG `info.info_child` -> `infowindow.info_child`.
/// - Strips unsupported `inner-background-color=...` properties so stock
///   `OpenDreamClient` never triggers `PopulateElementDescriptor` errors.
/// - When a parsed DMF control set is supplied, skips phantom targets not declared
///   in the DMF skin (such as TG theme targets `info.*`, `emotes.*`, `chat.*`,
///   `character.*`) while always allowing built-ins, `browse()`/`winclone()` dynamic
///   windows, and dynamically created controls/macros (`parent=...`).
///
/// Returns `None` if nothing remains to send.
fn sanitize_winset_with_allowlist(
    control_id: &str,
    params: &str,
    mut skipped_controls: Option<&mut HashSet<String>>,
    dmf_controls: Option<&HashSet<String>>,
    mut dynamic_controls: Option<&mut HashSet<String>>,
) -> Option<(String, String)> {
    if params.trim().is_empty() {
        return None;
    }
    let trimmed_ctrl = control_id.trim();
    let ctrl = if trimmed_ctrl.eq_ignore_ascii_case("info.info_child") {
        "infowindow.info_child".to_string()
    } else {
        rewrite_info_child_tokens(trimmed_ctrl)
    };
    let ctrl_lower = ctrl.to_ascii_lowercase();
    let segments = split_winset_segments(params);

    if is_ime_release_element(&ctrl_lower) {
        if let Some(skipped) = skipped_controls.as_deref_mut() {
            let stripped = ctrl_lower.strip_prefix("default.").unwrap_or(&ctrl_lower);
            skipped.insert(stripped.to_string());
        }
        return None;
    }

    if !ctrl_lower.is_empty() {
        let targets_f16_24 = segments.iter().any(|(seg, _)| {
            seg.split_once('=')
                .is_some_and(|(k, v)| k.trim().eq_ignore_ascii_case("name") && is_f16_to_f24_keybind(v))
        });
        if targets_f16_24 {
            if let Some(skipped) = skipped_controls.as_deref_mut() {
                let stripped = ctrl_lower.strip_prefix("default.").unwrap_or(&ctrl_lower);
                skipped.insert(stripped.to_string());
                skipped.insert(ctrl_lower);
            }
            return None;
        }
        if let Some(skipped) = skipped_controls.as_deref() {
            if matches_skipped_control(&ctrl_lower, skipped) {
                return None;
            }
        }

        // Check for dynamic control/macro creation (`winset("new_id", "parent=default;...")`).
        let creating_parent = segments.iter().find_map(|(seg, _)| {
            let (k, v) = seg.split_once('=')?;
            k.trim()
                .eq_ignore_ascii_case("parent")
                .then(|| is_non_empty_parent_value(v))
                .flatten()
        });
        if let Some(parent_lower) = creating_parent {
            if is_known_winset_target(&parent_lower, dmf_controls, dynamic_controls.as_deref()) {
                if let Some(dyn_c) = dynamic_controls.as_deref_mut() {
                    dyn_c.insert(ctrl_lower.clone());
                    dyn_c.insert(format!("{parent_lower}.{ctrl_lower}"));
                }
            } else if dmf_controls.is_some() {
                return None;
            }
        } else if !is_known_winset_target(&ctrl_lower, dmf_controls, dynamic_controls.as_deref()) {
            return None;
        }
    }

    let mut kept: Vec<(String, Option<char>)> = Vec::with_capacity(segments.len());
    for (raw_seg, sep) in segments {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        let rewritten_seg = rewrite_info_child_tokens(seg);
        if let Some((k, v)) = rewritten_seg.split_once('=') {
            let key = k.trim();
            if key.is_empty() {
                continue;
            }
            if ctrl.is_empty() {
                if key.eq_ignore_ascii_case("browser-options") {
                    continue;
                }
                if let Some((elem_raw, attr_raw)) = key.rsplit_once('.') {
                    let elem_lower = elem_raw.trim().to_ascii_lowercase();
                    let attr_trimmed = attr_raw.trim();
                    if elem_lower.is_empty() || is_ime_release_element(&elem_lower) {
                        continue;
                    }
                    if let Some(skipped) = skipped_controls.as_deref() {
                        if matches_skipped_control(&elem_lower, skipped) {
                            continue;
                        }
                    }
                    if attr_trimmed.eq_ignore_ascii_case("parent") {
                        if let Some(parent_lower) = is_non_empty_parent_value(v) {
                            if is_known_winset_target(
                                &parent_lower,
                                dmf_controls,
                                dynamic_controls.as_deref(),
                            ) {
                                if let Some(dyn_c) = dynamic_controls.as_deref_mut() {
                                    dyn_c.insert(elem_lower.clone());
                                    dyn_c.insert(format!("{parent_lower}.{elem_lower}"));
                                }
                            } else if dmf_controls.is_some() {
                                continue;
                            }
                        } else if !is_known_winset_target(
                            &elem_lower,
                            dmf_controls,
                            dynamic_controls.as_deref(),
                        ) {
                            continue;
                        }
                    } else if !is_known_winset_target(
                        &elem_lower,
                        dmf_controls,
                        dynamic_controls.as_deref(),
                    ) {
                        continue;
                    }
                }
            }
            let attr = key.rsplit('.').next().unwrap_or(key).trim();
            if attr.eq_ignore_ascii_case("inner-background-color") {
                continue;
            }
        }
        kept.push((rewritten_seg, sep));
    }

    if kept.is_empty() {
        return None;
    }

    let mut rebuilt = String::with_capacity(params.len());
    let last_idx = kept.len() - 1;
    for (i, (seg, sep)) in kept.into_iter().enumerate() {
        rebuilt.push_str(&seg);
        if i < last_idx {
            rebuilt.push(sep.unwrap_or(';'));
        }
    }
    if rebuilt.trim().is_empty() {
        return None;
    }
    Some((ctrl, rebuilt))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResolvedImagePlacement {
    Attached(ClientImageTarget),
    Standalone,
}

fn resolve_client_image_placement(
    session: &ClientSession,
    row: &RawAtomRow,
    eye_id: u32,
    eye_on_ent3: bool,
    cz: i32,
) -> ResolvedImagePlacement {
    if let Some(loc_id) = row.image_loc_id.filter(|&id| id != 0) {
        if loc_id == eye_id && eye_id != 0 && eye_on_ent3 {
            return ResolvedImagePlacement::Attached(ClientImageTarget::Entity(3));
        }
        if let Some(&attached_net) = session.entity_key_to_net.get(&SceneEntityKey::Atom(loc_id)) {
            return ResolvedImagePlacement::Attached(ClientImageTarget::Entity(attached_net));
        }
    }
    if let Some(&(turf_dm_id, turf_app_id)) = session.active_turfs.get(&(row.x, row.y)) {
        if turf_app_id != 0 && row.image_loc_id.is_none_or(|lid| lid == turf_dm_id) {
            return ResolvedImagePlacement::Attached(ClientImageTarget::Turf {
                x: row.x,
                y: row.y,
                z: cz,
            });
        }
    }
    ResolvedImagePlacement::Standalone
}

fn queue_pending_animation(
    server: &mut Ss14Server,
    session: &mut ClientSession,
    ev: AnimationEvent,
) {
    server.acquire_appearance(ev.target_appearance_id);
    session.pending_animations.push(ev);
}

fn release_stale_vis_children(
    session: &mut ClientSession,
    old_vis: &[VisChildEntry],
    keep_vis: &[VisChildEntry],
    removed_vis_nets: &mut Vec<i32>,
) {
    for entry in old_vis {
        if !keep_vis.iter().any(|k| k.net_entity == entry.net_entity) {
            session.entity_key_to_net.remove(&entry.key);
            session.net_entity_to_obj.remove(&entry.net_entity);
            session.active_vis_entities.remove(&entry.net_entity);
            removed_vis_nets.push(entry.net_entity);
        }
    }
}

enum AppInput<'a> {
    Json(&'a Json),
    Cached(&'a Ss14AppData),
}

struct ViewAtomInput<'a> {
    id: u32,
    x: i32,
    y: i32,
    rank: u8,
    name: &'a str,
    app: AppInput<'a>,
    glide: f32,
    is_image: bool,
    image_loc_id: Option<u32>,
    image_anchor_x: f32,
    image_anchor_y: f32,
    image_mouse: Option<u8>,
    image_loc_plane: Option<i32>,
}

struct ViewScreenInput<'a> {
    id: u32,
    screen_loc: &'a str,
    name: &'a str,
    app: AppInput<'a>,
}

enum ViewPayloadInput<'a> {
    Json { msg: &'a Json, is_delta: bool },
    Packet(&'a Ss14ViewPacket),
}

#[allow(clippy::too_many_arguments)]
fn apply_view_message(
    peer_id: PeerId,
    msg: &Json,
    is_delta: bool,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_ctx: &ResourceLookupCtx<'_>,
    verb_catalog: &WorldVerbCatalog,
    missing_resources: &mut HashSet<String>,
    dyn_icon_cache: &mut DynamicIconCache,
    shared_app_cache: &mut SharedAppearanceCache,
) {
    apply_view_core(
        peer_id,
        ViewPayloadInput::Json { msg, is_delta },
        server,
        sessions,
        rsc_ctx,
        verb_catalog,
        missing_resources,
        dyn_icon_cache,
        shared_app_cache,
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_ss14_view_packet(
    peer_id: PeerId,
    pkt: &Ss14ViewPacket,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_ctx: &ResourceLookupCtx<'_>,
    verb_catalog: &WorldVerbCatalog,
    missing_resources: &mut HashSet<String>,
    dyn_icon_cache: &mut DynamicIconCache,
    shared_app_cache: &mut SharedAppearanceCache,
) {
    apply_view_core(
        peer_id,
        ViewPayloadInput::Packet(pkt),
        server,
        sessions,
        rsc_ctx,
        verb_catalog,
        missing_resources,
        dyn_icon_cache,
        shared_app_cache,
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_view_core(
    peer_id: PeerId,
    input: ViewPayloadInput<'_>,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_ctx: &ResourceLookupCtx<'_>,
    verb_catalog: &WorldVerbCatalog,
    missing_resources: &mut HashSet<String>,
    dyn_icon_cache: &mut DynamicIconCache,
    shared_app_cache: &mut SharedAppearanceCache,
) {
    let Some(session) = sessions.get_mut(&peer_id) else {
        return;
    };

    let (
        is_delta,
        cx,
        cy,
        cz,
        rx,
        ry,
        tick_lag,
        world_time,
        eye_id,
        sight_flags,
        (eye_step_x, eye_step_y),
        (eye_px, eye_py),
    ) = match input {
        ViewPayloadInput::Json { msg, is_delta } => {
            let cx = msg.get("cx").and_then(Json::as_i64).unwrap_or(1) as i32;
            let cy = msg.get("cy").and_then(Json::as_i64).unwrap_or(1) as i32;
            let cz = msg.get("cz").and_then(Json::as_i64).unwrap_or(1).max(1) as i32;
            let rx = msg.get("rx").and_then(Json::as_i64).unwrap_or(7) as i32;
            let ry = msg.get("ry").and_then(Json::as_i64).unwrap_or(7) as i32;
            let tick_lag = msg.get("tl").and_then(Json::as_f64).unwrap_or(0.5) as f32;
            let world_time = json_num_f32(msg.get("wt"));
            let eye_id = msg.get("eyeId").and_then(Json::as_u64).unwrap_or(0) as u32;
            let sight_flags = json_num_i32(msg.get("sightFlags")).unwrap_or(0);
            let eye_step = msg
                .get("eyeStep")
                .and_then(Json::as_array)
                .map(|a| {
                    (
                        a.first().and_then(Json::as_f64).unwrap_or(0.0) as f32,
                        a.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32,
                    )
                })
                .unwrap_or((0.0, 0.0));
            let eye_pixel = msg
                .get("eyePixel")
                .and_then(Json::as_array)
                .map(|a| {
                    (
                        a.first().and_then(Json::as_f64).unwrap_or(0.0) as f32,
                        a.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32,
                    )
                })
                .unwrap_or((0.0, 0.0));
            (
                is_delta,
                cx,
                cy,
                cz,
                rx,
                ry,
                tick_lag,
                world_time,
                eye_id,
                sight_flags,
                eye_step,
                eye_pixel,
            )
        }
        ViewPayloadInput::Packet(pkt) => (
            pkt.is_delta,
            pkt.cx,
            pkt.cy,
            pkt.cz.max(1),
            pkt.rx,
            pkt.ry,
            pkt.tick_lag,
            pkt.world_time,
            pkt.eye_id,
            pkt.sight_flags,
            (pkt.eye_step[0], pkt.eye_step[1]),
            (pkt.eye_pixel[0], pkt.eye_pixel[1]),
        ),
    };

    let has_eye_pixel_offset = eye_px.abs() > f32::EPSILON || eye_py.abs() > f32::EPSILON;
    let cur_eye_on_ent3 = eye_id != 0 && !has_eye_pixel_offset;

    let view_dims = (
        (rx.saturating_mul(2).saturating_add(1)).clamp(1, MAX_VIEW_DIMENSION),
        (ry.saturating_mul(2).saturating_add(1)).clamp(1, MAX_VIEW_DIMENSION),
    );
    let glide_scale_20hz = if tick_lag > 0.01 { 0.5 / tick_lag } else { 1.0 };

    let icon_size = session.icon_size;
    let icon_w = (icon_size.0.max(1)) as f32;
    let icon_h = (icon_size.1.max(1)) as f32;

    let view_dims_changed = session.last_view != view_dims;
    let prev_cz = session.last_cz;
    let z_changed = prev_cz != cz;
    let prev_eye_dm_id = session.last_eye_dm_id;
    let prev_eye_on_ent3 = session.last_eye_rendered_as_entity3;
    let eye_mode_changed = prev_eye_dm_id != eye_id || prev_eye_on_ent3 != cur_eye_on_ent3;

    session.last_view = view_dims;
    session.last_cx = cx;
    session.last_cy = cy;
    session.last_cz = cz;
    session.last_eye_dm_id = eye_id;
    session.last_eye_rendered_as_entity3 = cur_eye_on_ent3;

    if view_dims_changed {
        let info = MsgUpdateClientInfo {
            icon_size: icon_size.0,
            view_x: view_dims.0,
            view_y: view_dims.1,
            show_popup_menus: session.show_popup_menus,
            cursor_resource: session.cursor_resource,
        };
        let _ = server.update_client_info(peer_id, info);
    }

    session.scratch_dirty_turfs.clear();
    session.scratch_dirty_movables.clear();
    session.scratch_dirty_client_images.clear();
    session.scratch_dirty_screens.clear();
    session.scratch_release_ids.clear();

    let mut removed_atom_nets: Vec<i32> = Vec::new();
    let mut removed_client_image_nets: Vec<i32> = Vec::new();
    let mut removed_screen_nets: Vec<i32> = Vec::new();
    let mut removed_vis_nets: Vec<i32> = Vec::new();
    let mut dirty_vis_children: Vec<VisChildEntry> = Vec::new();
    let mut row_anim_events: Vec<AnimationEvent> = Vec::new();
    let mut deferred_image_anims: Vec<(u32, AnimationEvent)> = Vec::new();
    let mut eye_particles_dirty = !is_delta || eye_mode_changed;
    let mut movables_topology_changed = !is_delta || eye_mode_changed;
    let mut turfs_topology_changed = !is_delta || z_changed;
    let mut edge_forget: HashSet<(i32, i32)> = HashSet::new();
    match input {
        ViewPayloadInput::Json { msg, .. } => {
            if let Some(arr) = msg.get("edgeForget").and_then(Json::as_array) {
                for pair in arr {
                    if let Some(coords) = pair.as_array() {
                        if let (Some(ex), Some(ey)) = (
                            json_num_i32(coords.first()),
                            json_num_i32(coords.get(1)),
                        ) {
                            edge_forget.insert((ex, ey));
                        }
                    }
                }
            }
        }
        ViewPayloadInput::Packet(pkt) => {
            for &pos in &pkt.edge_forget {
                edge_forget.insert(pos);
            }
        }
    }

    // Helper: convert & intern one atom/screen row without cloning `serde_json::Value`.
    #[allow(clippy::too_many_arguments)]
    fn build_cached_appearance(
        server: &mut Ss14Server,
        rsc_ctx: &ResourceLookupCtx<'_>,
        verb_catalog: &WorldVerbCatalog,
        missing_resources: &mut HashSet<String>,
        dyn_icon_cache: &mut DynamicIconCache,
        shared_app_cache: &mut SharedAppearanceCache,
        entity_key_to_net: &mut HashMap<SceneEntityKey, i32>,
        net_entity_to_obj: &mut HashMap<i32, u32>,
        next_net_entity: &mut i32,
        owner_id: u32,
        name: &str,
        app_input: AppInput<'_>,
        glide_20hz: f32,
        icon_size: (i32, i32),
        is_screen: bool,
        is_image: bool,
        image_loc_plane: Option<i32>,
        image_mouse: Option<u8>,
        world_time: Option<f32>,
        prev_anim_sig: Option<u64>,
        prev_anim_built: Option<Box<BuiltAnim>>,
        prev_particles_sig: Option<u64>,
        can_reuse_particles: bool,
        events_out: &mut Vec<AnimationEvent>,
    ) -> CachedAppearance {
        events_out.clear();
        let step_xy = if is_screen {
            (0.0, 0.0)
        } else {
            match app_input {
                AppInput::Cached(d) => d.step_xy,
                AppInput::Json(j) => extract_step_xy(j),
            }
        };

        let cache_flags = (u8::from(is_screen)) | (u8::from(is_image) << 1);
        let glide_bits = if glide_20hz > 0.0 {
            glide_20hz.to_bits()
        } else {
            0.0f32.to_bits()
        };
        let eff_image_mouse = if is_image { image_mouse } else { None };
        let eff_image_plane = if is_image { image_loc_plane } else { None };

        // Fast zero-JSON-parse O(1) lookup by `CachedAppearance::uid`, then by raw JSON bytes.
        let mut owned_parsed_json: Option<Arc<Json>> = None;
        let cache_key: Option<(Option<u64>, Option<&Ss14AppData>)> = match app_input {
            AppInput::Cached(d) => {
                if let Some((app_id, held_ids)) = shared_app_cache.try_acquire_by_uid(
                    server,
                    d.uid,
                    name,
                    glide_bits,
                    cache_flags,
                    eff_image_plane,
                    eff_image_mouse,
                    icon_size,
                ) {
                    return CachedAppearance {
                        app_id,
                        held_ids,
                        anim_held_ids: Vec::new(),
                        particle_held_ids: Vec::new(),
                        vis_children: Vec::new(),
                        step_xy,
                        anim_sig: None,
                        anim_built: None,
                        particles_sig: None,
                        particles: None,
                    };
                }
                if let Some((app_id, held_ids)) = shared_app_cache.try_acquire_by_raw(
                    server,
                    d.raw_hash,
                    &d.raw_json,
                    name,
                    glide_bits,
                    cache_flags,
                    eff_image_plane,
                    eff_image_mouse,
                    icon_size,
                ) {
                    shared_app_cache.insert_uid(
                        d.uid,
                        name,
                        glide_bits,
                        cache_flags,
                        eff_image_plane,
                        eff_image_mouse,
                        icon_size,
                        app_id,
                        &held_ids,
                    );
                    return CachedAppearance {
                        app_id,
                        held_ids,
                        anim_held_ids: Vec::new(),
                        particle_held_ids: Vec::new(),
                        vis_children: Vec::new(),
                        step_xy,
                        anim_sig: None,
                        anim_built: None,
                        particles_sig: None,
                        particles: None,
                    };
                }
                let (parsed, cacheable) = shared_app_cache.get_or_parse_tick_json(d.uid, &d.raw_json);
                owned_parsed_json = Some(parsed);
                if cacheable {
                    Some((None, Some(d)))
                } else {
                    None
                }
            }
            AppInput::Json(app_json) => {
                if appearance_json_is_static_cacheable(app_json, 0) {
                    let h = SharedAppearanceCache::compute_key_hash(
                        name,
                        glide_bits,
                        cache_flags,
                        eff_image_plane,
                        eff_image_mouse,
                        icon_size,
                        app_json,
                    );
                    if let Some((app_id, held_ids)) = shared_app_cache.try_acquire(
                        server,
                        h,
                        name,
                        glide_bits,
                        cache_flags,
                        eff_image_plane,
                        eff_image_mouse,
                        icon_size,
                        app_json,
                    ) {
                        return CachedAppearance {
                            app_id,
                            held_ids,
                            anim_held_ids: Vec::new(),
                            particle_held_ids: Vec::new(),
                            vis_children: Vec::new(),
                            step_xy,
                            anim_sig: None,
                            anim_built: None,
                            particles_sig: None,
                            particles: None,
                        };
                    }
                    Some((Some(h), None))
                } else {
                    None
                }
            }
        };

        let app_json: &Json = match (&owned_parsed_json, app_input) {
            (Some(j), _) => j.as_ref(),
            (None, AppInput::Json(j)) => j,
            (None, AppInput::Cached(_)) => unreachable!("Cached miss always parses locally"),
        };
        let mut held_ids: Vec<u32> = Vec::with_capacity(4);
        let mut vis_collector = VisChildCollector {
            owner_id,
            owner_is_screen: is_screen,
            entity_key_to_net,
            net_entity_to_obj,
            next_net_entity,
            ordinals: HashMap::new(),
            entries: Vec::new(),
        };
        let mut base_app = convert_appearance_json(
            server,
            rsc_ctx,
            verb_catalog,
            missing_resources,
            dyn_icon_cache,
            &mut held_ids,
            Some(&mut vis_collector),
            name,
            app_json,
            glide_20hz,
            icon_size,
            is_screen,
            is_image,
            image_mouse,
            0,
        );
        let vis_children = vis_collector.entries;
        if is_image && base_app.plane == -32767 {
            if let Some(lp) = image_loc_plane {
                base_app.plane = lp;
            }
        }
        let anim_sig = compute_anim_signature(app_json);
        let mut anim_held_ids: Vec<u32> = Vec::new();
        let mut anim_built: Option<Box<BuiltAnim>> = None;
        let final_app = if let Some(sig) = anim_sig {
            let running = prev_anim_built.filter(|_| prev_anim_sig == Some(sig));
            if let Some(built) = running.as_ref().filter(|b| b.base == base_app) {
                let start = built.start.clone();
                anim_built = running;
                start
            } else {
                // The client drops a running animation with every new appearance
                let rebased = running
                    .and(world_time)
                    .and_then(|wt| animation_from_now(app_json, wt));
                let start = build_row_animations(
                    server,
                    rsc_ctx,
                    missing_resources,
                    dyn_icon_cache,
                    &base_app,
                    rebased.as_ref().unwrap_or(app_json),
                    step_xy,
                    world_time,
                    true,
                    &mut anim_held_ids,
                    events_out,
                );
                anim_built = Some(Box::new(BuiltAnim { base: base_app, start: start.clone() }));
                start
            }
        } else {
            base_app
        };
        let app_id = server.intern_appearance(final_app);
        held_ids.push(app_id);

        if let Some((json_hash_opt, cached_opt)) = cache_key {
            if vis_children.is_empty() && anim_sig.is_none() {
                if let Some(h) = json_hash_opt {
                    shared_app_cache.insert(
                        h,
                        name,
                        glide_bits,
                        cache_flags,
                        eff_image_plane,
                        eff_image_mouse,
                        icon_size,
                        app_json,
                        app_id,
                        &held_ids,
                    );
                }
                if let Some(d) = cached_opt {
                    shared_app_cache.insert_raw(
                        d.raw_hash,
                        &d.raw_json,
                        name,
                        glide_bits,
                        cache_flags,
                        eff_image_plane,
                        eff_image_mouse,
                        icon_size,
                        app_id,
                        &held_ids,
                    );
                    shared_app_cache.insert_uid(
                        d.uid,
                        name,
                        glide_bits,
                        cache_flags,
                        eff_image_plane,
                        eff_image_mouse,
                        icon_size,
                        app_id,
                        &held_ids,
                    );
                }
            }
        }

        let particles_sig = if is_screen {
            None
        } else {
            compute_particles_signature(app_json)
        };
        let mut particle_held_ids: Vec<u32> = Vec::new();
        let particles = if let Some(sig) = particles_sig {
            if can_reuse_particles && prev_particles_sig == Some(sig) {
                None
            } else {
                app_json.get("particles").and_then(|pv| {
                    parse_particles_json(
                        server,
                        rsc_ctx,
                        missing_resources,
                        dyn_icon_cache,
                        &mut particle_held_ids,
                        pv,
                    )
                })
            }
        } else {
            None
        };

        CachedAppearance {
            app_id,
            held_ids,
            anim_held_ids,
            particle_held_ids,
            vis_children,
            step_xy,
            anim_sig,
            anim_built,
            particles_sig,
            particles,
        }
    }

    if !is_delta {
        // Full `view`: rebuild row caches while preserving existing net_entity IDs and
        // reusing unchanged animation/particle signatures; release old held appearances at the end.
        let mut old_atoms = std::mem::take(&mut session.atoms);
        let mut old_screen = std::mem::take(&mut session.screen);
        let old_active_turfs = std::mem::take(&mut session.active_turfs);
        if z_changed {
            session.turf_coords_to_obj.clear();
            session.active_turf_coords.clear();
        }

        let mut ingest_full_atom = |raw: ViewAtomInput<'_>| {
            let prev_anim_built =
                old_atoms.get(&raw.id).and_then(|r| r.cached.anim_built.clone());
            let (prev_anim_sig, prev_particles_sig, can_reuse_particles, was_movable) =
                match old_atoms.get(&raw.id) {
                    Some(old_r) => (
                        old_r.cached.anim_sig,
                        old_r.cached.particles_sig,
                        old_r.cached.particles.is_some(),
                        old_r.is_movable()
                            && !(old_r.id == prev_eye_dm_id && prev_eye_on_ent3),
                    ),
                    None => (None, None, false, false),
                };
            let glide_20hz = (raw.glide * glide_scale_20hz).max(0.0);
            let mut cached = build_cached_appearance(
                server,
                rsc_ctx,
                verb_catalog,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
                &mut session.entity_key_to_net,
                &mut session.net_entity_to_obj,
                &mut session.next_net_entity,
                raw.id,
                raw.name,
                raw.app,
                glide_20hz,
                icon_size,
                false,
                raw.is_image,
                raw.image_loc_plane,
                raw.image_mouse,
                world_time,
                prev_anim_sig,
                prev_anim_built,
                prev_particles_sig,
                can_reuse_particles,
                &mut row_anim_events,
            );
            if cached.anim_sig.is_some() && cached.anim_held_ids.is_empty() {
                if let Some(old_row) = old_atoms.get_mut(&raw.id) {
                    cached.anim_held_ids = std::mem::take(&mut old_row.cached.anim_held_ids);
                }
            }
            if can_reuse_particles
                && cached.particles_sig.is_some()
                && cached.particles_sig == prev_particles_sig
            {
                if let Some(old_row) = old_atoms.get_mut(&raw.id) {
                    cached.particles = std::mem::take(&mut old_row.cached.particles);
                    cached.particle_held_ids =
                        std::mem::take(&mut old_row.cached.particle_held_ids);
                    old_row.cached.particles_sig = None;
                }
            }
            let particles_changed = cached.particles_sig != prev_particles_sig;
            let has_particles = cached.particles.is_some();
            let app_id = cached.app_id;
            if !cached.vis_children.is_empty() {
                dirty_vis_children.extend(cached.vis_children.iter().cloned());
            }
            let row = RawAtomRow {
                id: raw.id,
                x: raw.x,
                y: raw.y,
                rank: raw.rank,
                name: raw.name.to_string(),
                is_image: raw.is_image,
                image_loc_id: raw.image_loc_id,
                image_anchor_x: raw.image_anchor_x,
                image_anchor_y: raw.image_anchor_y,
                standalone_app_id: None,
                cached,
            };
            let is_turf = row.is_turf();
            let is_image = row.is_image;
            let is_eye_ent = raw.id == eye_id && cur_eye_on_ent3 && !is_image;

            if let Some(mut dup) = session.atoms.insert(raw.id, row) {
                let keep_vis = session.atoms[&raw.id].cached.vis_children.clone();
                release_stale_vis_children(
                    session,
                    &dup.cached.vis_children,
                    &keep_vis,
                    &mut removed_vis_nets,
                );
                dup.drain_all_held_into(&mut session.scratch_release_ids);
            }

            if let Some(mut tm) = session.trailing_movables.remove(&raw.id) {
                let keep_vis = session.atoms[&raw.id].cached.vis_children.clone();
                release_stale_vis_children(
                    session,
                    &tm.vis_children,
                    &keep_vis,
                    &mut removed_vis_nets,
                );
                session.scratch_release_ids.append(&mut tm.held_ids);
                if !is_turf && !is_image && !is_eye_ent {
                    session
                        .entity_key_to_net
                        .insert(SceneEntityKey::Atom(raw.id), tm.net_entity);
                    session.net_entity_to_obj.insert(tm.net_entity, raw.id);
                } else {
                    removed_atom_nets.push(tm.net_entity);
                }
            }

            if is_turf {
                session.active_turfs.insert((raw.x, raw.y), (raw.id, app_id));
                session.turf_coords_to_obj.insert((raw.x, raw.y, cz), raw.id);
                if z_changed
                    || old_active_turfs.get(&(raw.x, raw.y)).map(|&(_, a)| a) != Some(app_id)
                {
                    session.scratch_dirty_turfs.insert((raw.x, raw.y));
                }
                if !row_anim_events.is_empty() {
                    for mut ev in row_anim_events.drain(..) {
                        ev.entity = 0;
                        ev.turf_id = Some(app_id);
                        queue_pending_animation(server, session, ev);
                    }
                }
            } else if is_image {
                session.scratch_dirty_client_images.push(raw.id);
                for ev in row_anim_events.drain(..) {
                    deferred_image_anims.push((raw.id, ev));
                }
            } else {
                let target_net = if is_eye_ent {
                    if particles_changed || has_particles {
                        eye_particles_dirty = true;
                    }
                    3
                } else {
                    let particles_dirty =
                        particles_changed || (!was_movable && has_particles);
                    session
                        .scratch_dirty_movables
                        .push((raw.id, particles_dirty));
                    session.alloc_net_entity(SceneEntityKey::Atom(raw.id), raw.id)
                };
                if !row_anim_events.is_empty() {
                    for mut ev in row_anim_events.drain(..) {
                        ev.entity = target_net;
                        ev.turf_id = None;
                        queue_pending_animation(server, session, ev);
                    }
                }
            }
        };

        match input {
            ViewPayloadInput::Json { msg, .. } => {
                if let Some(arr) = msg.get("atoms").and_then(Json::as_array) {
                    for row_val in arr {
                        let Some(raw) = borrow_atom_row(row_val) else {
                            continue;
                        };
                        ingest_full_atom(ViewAtomInput {
                            id: raw.id,
                            x: raw.x,
                            y: raw.y,
                            rank: raw.rank,
                            name: raw.name,
                            app: AppInput::Json(raw.app),
                            glide: raw.glide,
                            is_image: raw.is_image,
                            image_loc_id: raw.image_loc_id,
                            image_anchor_x: raw.image_anchor_x,
                            image_anchor_y: raw.image_anchor_y,
                            image_mouse: raw.image_mouse,
                            image_loc_plane: raw.image_loc_plane,
                        });
                    }
                }
            }
            ViewPayloadInput::Packet(pkt) => {
                for raw in &pkt.atoms {
                    ingest_full_atom(ViewAtomInput {
                        id: raw.id,
                        x: raw.x,
                        y: raw.y,
                        rank: raw.rank,
                        name: &raw.name,
                        app: AppInput::Cached(&raw.app),
                        glide: raw.glide,
                        is_image: raw.is_image,
                        image_loc_id: raw.image_loc_id,
                        image_anchor_x: raw.image_anchor_x,
                        image_anchor_y: raw.image_anchor_y,
                        image_mouse: raw.image_mouse,
                        image_loc_plane: raw.image_loc_plane,
                    });
                }
            }
        }

        for &(ox, oy) in old_active_turfs.keys() {
            if !session.active_turfs.contains_key(&(ox, oy)) {
                if !z_changed {
                    session.scratch_dirty_turfs.insert((ox, oy));
                }
                session.turf_coords_to_obj.remove(&(ox, oy, prev_cz));
                session.turf_coords_to_obj.remove(&(ox, oy, cz));
            }
        }

        for (old_id, mut old_row) in old_atoms {
            let survives_as_movable = session
                .atoms
                .get(&old_id)
                .is_some_and(|r| r.is_movable() && !(r.id == eye_id && cur_eye_on_ent3));
            let retain_trailing_turf = old_row.is_turf()
                && !z_changed
                && !session.active_turfs.contains_key(&(old_row.x, old_row.y))
                && !edge_forget.contains(&(old_row.x, old_row.y))
                && is_in_trailing_edge_ring(old_row.x, old_row.y, cx, cy, rx, ry);
            let retain_trailing_movable = old_row.is_movable()
                && !survives_as_movable
                && !z_changed
                && old_id != eye_id
                && !session.atoms.contains_key(&old_id)
                && !edge_forget.contains(&(old_row.x, old_row.y))
                && is_in_trailing_edge_ring(old_row.x, old_row.y, cx, cy, rx, ry);

            if retain_trailing_turf {
                old_row.drain_non_base_held_into(&mut session.scratch_release_ids);
                let new_vis = std::mem::take(&mut old_row.cached.vis_children);
                if let Some(mut prev_tt) = session.trailing_turfs.insert(
                    (old_row.x, old_row.y),
                    TrailingTurf {
                        app_id: old_row.cached.app_id,
                        held_ids: std::mem::take(&mut old_row.cached.held_ids),
                        vis_children: new_vis,
                    },
                ) {
                    session.scratch_release_ids.append(&mut prev_tt.held_ids);
                    if !prev_tt.vis_children.is_empty() {
                        let keep_vis = session
                            .trailing_turfs
                            .get(&(old_row.x, old_row.y))
                            .map(|tt| tt.vis_children.clone())
                            .unwrap_or_default();
                        release_stale_vis_children(
                            session,
                            &prev_tt.vis_children,
                            &keep_vis,
                            &mut removed_vis_nets,
                        );
                    }
                }
            } else if retain_trailing_movable {
                if let Some(net_entity) = session
                    .entity_key_to_net
                    .remove(&SceneEntityKey::Atom(old_id))
                {
                    session.net_entity_to_obj.remove(&net_entity);
                    old_row.drain_non_base_held_into(&mut session.scratch_release_ids);
                    if let Some(mut prev_tm) = session.trailing_movables.insert(
                        old_id,
                        TrailingMovable {
                            net_entity,
                            x: old_row.x,
                            y: old_row.y,
                            held_ids: std::mem::take(&mut old_row.cached.held_ids),
                            vis_children: std::mem::take(&mut old_row.cached.vis_children),
                        },
                    ) {
                        session.scratch_release_ids.append(&mut prev_tm.held_ids);
                        release_stale_vis_children(
                            session,
                            &prev_tm.vis_children,
                            &[],
                            &mut removed_vis_nets,
                        );
                        removed_atom_nets.push(prev_tm.net_entity);
                    }
                } else {
                    if !old_row.cached.vis_children.is_empty() {
                        release_stale_vis_children(
                            session,
                            &old_row.cached.vis_children,
                            &[],
                            &mut removed_vis_nets,
                        );
                    }
                    old_row.drain_all_held_into(&mut session.scratch_release_ids);
                }
            } else {
                if !old_row.cached.vis_children.is_empty() {
                    let keep_vis: Vec<VisChildEntry> = session
                        .atoms
                        .get(&old_id)
                        .map(|r| r.cached.vis_children.clone())
                        .unwrap_or_default();
                    release_stale_vis_children(
                        session,
                        &old_row.cached.vis_children,
                        &keep_vis,
                        &mut removed_vis_nets,
                    );
                }
                old_row.drain_all_held_into(&mut session.scratch_release_ids);
                if !survives_as_movable {
                    if let Some(net_id) = session
                        .entity_key_to_net
                        .remove(&SceneEntityKey::Atom(old_id))
                    {
                        session.net_entity_to_obj.remove(&net_id);
                        removed_atom_nets.push(net_id);
                    }
                }
            }
            let survives_as_image = session.atoms.get(&old_id).is_some_and(|r| r.is_image);
            if !survives_as_image {
                session.active_client_images.remove(&old_id);
                if let Some(net_id) = session
                    .entity_key_to_net
                    .remove(&SceneEntityKey::ClientImage(old_id))
                {
                    session.net_entity_to_obj.remove(&net_id);
                    removed_client_image_nets.push(net_id);
                }
                if let Some(net_id) = session.active_standalone_images.remove(&old_id) {
                    session
                        .entity_key_to_net
                        .remove(&SceneEntityKey::StandaloneImage(old_id));
                    session.net_entity_to_obj.remove(&net_id);
                    removed_atom_nets.push(net_id);
                }
            }
        }

        let mut ingest_full_screen = |raw: ViewScreenInput<'_>| {
            let prev_anim_sig = old_screen.get(&raw.id).and_then(|r| r.cached.anim_sig);
            let prev_anim_built =
                old_screen.get(&raw.id).and_then(|r| r.cached.anim_built.clone());
            let mut cached = build_cached_appearance(
                server,
                rsc_ctx,
                verb_catalog,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
                &mut session.entity_key_to_net,
                &mut session.net_entity_to_obj,
                &mut session.next_net_entity,
                raw.id,
                raw.name,
                raw.app,
                0.0,
                icon_size,
                true,
                false,
                None,
                None,
                world_time,
                prev_anim_sig,
                prev_anim_built,
                None,
                false,
                &mut row_anim_events,
            );
            if cached.anim_sig.is_some() && cached.anim_held_ids.is_empty() {
                if let Some(old_row) = old_screen.get_mut(&raw.id) {
                    cached.anim_held_ids = std::mem::take(&mut old_row.cached.anim_held_ids);
                }
            }
            if !cached.vis_children.is_empty() {
                dirty_vis_children.extend(cached.vis_children.iter().cloned());
            }
            let parsed_screen_loc = parse_screen_loc_with_icon_size(raw.screen_loc, icon_size);
            let depends_on_view_dims = parsed_screen_loc
                .as_ref()
                .is_some_and(screen_loc_depends_on_view_dims);
            let has_loc = parsed_screen_loc.is_some();
            let row = RawScreenRow {
                id: raw.id,
                name: raw.name.to_string(),
                parsed_screen_loc,
                depends_on_view_dims,
                cached,
            };
            if let Some(mut dup) = session.screen.insert(raw.id, row) {
                let keep_vis = session.screen[&raw.id].cached.vis_children.clone();
                release_stale_vis_children(
                    session,
                    &dup.cached.vis_children,
                    &keep_vis,
                    &mut removed_vis_nets,
                );
                dup.cached.drain_held_into(&mut session.scratch_release_ids);
            }
            session.scratch_dirty_screens.push(raw.id);
            if has_loc && !row_anim_events.is_empty() {
                let net_id = session.alloc_net_entity(SceneEntityKey::Screen(raw.id), raw.id);
                for mut ev in row_anim_events.drain(..) {
                    ev.entity = net_id;
                    ev.turf_id = None;
                    queue_pending_animation(server, session, ev);
                }
            } else {
                row_anim_events.clear();
            }
        };

        match input {
            ViewPayloadInput::Json { msg, .. } => {
                if let Some(arr) = msg.get("screen").and_then(Json::as_array) {
                    for row_val in arr {
                        let Some(raw) = borrow_screen_row(row_val) else {
                            continue;
                        };
                        ingest_full_screen(ViewScreenInput {
                            id: raw.id,
                            screen_loc: raw.screen_loc,
                            name: raw.name,
                            app: AppInput::Json(raw.app),
                        });
                    }
                }
            }
            ViewPayloadInput::Packet(pkt) => {
                for raw in &pkt.screen {
                    ingest_full_screen(ViewScreenInput {
                        id: raw.id,
                        screen_loc: &raw.screen_loc,
                        name: &raw.name,
                        app: AppInput::Cached(&raw.app),
                    });
                }
            }
        }

        for (old_id, mut old_row) in old_screen {
            if !old_row.cached.vis_children.is_empty() {
                let keep_vis: Vec<VisChildEntry> = session
                    .screen
                    .get(&old_id)
                    .map(|r| r.cached.vis_children.clone())
                    .unwrap_or_default();
                release_stale_vis_children(
                    session,
                    &old_row.cached.vis_children,
                    &keep_vis,
                    &mut removed_vis_nets,
                );
            }
            old_row
                .cached
                .drain_held_into(&mut session.scratch_release_ids);
            if !session.screen.contains_key(&old_id) {
                if let Some(net_id) = session
                    .entity_key_to_net
                    .remove(&SceneEntityKey::Screen(old_id))
                {
                    session.net_entity_to_obj.remove(&net_id);
                    removed_screen_nets.push(net_id);
                }
            }
        }
    } else {
        // Incremental `view_delta` / `Ss14ViewPacket`: ONLY convert/intern changed rows
        // and apply direct evictions & pose-only transform updates.
        let mut evict_atom_id = |session: &mut ClientSession, id: u32| {
            if let Some(mut old_row) = session.atoms.remove(&id) {
                if old_row.is_turf() {
                    let was_active = session
                        .active_turfs
                        .get(&(old_row.x, old_row.y))
                        .is_some_and(|&(tid, _)| tid == old_row.id);
                    if was_active {
                        session.active_turfs.remove(&(old_row.x, old_row.y));
                        session
                            .turf_coords_to_obj
                            .remove(&(old_row.x, old_row.y, prev_cz));
                        turfs_topology_changed = true;
                    }
                    if was_active
                        && !z_changed
                        && !edge_forget.contains(&(old_row.x, old_row.y))
                        && is_in_trailing_edge_ring(old_row.x, old_row.y, cx, cy, rx, ry)
                    {
                        old_row.drain_non_base_held_into(&mut session.scratch_release_ids);
                        let new_vis = std::mem::take(&mut old_row.cached.vis_children);
                        if let Some(mut prev_tt) = session.trailing_turfs.insert(
                            (old_row.x, old_row.y),
                            TrailingTurf {
                                app_id: old_row.cached.app_id,
                                held_ids: std::mem::take(&mut old_row.cached.held_ids),
                                vis_children: new_vis,
                            },
                        ) {
                            session.scratch_release_ids.append(&mut prev_tt.held_ids);
                            if !prev_tt.vis_children.is_empty() {
                                let keep_vis = session
                                    .trailing_turfs
                                    .get(&(old_row.x, old_row.y))
                                    .map(|tt| tt.vis_children.clone())
                                    .unwrap_or_default();
                                release_stale_vis_children(
                                    session,
                                    &prev_tt.vis_children,
                                    &keep_vis,
                                    &mut removed_vis_nets,
                                );
                            }
                        }
                    } else {
                        if !old_row.cached.vis_children.is_empty() {
                            release_stale_vis_children(
                                session,
                                &old_row.cached.vis_children,
                                &[],
                                &mut removed_vis_nets,
                            );
                        }
                        old_row.drain_all_held_into(&mut session.scratch_release_ids);
                        if was_active {
                            session.scratch_dirty_turfs.insert((old_row.x, old_row.y));
                        }
                    }
                } else if old_row.is_image {
                    if !old_row.cached.vis_children.is_empty() {
                        release_stale_vis_children(
                            session,
                            &old_row.cached.vis_children,
                            &[],
                            &mut removed_vis_nets,
                        );
                    }
                    old_row.drain_all_held_into(&mut session.scratch_release_ids);
                    session.active_client_images.remove(&old_row.id);
                    if let Some(net_id) = session
                        .entity_key_to_net
                        .remove(&SceneEntityKey::ClientImage(old_row.id))
                    {
                        session.net_entity_to_obj.remove(&net_id);
                        removed_client_image_nets.push(net_id);
                    }
                    if let Some(net_id) = session.active_standalone_images.remove(&old_row.id) {
                        session
                            .entity_key_to_net
                            .remove(&SceneEntityKey::StandaloneImage(old_row.id));
                        session.net_entity_to_obj.remove(&net_id);
                        removed_atom_nets.push(net_id);
                    }
                } else {
                    if old_row.id == eye_id && cur_eye_on_ent3 {
                        eye_particles_dirty = true;
                    }
                    let retain_trailing = !z_changed
                        && old_row.id != eye_id
                        && !edge_forget.contains(&(old_row.x, old_row.y))
                        && is_in_trailing_edge_ring(old_row.x, old_row.y, cx, cy, rx, ry);
                    if retain_trailing {
                        if let Some(net_entity) = session
                            .entity_key_to_net
                            .remove(&SceneEntityKey::Atom(old_row.id))
                        {
                            session.net_entity_to_obj.remove(&net_entity);
                            movables_topology_changed = true;
                            old_row.drain_non_base_held_into(&mut session.scratch_release_ids);
                            if let Some(mut prev_tm) = session.trailing_movables.insert(
                                old_row.id,
                                TrailingMovable {
                                    net_entity,
                                    x: old_row.x,
                                    y: old_row.y,
                                    held_ids: std::mem::take(&mut old_row.cached.held_ids),
                                    vis_children: std::mem::take(&mut old_row.cached.vis_children),
                                },
                            ) {
                                session.scratch_release_ids.append(&mut prev_tm.held_ids);
                                release_stale_vis_children(
                                    session,
                                    &prev_tm.vis_children,
                                    &[],
                                    &mut removed_vis_nets,
                                );
                                removed_atom_nets.push(prev_tm.net_entity);
                            }
                            return;
                        }
                    }
                    if !old_row.cached.vis_children.is_empty() {
                        release_stale_vis_children(
                            session,
                            &old_row.cached.vis_children,
                            &[],
                            &mut removed_vis_nets,
                        );
                    }
                    old_row.drain_all_held_into(&mut session.scratch_release_ids);
                    if let Some(net_id) = session
                        .entity_key_to_net
                        .remove(&SceneEntityKey::Atom(old_row.id))
                    {
                        session.net_entity_to_obj.remove(&net_id);
                        removed_atom_nets.push(net_id);
                        movables_topology_changed = true;
                    }
                }
            }
        };

        let has_atom_order = match input {
            ViewPayloadInput::Json { msg, .. } => {
                if let Some(order_arr) = msg.get("atom_order").and_then(Json::as_array) {
                    session.scratch_keep_ids.clear();
                    session.scratch_keep_ids.reserve(order_arr.len());
                    for v in order_arr {
                        if let Some(id) = v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                            session.scratch_keep_ids.insert(id);
                        }
                    }
                    let mut evicted_ids: Vec<u32> = Vec::new();
                    for &id in session.atoms.keys() {
                        if !session.scratch_keep_ids.contains(&id) {
                            evicted_ids.push(id);
                        }
                    }
                    for id in evicted_ids {
                        evict_atom_id(session, id);
                    }
                    true
                } else {
                    false
                }
            }
            ViewPayloadInput::Packet(pkt) => {
                for &id in &pkt.removed_atoms {
                    evict_atom_id(session, id);
                }
                for pose in &pkt.pose_deltas {
                    let dirty_movable = if let Some(row) = session.atoms.get_mut(&pose.id) {
                        if row.is_movable() {
                            let was_movable_ent =
                                !(row.id == prev_eye_dm_id && prev_eye_on_ent3);
                            let has_particles = row.cached.particles.is_some();
                            row.x = pose.x;
                            row.y = pose.y;
                            row.cached.step_xy = (pose.step_x, pose.step_y);
                            let is_eye_ent = row.id == eye_id && cur_eye_on_ent3;
                            if !is_eye_ent {
                                if !was_movable_ent {
                                    movables_topology_changed = true;
                                }
                                let particles_dirty = !was_movable_ent && has_particles;
                                Some((row.id, particles_dirty))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some((row_id, particles_dirty)) = dirty_movable {
                        session
                            .scratch_dirty_movables
                            .push((row_id, particles_dirty));
                        session.alloc_net_entity(SceneEntityKey::Atom(row_id), row_id);
                    }
                }
                false
            }
        };

        let mut ingest_delta_atom = |session: &mut ClientSession, raw: ViewAtomInput<'_>| {
            let prev_anim_built =
                session.atoms.get(&raw.id).and_then(|r| r.cached.anim_built.clone());
            let (prev_anim_sig, prev_particles_sig, can_reuse_particles, was_movable) =
                match session.atoms.get(&raw.id) {
                    Some(old_r) => (
                        old_r.cached.anim_sig,
                        old_r.cached.particles_sig,
                        old_r.cached.particles.is_some(),
                        old_r.is_movable()
                            && !(old_r.id == prev_eye_dm_id && prev_eye_on_ent3),
                    ),
                    None => (None, None, false, false),
                };
            let glide_20hz = (raw.glide * glide_scale_20hz).max(0.0);
            let cached = build_cached_appearance(
                server,
                rsc_ctx,
                verb_catalog,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
                &mut session.entity_key_to_net,
                &mut session.net_entity_to_obj,
                &mut session.next_net_entity,
                raw.id,
                raw.name,
                raw.app,
                glide_20hz,
                icon_size,
                false,
                raw.is_image,
                raw.image_loc_plane,
                raw.image_mouse,
                world_time,
                prev_anim_sig,
                prev_anim_built,
                prev_particles_sig,
                can_reuse_particles,
                &mut row_anim_events,
            );
            let preserve_anim_held =
                cached.anim_sig.is_some() && cached.anim_held_ids.is_empty();
            let preserve_particles = can_reuse_particles
                && cached.particles_sig.is_some()
                && cached.particles_sig == prev_particles_sig;
            let particles_changed = cached.particles_sig != prev_particles_sig;
            let has_particles = cached.particles.is_some() || preserve_particles;
            let app_id = cached.app_id;
            if !cached.vis_children.is_empty() {
                dirty_vis_children.extend(cached.vis_children.iter().cloned());
            }
            let new_row = RawAtomRow {
                id: raw.id,
                x: raw.x,
                y: raw.y,
                rank: raw.rank,
                name: raw.name.to_string(),
                is_image: raw.is_image,
                image_loc_id: raw.image_loc_id,
                image_anchor_x: raw.image_anchor_x,
                image_anchor_y: raw.image_anchor_y,
                standalone_app_id: None,
                cached,
            };
            let is_turf = new_row.is_turf();
            let is_image = new_row.is_image;
            let is_eye_ent = raw.id == eye_id && cur_eye_on_ent3 && !is_image;

            if let Some(mut old_row) = session.atoms.insert(raw.id, new_row) {
                if !old_row.cached.vis_children.is_empty() {
                    let keep_vis = session.atoms[&raw.id].cached.vis_children.clone();
                    release_stale_vis_children(
                        session,
                        &old_row.cached.vis_children,
                        &keep_vis,
                        &mut removed_vis_nets,
                    );
                }
                if preserve_anim_held {
                    if let Some(cur) = session.atoms.get_mut(&raw.id) {
                        cur.cached.anim_held_ids =
                            std::mem::take(&mut old_row.cached.anim_held_ids);
                    }
                }
                if preserve_particles {
                    if let Some(cur) = session.atoms.get_mut(&raw.id) {
                        cur.cached.particles = std::mem::take(&mut old_row.cached.particles);
                        cur.cached.particle_held_ids =
                            std::mem::take(&mut old_row.cached.particle_held_ids);
                    }
                }
                old_row.drain_all_held_into(&mut session.scratch_release_ids);
                if old_row.is_turf()
                    && (!is_turf || old_row.x != raw.x || old_row.y != raw.y)
                    && session
                        .active_turfs
                        .get(&(old_row.x, old_row.y))
                        .is_some_and(|&(tid, _)| tid == old_row.id)
                {
                    session.active_turfs.remove(&(old_row.x, old_row.y));
                    session
                        .turf_coords_to_obj
                        .remove(&(old_row.x, old_row.y, prev_cz));
                    session.scratch_dirty_turfs.insert((old_row.x, old_row.y));
                    turfs_topology_changed = true;
                }
                if old_row.is_image && !is_image {
                    session.active_client_images.remove(&old_row.id);
                    if let Some(net_id) = session
                        .entity_key_to_net
                        .remove(&SceneEntityKey::ClientImage(old_row.id))
                    {
                        session.net_entity_to_obj.remove(&net_id);
                        removed_client_image_nets.push(net_id);
                    }
                    if let Some(net_id) = session.active_standalone_images.remove(&old_row.id) {
                        session
                            .entity_key_to_net
                            .remove(&SceneEntityKey::StandaloneImage(old_row.id));
                        session.net_entity_to_obj.remove(&net_id);
                        removed_atom_nets.push(net_id);
                    }
                }
                if old_row.is_movable() && (is_turf || is_image || is_eye_ent) {
                    if let Some(net_id) = session
                        .entity_key_to_net
                        .remove(&SceneEntityKey::Atom(old_row.id))
                    {
                        session.net_entity_to_obj.remove(&net_id);
                        removed_atom_nets.push(net_id);
                        movables_topology_changed = true;
                    }
                }
            }

            if let Some(mut tm) = session.trailing_movables.remove(&raw.id) {
                let keep_vis = session.atoms[&raw.id].cached.vis_children.clone();
                release_stale_vis_children(
                    session,
                    &tm.vis_children,
                    &keep_vis,
                    &mut removed_vis_nets,
                );
                session.scratch_release_ids.append(&mut tm.held_ids);
                if !is_turf && !is_image && !is_eye_ent {
                    session
                        .entity_key_to_net
                        .insert(SceneEntityKey::Atom(raw.id), tm.net_entity);
                    session.net_entity_to_obj.insert(tm.net_entity, raw.id);
                } else {
                    removed_atom_nets.push(tm.net_entity);
                }
            }

            if is_turf {
                let prev_tid = session.active_turfs.get(&(raw.x, raw.y)).map(|&(t, _)| t);
                if prev_tid != Some(raw.id) {
                    turfs_topology_changed = true;
                }
                session.active_turfs.insert((raw.x, raw.y), (raw.id, app_id));
                session.turf_coords_to_obj.insert((raw.x, raw.y, cz), raw.id);
                session.scratch_dirty_turfs.insert((raw.x, raw.y));
                if !row_anim_events.is_empty() {
                    for mut ev in row_anim_events.drain(..) {
                        ev.entity = 0;
                        ev.turf_id = Some(app_id);
                        queue_pending_animation(server, session, ev);
                    }
                }
            } else if is_image {
                session.scratch_dirty_client_images.push(raw.id);
                for ev in row_anim_events.drain(..) {
                    deferred_image_anims.push((raw.id, ev));
                }
            } else {
                let target_net = if is_eye_ent {
                    if particles_changed {
                        eye_particles_dirty = true;
                    }
                    3
                } else {
                    if !was_movable {
                        movables_topology_changed = true;
                    }
                    let particles_dirty =
                        particles_changed || (!was_movable && has_particles);
                    session
                        .scratch_dirty_movables
                        .push((raw.id, particles_dirty));
                    session.alloc_net_entity(SceneEntityKey::Atom(raw.id), raw.id)
                };
                if !row_anim_events.is_empty() {
                    for mut ev in row_anim_events.drain(..) {
                        ev.entity = target_net;
                        ev.turf_id = None;
                        queue_pending_animation(server, session, ev);
                    }
                }
            }
        };

        match input {
            ViewPayloadInput::Json { msg, .. } => {
                if let Some(arr) = msg.get("atoms").and_then(Json::as_array) {
                    for row_val in arr {
                        let Some(raw) = borrow_atom_row(row_val) else {
                            continue;
                        };
                        if has_atom_order && !session.scratch_keep_ids.contains(&raw.id) {
                            continue;
                        }
                        ingest_delta_atom(
                            session,
                            ViewAtomInput {
                            id: raw.id,
                            x: raw.x,
                            y: raw.y,
                            rank: raw.rank,
                            name: raw.name,
                            app: AppInput::Json(raw.app),
                            glide: raw.glide,
                            is_image: raw.is_image,
                            image_loc_id: raw.image_loc_id,
                            image_anchor_x: raw.image_anchor_x,
                            image_anchor_y: raw.image_anchor_y,
                            image_mouse: raw.image_mouse,
                            image_loc_plane: raw.image_loc_plane,
                        });
                    }
                }
            }
            ViewPayloadInput::Packet(pkt) => {
                for raw in &pkt.atoms {
                    ingest_delta_atom(
                        session,
                        ViewAtomInput {
                        id: raw.id,
                        x: raw.x,
                        y: raw.y,
                        rank: raw.rank,
                        name: &raw.name,
                        app: AppInput::Cached(&raw.app),
                        glide: raw.glide,
                        is_image: raw.is_image,
                        image_loc_id: raw.image_loc_id,
                        image_anchor_x: raw.image_anchor_x,
                        image_anchor_y: raw.image_anchor_y,
                        image_mouse: raw.image_mouse,
                        image_loc_plane: raw.image_loc_plane,
                    });
                }
            }
        }

        // Handle screen_order / removed_screen eviction & incremental screen updates
        let mut evict_screen_id = |session: &mut ClientSession, id: u32| {
            if let Some(mut old_row) = session.screen.remove(&id) {
                if !old_row.cached.vis_children.is_empty() {
                    release_stale_vis_children(
                        session,
                        &old_row.cached.vis_children,
                        &[],
                        &mut removed_vis_nets,
                    );
                }
                old_row
                    .cached
                    .drain_held_into(&mut session.scratch_release_ids);
                if let Some(net_id) = session
                    .entity_key_to_net
                    .remove(&SceneEntityKey::Screen(old_row.id))
                {
                    session.net_entity_to_obj.remove(&net_id);
                    removed_screen_nets.push(net_id);
                }
            }
        };

        let has_screen_order = match input {
            ViewPayloadInput::Json { msg, .. } => {
                if let Some(order_arr) = msg.get("screen_order").and_then(Json::as_array) {
                    session.scratch_keep_ids.clear();
                    session.scratch_keep_ids.reserve(order_arr.len());
                    for v in order_arr {
                        if let Some(id) = v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                            session.scratch_keep_ids.insert(id);
                        }
                    }
                    let mut evicted_ids: Vec<u32> = Vec::new();
                    for &id in session.screen.keys() {
                        if !session.scratch_keep_ids.contains(&id) {
                            evicted_ids.push(id);
                        }
                    }
                    for id in evicted_ids {
                        evict_screen_id(session, id);
                    }
                    true
                } else {
                    false
                }
            }
            ViewPayloadInput::Packet(pkt) => {
                for &id in &pkt.removed_screen {
                    evict_screen_id(session, id);
                }
                false
            }
        };

        let mut ingest_delta_screen = |session: &mut ClientSession, raw: ViewScreenInput<'_>| {
            let prev_anim_sig = session.screen.get(&raw.id).and_then(|r| r.cached.anim_sig);
            let prev_anim_built =
                session.screen.get(&raw.id).and_then(|r| r.cached.anim_built.clone());
            let cached = build_cached_appearance(
                server,
                rsc_ctx,
                verb_catalog,
                missing_resources,
                dyn_icon_cache,
                shared_app_cache,
                &mut session.entity_key_to_net,
                &mut session.net_entity_to_obj,
                &mut session.next_net_entity,
                raw.id,
                raw.name,
                raw.app,
                0.0,
                icon_size,
                true,
                false,
                None,
                None,
                world_time,
                prev_anim_sig,
                prev_anim_built,
                None,
                false,
                &mut row_anim_events,
            );
            let preserve_anim_held =
                cached.anim_sig.is_some() && cached.anim_held_ids.is_empty();
            if !cached.vis_children.is_empty() {
                dirty_vis_children.extend(cached.vis_children.iter().cloned());
            }
            let parsed_screen_loc = parse_screen_loc_with_icon_size(raw.screen_loc, icon_size);
            let depends_on_view_dims = parsed_screen_loc
                .as_ref()
                .is_some_and(screen_loc_depends_on_view_dims);
            let has_loc = parsed_screen_loc.is_some();
            let new_row = RawScreenRow {
                id: raw.id,
                name: raw.name.to_string(),
                parsed_screen_loc,
                depends_on_view_dims,
                cached,
            };
            if let Some(mut old_row) = session.screen.insert(raw.id, new_row) {
                if !old_row.cached.vis_children.is_empty() {
                    let keep_vis = session.screen[&raw.id].cached.vis_children.clone();
                    release_stale_vis_children(
                        session,
                        &old_row.cached.vis_children,
                        &keep_vis,
                        &mut removed_vis_nets,
                    );
                }
                if preserve_anim_held {
                    if let Some(cur) = session.screen.get_mut(&raw.id) {
                        cur.cached.anim_held_ids =
                            std::mem::take(&mut old_row.cached.anim_held_ids);
                    }
                }
                old_row
                    .cached
                    .drain_held_into(&mut session.scratch_release_ids);
            }
            session.scratch_dirty_screens.push(raw.id);
            if has_loc && !row_anim_events.is_empty() {
                let net_id = session.alloc_net_entity(SceneEntityKey::Screen(raw.id), raw.id);
                for mut ev in row_anim_events.drain(..) {
                    ev.entity = net_id;
                    ev.turf_id = None;
                    queue_pending_animation(server, session, ev);
                }
            } else {
                row_anim_events.clear();
            }
        };

        match input {
            ViewPayloadInput::Json { msg, .. } => {
                if let Some(arr) = msg.get("screen").and_then(Json::as_array) {
                    for row_val in arr {
                        let Some(raw) = borrow_screen_row(row_val) else {
                            continue;
                        };
                        if has_screen_order && !session.scratch_keep_ids.contains(&raw.id) {
                            continue;
                        }
                        ingest_delta_screen(
                            session,
                            ViewScreenInput {
                            id: raw.id,
                            screen_loc: raw.screen_loc,
                            name: raw.name,
                            app: AppInput::Json(raw.app),
                        });
                    }
                }
            }
            ViewPayloadInput::Packet(pkt) => {
                for raw in &pkt.screen {
                    ingest_delta_screen(
                        session,
                        ViewScreenInput {
                        id: raw.id,
                        screen_loc: &raw.screen_loc,
                        name: &raw.name,
                        app: AppInput::Cached(&raw.app),
                    });
                }
            }
        }

        // If viewport dimensions changed, refresh viewport-relative cross-anchor screen
        // objects (e.g. `"WEST,SOUTH to EAST,NORTH"`) WITHOUT re-converting appearances!
        if view_dims_changed {
            for (&id, row) in &session.screen {
                if row.depends_on_view_dims {
                    session.scratch_dirty_screens.push(id);
                }
            }
        }

        // If Z-level changed during a delta, repopulate all active turfs onto the new grid.
        if z_changed {
            session.turf_coords_to_obj.clear();
            session.active_turf_coords.clear();
            for (&(tx, ty), &(dm_id, _)) in &session.active_turfs {
                session.turf_coords_to_obj.insert((tx, ty, cz), dm_id);
                session.scratch_dirty_turfs.insert((tx, ty));
            }
        }

        // Handle eye identity or eyePixel offset mode switches cleanly when the eye row
        // wasn't explicitly re-sent in `msg["atoms"]`.
        if eye_mode_changed {
            if prev_eye_on_ent3
                && prev_eye_dm_id != 0
                && !(cur_eye_on_ent3 && eye_id == prev_eye_dm_id)
            {
                if let Some(prev_eye_row) = session.atoms.get(&prev_eye_dm_id) {
                    if prev_eye_row.is_movable() {
                        let has_p = prev_eye_row.cached.particles.is_some();
                        session.alloc_net_entity(SceneEntityKey::Atom(prev_eye_dm_id), prev_eye_dm_id);
                        session.scratch_dirty_movables.push((prev_eye_dm_id, has_p));
                        movables_topology_changed = true;
                    }
                }
            }
            if cur_eye_on_ent3 && eye_id != 0 {
                if let Some(net_id) = session
                    .entity_key_to_net
                    .remove(&SceneEntityKey::Atom(eye_id))
                {
                    session.net_entity_to_obj.remove(&net_id);
                    removed_atom_nets.push(net_id);
                    movables_topology_changed = true;
                }
            }
        }
    }

    // Purge any trailing-edge retained turfs & movables that are superseded by live view,
    // revoked by `edgeForget`, fell outside the 2-tile outer glide ring, or crossed Z-levels.
    if !session.trailing_turfs.is_empty() {
        let mut drop_turfs: Vec<(i32, i32)> = Vec::new();
        for &(tx, ty) in session.trailing_turfs.keys() {
            if z_changed
                || session.active_turfs.contains_key(&(tx, ty))
                || edge_forget.contains(&(tx, ty))
                || !is_in_trailing_edge_ring(tx, ty, cx, cy, rx, ry)
            {
                drop_turfs.push((tx, ty));
            }
        }
        for pos in drop_turfs {
            if let Some(mut tt) = session.trailing_turfs.remove(&pos) {
                session.scratch_release_ids.append(&mut tt.held_ids);
                if !tt.vis_children.is_empty() {
                    let keep_vis: Vec<VisChildEntry> = session
                        .active_turfs
                        .get(&pos)
                        .and_then(|&(tid, _)| session.atoms.get(&tid))
                        .map(|r| r.cached.vis_children.clone())
                        .unwrap_or_default();
                    release_stale_vis_children(
                        session,
                        &tt.vis_children,
                        &keep_vis,
                        &mut removed_vis_nets,
                    );
                }
                if !z_changed && !session.active_turfs.contains_key(&pos) {
                    session.scratch_dirty_turfs.insert(pos);
                }
            }
        }
    }
    if !session.trailing_movables.is_empty() {
        let mut drop_movs: Vec<u32> = Vec::new();
        for (&dm_id, tm) in &session.trailing_movables {
            if z_changed
                || session.atoms.contains_key(&dm_id)
                || edge_forget.contains(&(tm.x, tm.y))
                || !is_in_trailing_edge_ring(tm.x, tm.y, cx, cy, rx, ry)
            {
                drop_movs.push(dm_id);
            }
        }
        for dm_id in drop_movs {
            if let Some(mut tm) = session.trailing_movables.remove(&dm_id) {
                session.scratch_release_ids.append(&mut tm.held_ids);
                if !tm.vis_children.is_empty() {
                    let keep_vis: Vec<VisChildEntry> = session
                        .atoms
                        .get(&dm_id)
                        .map(|r| r.cached.vis_children.clone())
                        .unwrap_or_default();
                    release_stale_vis_children(
                        session,
                        &tm.vis_children,
                        &keep_vis,
                        &mut removed_vis_nets,
                    );
                }
                removed_atom_nets.push(tm.net_entity);
            }
        }
    }

    // 2. Compute Eye camera/override & Empty-Grid placeholder tile (reusing placeholder appearance ID!)
    let fallback_eye_pos = [
        cx as f32 + (eye_step_x + eye_px) / icon_w,
        cy as f32 + (eye_step_y + eye_py) / icon_h,
    ];
    let eye_mob_base_pos: Option<[f32; 2]> = if eye_id != 0 {
        session
            .atoms
            .get(&eye_id)
            .filter(|r| r.is_movable())
            .map(|r| {
                [
                    r.x as f32 + r.cached.step_xy.0 / icon_w,
                    r.y as f32 + r.cached.step_xy.1 / icon_h,
                ]
            })
    } else {
        None
    };
    let eye_override: Option<(String, [f32; 2], u32)> = if cur_eye_on_ent3 {
        session
            .atoms
            .get(&eye_id)
            .filter(|r| r.is_movable())
            .map(|r| {
                let pos = [
                    r.x as f32 + r.cached.step_xy.0 / icon_w,
                    r.y as f32 + r.cached.step_xy.1 / icon_h,
                ];
                (r.name.clone(), pos, r.cached.app_id)
            })
    } else {
        None
    };
    let eye_pos = match &eye_override {
        Some((_, pos, _)) => *pos,
        None => match eye_mob_base_pos {
            Some([bx, by]) => [bx + eye_px / icon_w, by + eye_py / icon_h],
            None => fallback_eye_pos,
        },
    };
    let eye_tile_x = eye_pos[0].floor() as i32;
    let eye_tile_y = eye_pos[1].floor() as i32;
    let has_eye_turf = session
        .active_turfs
        .get(&(eye_tile_x, eye_tile_y))
        .is_some_and(|&(_, app_id)| app_id != 0);

    if !has_eye_turf {
        match session.placeholder_tile {
            Some((old_px, old_py, pid)) => {
                if (old_px, old_py) != (eye_tile_x, eye_tile_y) {
                    if !z_changed {
                        session.scratch_dirty_turfs.insert((old_px, old_py));
                    }
                    session.placeholder_tile = Some((eye_tile_x, eye_tile_y, pid));
                    session.scratch_dirty_turfs.insert((eye_tile_x, eye_tile_y));
                } else if z_changed {
                    session.scratch_dirty_turfs.insert((eye_tile_x, eye_tile_y));
                }
            }
            None => {
                let pid = server.intern_appearance(empty_grid_placeholder_appearance());
                debug_assert_ne!(pid, 0);
                session.placeholder_tile = Some((eye_tile_x, eye_tile_y, pid));
                session.scratch_dirty_turfs.insert((eye_tile_x, eye_tile_y));
            }
        }
    } else if let Some((old_px, old_py, pid)) = session.placeholder_tile.take() {
        session.scratch_release_ids.push(pid);
        if !z_changed {
            session.scratch_dirty_turfs.insert((old_px, old_py));
        }
    }

    if cur_eye_on_ent3 && eye_id != 0 {
        session.net_entity_to_obj.insert(3, eye_id);
    } else {
        session.net_entity_to_obj.remove(&3);
    }

    // Pre-intern standalone plane-0 fallback appearances for any overriding/unattached
    // `client.images` whose `plane == -32767` (omitted `"p"` and omitted `arr[11]`).
    if z_changed || movables_topology_changed || turfs_topology_changed {
        for (&img_dm_id, &(_, cur_target)) in &session.active_client_images {
            if let Some(row) = session.atoms.get(&img_dm_id) {
                if row.is_image {
                    let new_placement = resolve_client_image_placement(
                        session,
                        row,
                        eye_id,
                        cur_eye_on_ent3,
                        cz,
                    );
                    if new_placement != ResolvedImagePlacement::Attached(cur_target) {
                        session.scratch_dirty_client_images.push(img_dm_id);
                    }
                }
            }
        }
        for &img_dm_id in session.active_standalone_images.keys() {
            if let Some(row) = session.atoms.get(&img_dm_id) {
                if row.is_image {
                    let new_placement = resolve_client_image_placement(
                        session,
                        row,
                        eye_id,
                        cur_eye_on_ent3,
                        cz,
                    );
                    if new_placement != ResolvedImagePlacement::Standalone {
                        session.scratch_dirty_client_images.push(img_dm_id);
                    }
                }
            }
        }
    }

    // Resolve final placement & standalone fallback appearance IDs for dirty images BEFORE borrowing `scene_mut`.
    let mut resolved_dirty_images: Vec<(
        u32,
        String,
        u32,
        [f32; 2],
        u32,
        ResolvedImagePlacement,
    )> = Vec::with_capacity(session.scratch_dirty_client_images.len());
    let mut seen_dirty_imgs: HashSet<u32> = HashSet::new();
    for i in 0..session.scratch_dirty_client_images.len() {
        let dm_id = session.scratch_dirty_client_images[i];
        if !seen_dirty_imgs.insert(dm_id) {
            continue;
        }
        let placement = match session.atoms.get(&dm_id).filter(|r| r.is_image) {
            Some(r) => resolve_client_image_placement(session, r, eye_id, cur_eye_on_ent3, cz),
            None => continue,
        };
        let (name, base_app_id, existing_standalone_id, pos, click_obj_id) = {
            let r = &session.atoms[&dm_id];
            (
                r.name.clone(),
                r.cached.app_id,
                r.standalone_app_id,
                [
                    r.x as f32 + r.image_anchor_x / icon_w,
                    r.y as f32 + r.image_anchor_y / icon_h,
                ],
                r.image_loc_id.unwrap_or(dm_id),
            )
        };
        let eff_app_id = if placement == ResolvedImagePlacement::Standalone {
            if let Some(sid) = existing_standalone_id {
                sid
            } else if let Some(app) = server.appearances().get(base_app_id).cloned() {
                if app.plane == -32767 {
                    let mut fixed = app;
                    fixed.plane = 0;
                    let sid = server.intern_appearance(fixed);
                    if let Some(r) = session.atoms.get_mut(&dm_id) {
                        r.standalone_app_id = Some(sid);
                    }
                    sid
                } else {
                    base_app_id
                }
            } else {
                base_app_id
            }
        } else {
            base_app_id
        };
        resolved_dirty_images.push((dm_id, name, eff_app_id, pos, click_obj_id, placement));
    }

    // 3. Push strictly incremental diffs into Ss14PlayerScene
    if let Some(scene) = server.scene_mut(peer_id) {
        if z_changed {
            scene.set_map_id(cz);
        }

        for &(tx, ty) in &session.scratch_dirty_turfs {
            if let Some(&(_, app_id)) = session.active_turfs.get(&(tx, ty)) {
                scene.set_tile(tx, ty, Tile::from_appearance_id(app_id));
                session.active_turf_coords.insert((tx, ty));
            } else if let Some(tt) = session.trailing_turfs.get(&(tx, ty)) {
                scene.set_tile(tx, ty, Tile::from_appearance_id(tt.app_id));
                session.active_turf_coords.insert((tx, ty));
            } else if let Some((px, py, pid)) = session.placeholder_tile {
                if px == tx && py == ty {
                    scene.set_tile(tx, ty, Tile::from_appearance_id(pid));
                    session.active_turf_coords.insert((tx, ty));
                    session.turf_coords_to_obj.remove(&(tx, ty, cz));
                } else {
                    scene.set_tile(tx, ty, Tile::EMPTY);
                    session.active_turf_coords.remove(&(tx, ty));
                }
            } else {
                scene.set_tile(tx, ty, Tile::EMPTY);
                session.active_turf_coords.remove(&(tx, ty));
            }
        }

        // DMRun already filters by `mob.see_invisible` and exact server-authoritative
        // BYOND/pixel-LOS visibility; set `see_invisibility = 127` (so ghosts with
        // invisibility = 60 render) and `SEE_MOBS | SEE_OBJS | SEE_TURFS` so
        // OpenDreamClient's tile-LOS pass never hides visible tiles/mobs around corners.
        let sight = DreamMobSightComponentState {
            see_invisibility: 127,
            sight: sight_flags
                | sight_flags::SEE_MOBS
                | sight_flags::SEE_OBJS
                | sight_flags::SEE_TURFS,
        };
        match eye_override {
            Some((eye_name, pos, eye_app_id)) => {
                scene.set_eye_name(eye_name);
                scene.update_eye(pos, eye_app_id, sight);
            }
            None => {
                scene.update_eye(eye_pos, 0, sight);
            }
        }
        if eye_particles_dirty {
            let eye_particles = if cur_eye_on_ent3 && eye_id != 0 {
                session
                    .atoms
                    .get(&eye_id)
                    .filter(|r| r.is_movable())
                    .and_then(|r| r.cached.particles.clone())
            } else {
                None
            };
            scene.set_atom_particles(3, eye_particles);
        }

        for net_id in removed_atom_nets {
            scene.remove_atom(net_id);
        }
        for i in 0..session.scratch_dirty_movables.len() {
            let (dm_id, particles_dirty) = session.scratch_dirty_movables[i];
            if dm_id == eye_id && cur_eye_on_ent3 {
                continue;
            }
            let atom_data = session
                .atoms
                .get(&dm_id)
                .filter(|r| r.is_movable())
                .map(|r| {
                    let pos = [
                        r.x as f32 + r.cached.step_xy.0 / icon_w,
                        r.y as f32 + r.cached.step_xy.1 / icon_h,
                    ];
                    let particles = particles_dirty.then(|| r.cached.particles.clone());
                    (r.name.clone(), pos, r.cached.app_id, particles)
                });
            if let Some((name, position, appearance_id, particles_opt)) = atom_data {
                let net_id = session.alloc_net_entity(SceneEntityKey::Atom(dm_id), dm_id);
                scene.upsert_atom(
                    net_id,
                    SceneAtom {
                        name,
                        position,
                        appearance_id,
                    },
                );
                if let Some(particles) = particles_opt {
                    scene.set_atom_particles(net_id, particles);
                }
            }
        }

        // Update clickable `"vi"` `vis_contents` nullspace entities cleanly.
        for net_id in removed_vis_nets {
            scene.remove_client_image(net_id);
        }
        for entry in dirty_vis_children {
            session.active_vis_entities.insert(entry.net_entity);
            scene.upsert_client_image(
                entry.net_entity,
                SceneClientImage {
                    name: entry.name,
                    appearance_id: entry.app_id,
                    target: VIS_CONTENT_NULLSPACE_TARGET,
                    particles: entry.particles,
                },
            );
        }

        // Update BYOND `client.images` strictly AFTER movable entities so `Entity(net)` targets resolve cleanly.
        for net_id in removed_client_image_nets {
            scene.remove_client_image(net_id);
        }
        for (dm_id, name, appearance_id, position, click_obj_id, placement) in resolved_dirty_images
        {
            match placement {
                ResolvedImagePlacement::Attached(target) => {
                    if let Some(old_standalone_net) =
                        session.active_standalone_images.remove(&dm_id)
                    {
                        session
                            .entity_key_to_net
                            .remove(&SceneEntityKey::StandaloneImage(dm_id));
                        session.net_entity_to_obj.remove(&old_standalone_net);
                        scene.remove_atom(old_standalone_net);
                    }
                    let img_net =
                        session.alloc_net_entity(SceneEntityKey::ClientImage(dm_id), click_obj_id);
                    session.active_client_images.insert(dm_id, (img_net, target));
                    scene.upsert_client_image(
                        img_net,
                        SceneClientImage {
                            name,
                            appearance_id,
                            target,
                            particles: None,
                        },
                    );
                }
                ResolvedImagePlacement::Standalone => {
                    if let Some((old_img_net, _)) = session.active_client_images.remove(&dm_id) {
                        session
                            .entity_key_to_net
                            .remove(&SceneEntityKey::ClientImage(dm_id));
                        session.net_entity_to_obj.remove(&old_img_net);
                        scene.remove_client_image(old_img_net);
                    }
                    let standalone_net = session
                        .alloc_net_entity(SceneEntityKey::StandaloneImage(dm_id), click_obj_id);
                    session.active_standalone_images.insert(dm_id, standalone_net);
                    scene.upsert_atom(
                        standalone_net,
                        SceneAtom {
                            name,
                            position,
                            appearance_id,
                        },
                    );
                }
            }
        }
        if !is_delta {
            let active_img_nets = &session.active_client_images;
            let active_vis_nets = &session.active_vis_entities;
            scene.retain_client_images(|net_id| {
                active_img_nets.values().any(|&(nid, _)| nid == net_id)
                    || active_vis_nets.contains(&net_id)
            });
        }

        for net_id in removed_screen_nets {
            scene.remove_screen_object(net_id);
        }
        for i in 0..session.scratch_dirty_screens.len() {
            let dm_id = session.scratch_dirty_screens[i];
            let scr_data = session.screen.get(&dm_id).map(|r| {
                (
                    r.name.clone(),
                    r.cached.app_id,
                    r.parsed_screen_loc.clone(),
                )
            });
            match scr_data {
                Some((name, appearance_id, Some(parsed_sl))) => {
                    let screen_location = resolve_screen_loc_for_view(parsed_sl, view_dims);
                    let net_id = session.alloc_net_entity(SceneEntityKey::Screen(dm_id), dm_id);
                    scene.upsert_screen_object(
                        net_id,
                        SceneScreenObject {
                            name,
                            appearance_id,
                            screen_location,
                        },
                    );
                }
                Some((_, _, None)) => {
                    if let Some(net_id) = session
                        .entity_key_to_net
                        .remove(&SceneEntityKey::Screen(dm_id))
                    {
                        session.net_entity_to_obj.remove(&net_id);
                        scene.remove_screen_object(net_id);
                    }
                }
                None => {}
            }
        }
    }

    // Bind any deferred `client.image` animations to their final resolved NetEntity (Attached or Standalone).
    for (dm_id, mut ev) in deferred_image_anims {
        let target_net = session
            .entity_key_to_net
            .get(&SceneEntityKey::ClientImage(dm_id))
            .or_else(|| {
                session
                    .entity_key_to_net
                    .get(&SceneEntityKey::StandaloneImage(dm_id))
            })
            .copied();
        if let Some(net_id) = target_net {
            ev.entity = net_id;
            ev.turf_id = None;
            queue_pending_animation(server, session, ev);
        }
    }

    // 4. Release old/evicted appearance refcounts AFTER inserting new ones so shared IDs stay pinned
    for id in session.scratch_release_ids.drain(..) {
        server.release_appearance(id);
    }
}

// ============================================================================
// Unit & End-to-End DM World Integration Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener, UdpSocket};

    use dmrun_ss14::crypto::{auth_hash_b64url, seal_to_public_key, NetEncryption};
    use dmrun_ss14::lidgren::fragment::FragmentReassembler;
    use dmrun_ss14::lidgren::packet::{decode_datagram, LidgrenFrame, NetMessageType};
    use dmrun_ss14::lidgren::{
        encode_connect_frame, encode_connection_established_frame, encode_disconnect_frame,
        DEFAULT_APP_ID,
    };
    use dmrun_ss14::netser::{MappedStrings, NetSerReader};
    use dmrun_ss14::opendream::{
        AddClientImageEvent, AllVerbsEvent, AnimationEvent, AtomClickedEvent, ExecuteVerbEvent,
        MsgAckLoadInterface, MsgAllAppearances, MsgBrowse, MsgBrowseResource, MsgLoadInterface,
        MsgNotifyResourceUpdate, MsgOutput, MsgSound, MsgUpdateClientInfo,
        RemoveClientImageEvent, UpdateClientVerbsEvent,
    };

    fn empty_rsc_cache() -> RscCache {
        Arc::new(Mutex::new(crate::fast::HashMap::default()))
    }

    fn empty_web_icons() -> WebIcons {
        Arc::new(crate::fast::HashMap::default())
    }

    fn test_rsc_ctx<'a>(
        root: &'a Path,
        rsc_cache: &'a RscCache,
        web_icons: &'a WebIcons,
    ) -> ResourceLookupCtx<'a> {
        ResourceLookupCtx {
            rsc_root: root,
            dme_dir: root,
            rsc_cache,
            web_icons,
        }
    }
    use dmrun_ss14::robust::{
        ComponentState, CvarValue, LoginType, MsgConVars, MsgEncryptionRequest,
        MsgEncryptionResponse, MsgEntity, MsgLoginStart, MsgLoginSuccess,
        MsgMapStrClientHandshake, MsgMapStrServerHandshake, MsgMapStrStrings, MsgPlayerList,
        MsgPlayerListReq, MsgState, MsgStringTableEntries, MsgSyncTimeBase, MsgTransferAckInit,
        MsgTransferInit,
    };
    use dmrun_ss14::schema::ProtocolSchema;

    #[test]
    fn account_store_persists_collision_free_ckey_and_10_digit_cid() {
        let dir = tempfile::tempdir().unwrap();
        let u1 = Uuid::parse_str("11111111-2222-3333-4444-555555555555").unwrap();
        let u2 = Uuid::parse_str("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee").unwrap();

        let (k1, c1, cid1) = {
            let mut store = Ss14AccountStore::open(dir.path()).unwrap();
            let id1 = store.resolve_identity(u1, "Alice_Test", true);
            let id2 = store.resolve_identity(u2, "Alice Test!", true);
            assert_eq!(id1.1, "alicetest@ss14");
            assert_eq!(id2.1, "alicetest2@ss14");
            assert_eq!(crate::world::ckey(&id1.0), id1.1);
            assert_eq!(crate::world::ckey(&id2.0), id2.1);
            assert!(id1.1.len() <= 32 && id2.1.len() <= 32);
            assert_eq!(id1.2.len(), 10);
            assert!(id1.2.bytes().all(|b| b.is_ascii_digit()));
            assert_ne!(id1.2, id2.2);
            id1
        };

        // Re-open from disk and verify exact persistence
        let mut reloaded = Ss14AccountStore::open(dir.path()).unwrap();
        let again = reloaded.resolve_identity(u1, "RenamedAlice", true);
        assert_eq!(again, (k1, c1, cid1));
    }

    #[test]
    fn ckey_namespace_policy_isolates_truncates_links_and_protects_raw_reserved() {
        let dir = tempfile::tempdir().unwrap();
        let dme_dir = dir.path().join("world");
        std::fs::create_dir_all(dme_dir.join("data")).unwrap();
        std::fs::create_dir_all(dme_dir.join("config")).unwrap();
        std::fs::write(
            dme_dir.join("data/dmrun-accounts.json"),
            r#"{"existingplayer":"deadbeef","Alice_Legacy":"cafebabe"}"#,
        )
        .unwrap();
        std::fs::write(
            dme_dir.join("config/admins.txt"),
            "# host comment\nConfront = Host\nAdmin_Two - Game Admin\n",
        )
        .unwrap();

        let reserved = load_reserved_ckeys(&dme_dir);
        assert!(reserved.contains("existingplayer"));
        assert!(reserved.contains("alicelegacy"));
        assert!(reserved.contains("confront"));
        assert!(reserved.contains("admintwo"));

        let u_long1 = Uuid::parse_str("11111111-1111-4111-8111-111111111111").unwrap();
        let u_long2 = Uuid::parse_str("22222222-2222-4222-8222-222222222222").unwrap();
        let u_admin = Uuid::parse_str("33333333-3333-4333-8333-333333333333").unwrap();
        let u_raw_ok = Uuid::parse_str("44444444-4444-4444-8444-444444444444").unwrap();
        let u_guest = Uuid::parse_str("55555555-5555-4555-8555-555555555555").unwrap();

        // 1. Default Namespace policy: 32-char safe truncation + collision suffix before `@ss14`.
        let ns_dir = dir.path().join("ss14_ns");
        {
            let mut store = Ss14AccountStore::open_with_options(
                &ns_dir,
                AuthMode::Optional,
                Ss14CkeyPolicy::Namespace,
                reserved.clone(),
            )
            .unwrap();
            let long_name = "a".repeat(40);
            let (k1, c1, _) = store.resolve_identity(u_long1, &long_name, true);
            let (k2, c2, _) = store.resolve_identity(u_long2, &long_name, true);
            assert_eq!(c1.len(), 32);
            assert!(c1.ends_with("@ss14"));
            assert_eq!(c2.len(), 32);
            assert!(c2.ends_with("2@ss14"));
            assert_ne!(c1, c2);
            assert_eq!(crate::world::ckey(&k1), c1);
            assert_eq!(crate::world::ckey(&k2), c2);

            let (ak, ac, _) = store.resolve_identity(u_admin, "Confront", true);
            assert_eq!(ac, "confront@ss14");
            assert_eq!(ak, "Confront@ss14");
            assert_eq!(crate::world::ckey(&ak), "confront@ss14");
        }

        // 2. Explicit `linked_ckey` override in ss14_accounts.json bypasses `@ss14` for that UUID.
        {
            let acct_path = ns_dir.join("ss14_accounts.json");
            let mut doc: PersistedAccountFile =
                serde_json::from_str(&std::fs::read_to_string(&acct_path).unwrap()).unwrap();
            doc.accounts
                .get_mut(&u_admin.to_string())
                .unwrap()
                .linked_ckey = Some("Confront".into());
            std::fs::write(&acct_path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();

            let mut store = Ss14AccountStore::open_with_options(
                &ns_dir,
                AuthMode::Optional,
                Ss14CkeyPolicy::Namespace,
                reserved.clone(),
            )
            .unwrap();
            let (lk, lc, _) = store.resolve_identity(u_admin, "Confront", true);
            assert_eq!(lk, "Confront");
            assert_eq!(lc, "confront");
        }

        // 3. Raw policy keeps unclaimed raw ckey, but protects reserved DMRun/BYOND & admins.txt ckeys.
        let raw_dir = dir.path().join("ss14_raw");
        {
            let mut store = Ss14AccountStore::open_with_options(
                &raw_dir,
                AuthMode::Disabled,
                Ss14CkeyPolicy::Raw,
                reserved.clone(),
            )
            .unwrap();
            let (rk, rc, _) = store.resolve_identity(u_admin, "Confront", true);
            assert_eq!(rc, "confront@ss14", "raw mode must protect admins.txt ckey");
            assert_eq!(rk, "Confront@ss14");

            let (ok_k, ok_c, _) = store.resolve_identity(u_raw_ok, "FreshPlayer", true);
            assert_eq!(ok_k, "FreshPlayer");
            assert_eq!(ok_c, "freshplayer");

            // Even under AuthMode::Disabled, unverified guest cannot claim a reserved admin ckey.
            let (gk, gc, _) = store.resolve_identity(u_guest, "Confront", false);
            assert_ne!(gc, "confront");
            assert!(gk.starts_with("Guest "));
        }

        // 4. Upgrading a legacy unlinked raw store to Namespace smoothly migrates to `@ss14`.
        {
            let mut upgraded = Ss14AccountStore::open_with_options(
                &raw_dir,
                AuthMode::Optional,
                Ss14CkeyPolicy::Namespace,
                reserved,
            )
            .unwrap();
            let (mk, mc, _) = upgraded.resolve_identity(u_raw_ok, "FreshPlayer", true);
            assert_eq!(mk, "FreshPlayer@ss14");
            assert_eq!(mc, "freshplayer@ss14");
        }
    }

    #[test]
    fn screen_loc_parser_handles_anchors_offsets_ranges_and_map_prefix() {
        let loc = parse_screen_loc("WEST+1:4,SOUTH+2:-3").unwrap();
        assert_eq!(loc.horizontal_anchor, HorizontalAnchor::West);
        assert_eq!(loc.x, 1);
        assert_eq!(loc.pixel_offset_x, 4);
        assert_eq!(loc.vertical_anchor, VerticalAnchor::South);
        assert_eq!(loc.y, 2);
        assert_eq!(loc.pixel_offset_y, -3);
        assert_eq!(loc.map_control, None);

        let ranged = parse_screen_loc("mapwindow.map:1,1 to EAST,NORTH-1").unwrap();
        assert_eq!(ranged.map_control.as_deref(), Some("mapwindow.map"));
        assert_eq!(ranged.x, 0);
        assert_eq!(ranged.y, 0);
        let end = ranged.range.unwrap();
        assert_eq!(end.horizontal_anchor, HorizontalAnchor::East);
        assert_eq!(end.vertical_anchor, VerticalAnchor::North);
        assert_eq!(end.y, -1);

        // Single-token keywords (no comma)
        for (raw, expected_h, expected_v) in [
            ("CENTER", HorizontalAnchor::Center, VerticalAnchor::Center),
            ("NORTHWEST", HorizontalAnchor::West, VerticalAnchor::North),
            ("TOPLEFT", HorizontalAnchor::Left, VerticalAnchor::Top),
            ("NORTHEAST", HorizontalAnchor::East, VerticalAnchor::North),
            ("TOPRIGHT", HorizontalAnchor::Right, VerticalAnchor::Top),
            ("SOUTHWEST", HorizontalAnchor::West, VerticalAnchor::South),
            ("BOTTOMLEFT", HorizontalAnchor::Left, VerticalAnchor::Bottom),
            ("SOUTHEAST", HorizontalAnchor::East, VerticalAnchor::South),
            ("BOTTOMRIGHT", HorizontalAnchor::Right, VerticalAnchor::Bottom),
        ] {
            let single = parse_screen_loc(raw).unwrap_or_else(|| panic!("parse {raw}"));
            assert_eq!(single.horizontal_anchor, expected_h, "{raw}");
            assert_eq!(single.vertical_anchor, expected_v, "{raw}");
            assert_eq!(single.x, 0, "{raw}");
            assert_eq!(single.y, 0, "{raw}");
            assert_eq!(single.pixel_offset_x, 0, "{raw}");
            assert_eq!(single.pixel_offset_y, 0, "{raw}");
            assert_eq!(single.map_control, None, "{raw}");
        }

        // Optional map_control prefix on single-token and range screen_locs
        let map_center = parse_screen_loc("map:CENTER").unwrap();
        assert_eq!(map_center.map_control.as_deref(), Some("map"));
        assert_eq!(map_center.horizontal_anchor, HorizontalAnchor::Center);
        assert_eq!(map_center.vertical_anchor, VerticalAnchor::Center);
        assert_eq!((map_center.x, map_center.y), (0, 0));

        let map_range = parse_screen_loc("preview_map:SOUTHWEST to NORTHEAST").unwrap();
        assert_eq!(map_range.map_control.as_deref(), Some("preview_map"));
        assert_eq!(map_range.horizontal_anchor, HorizontalAnchor::West);
        assert_eq!(map_range.vertical_anchor, VerticalAnchor::South);
        let map_range_end = map_range.range.unwrap();
        assert_eq!(map_range_end.map_control.as_deref(), Some("preview_map"));
        assert_eq!(map_range_end.horizontal_anchor, HorizontalAnchor::East);
        assert_eq!(map_range_end.vertical_anchor, VerticalAnchor::North);

        // Pixel offsets on keywords must NOT be mistaken for map_control prefixes
        assert!(parse_screen_loc("WEST:4").is_none());
        assert!(parse_screen_loc("CENTER:8").is_none());
        let kw_px = parse_screen_loc("WEST:4,SOUTH:-2").unwrap();
        assert_eq!(kw_px.map_control, None);
        assert_eq!(kw_px.horizontal_anchor, HorizontalAnchor::West);
        assert_eq!(kw_px.pixel_offset_x, 4);
        assert_eq!(kw_px.vertical_anchor, VerticalAnchor::South);
        assert_eq!(kw_px.pixel_offset_y, -2);

        // Swapped axes in comma-separated points
        let swapped = parse_screen_loc("SOUTH,WEST").unwrap();
        assert_eq!(swapped.horizontal_anchor, HorizontalAnchor::West);
        assert_eq!(swapped.vertical_anchor, VerticalAnchor::South);
        assert_eq!((swapped.x, swapped.y), (0, 0));

        let swapped_off = parse_screen_loc("NORTH-1,EAST-2").unwrap();
        assert_eq!(swapped_off.horizontal_anchor, HorizontalAnchor::East);
        assert_eq!(swapped_off.x, -2);
        assert_eq!(swapped_off.vertical_anchor, VerticalAnchor::North);
        assert_eq!(swapped_off.y, -1);

        // Fractional tile offsets -> floor tile + 32px fractional offset
        let frac_pos = parse_screen_loc("WEST+0.5,SOUTH+0.5").unwrap();
        assert_eq!(frac_pos.horizontal_anchor, HorizontalAnchor::West);
        assert_eq!(frac_pos.x, 0);
        assert_eq!(frac_pos.pixel_offset_x, 16);
        assert_eq!(frac_pos.vertical_anchor, VerticalAnchor::South);
        assert_eq!(frac_pos.y, 0);
        assert_eq!(frac_pos.pixel_offset_y, 16);

        let frac_neg = parse_screen_loc("CENTER-0.5,CENTER-0.5").unwrap();
        assert_eq!(frac_neg.horizontal_anchor, HorizontalAnchor::Center);
        assert_eq!(frac_neg.x, -1);
        assert_eq!(frac_neg.pixel_offset_x, 16);
        assert_eq!(frac_neg.vertical_anchor, VerticalAnchor::Center);
        assert_eq!(frac_neg.y, -1);
        assert_eq!(frac_neg.pixel_offset_y, 16);

        // Full-viewport range parsing & resolution
        let full = parse_screen_loc("WEST,SOUTH to EAST,NORTH").unwrap();
        assert_eq!(full.horizontal_anchor, HorizontalAnchor::West);
        assert_eq!(full.vertical_anchor, VerticalAnchor::South);
        assert_eq!(full.range.as_ref().unwrap().horizontal_anchor, HorizontalAnchor::East);
        assert_eq!(full.range.as_ref().unwrap().vertical_anchor, VerticalAnchor::North);

        let resolved = resolve_screen_loc_for_view(full, (15, 15));
        assert_eq!(resolved.horizontal_anchor, HorizontalAnchor::West);
        assert_eq!(resolved.vertical_anchor, VerticalAnchor::South);
        assert_eq!((resolved.x, resolved.y), (0, 0));
        let resolved_end = resolved.range.as_ref().unwrap();
        assert_eq!(resolved_end.horizontal_anchor, HorizontalAnchor::West);
        assert_eq!(resolved_end.vertical_anchor, VerticalAnchor::South);
        assert_eq!((resolved_end.x, resolved_end.y), (14, 14));
        assert_eq!(resolved_end.x - resolved.x + 1, 15);
        assert_eq!(resolved_end.y - resolved.y + 1, 15);

        // Reversed cross-anchor range & map_control preservation (pixel offsets swap with endpoints!)
        let rev = parse_screen_loc("hud_map:EAST-1:2,NORTH-2:4 to WEST+1:6,SOUTH+2:8").unwrap();
        let resolved_rev = resolve_screen_loc_for_view(rev, (15, 15));
        assert_eq!(resolved_rev.map_control.as_deref(), Some("hud_map"));
        assert_eq!((resolved_rev.x, resolved_rev.y), (1, 2));
        assert_eq!((resolved_rev.pixel_offset_x, resolved_rev.pixel_offset_y), (6, 8));
        let resolved_rev_end = resolved_rev.range.as_ref().unwrap();
        assert_eq!(resolved_rev_end.map_control.as_deref(), Some("hud_map"));
        assert_eq!((resolved_rev_end.x, resolved_rev_end.y), (13, 12));
        assert_eq!((resolved_rev_end.pixel_offset_x, resolved_rev_end.pixel_offset_y), (2, 4));
    }

    #[test]
    fn convert_appearance_json_omitted_plane_defaults_by_depth_and_wires_glide() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut held = Vec::new();
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();

        // depth == 0 with omitted `"p"` (DMRun omits plane == 0 at depth == 0) -> plane == 0
        let root_default_plane = convert_appearance_json(
            &mut server,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut held,
            None,
            "Floor",
            &json!({ "s": "floor", "l": 2.0 }),
            6.5,
            (32, 32),
            false,
            false,
            None,
            0,
        );
        assert_eq!(root_default_plane.plane, 0);
        assert_eq!(root_default_plane.layer, 2.0);
        assert_eq!(root_default_plane.glide_size, 6.5);

        // depth == 0 with explicit FLOAT_PLANE stays -32767
        let root_explicit_float = convert_appearance_json(
            &mut server,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut held,
            None,
            "FloatRoot",
            &json!({ "s": "bg", "p": -32767.0 }),
            0.0,
            (32, 32),
            false,
            false,
            None,
            0,
        );
        assert_eq!(root_explicit_float.plane, -32767);

        // depth == 1 with omitted `"p"` stays FLOAT_PLANE (-32767) to inherit parent plane
        let child_default_plane = convert_appearance_json(
            &mut server,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut held,
            None,
            "",
            &json!({ "s": "overlay" }),
            0.0,
            (32, 32),
            false,
            false,
            None,
            1,
        );
        assert_eq!(child_default_plane.plane, -32767);

        // depth == 1 with explicit `"p": 0.0` sets plane == 0
        let child_explicit_zero = convert_appearance_json(
            &mut server,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut held,
            None,
            "",
            &json!({ "s": "overlay_plane0", "p": 0.0 }),
            0.0,
            (32, 32),
            false,
            false,
            None,
            1,
        );
        assert_eq!(child_explicit_zero.plane, 0);

        server.shutdown();
    }

    fn write_synthetic_client_pack(zip_path: &Path) {
        let file = std::fs::File::create(zip_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("Assemblies/OpenDreamClient.dll", opts).unwrap();
        zip.write_all(b"MIT-SYNTHETIC-CLIENT-PACK").unwrap();
        zip.finish().unwrap();
    }

    /// Minimal simulated Lidgren UDP client for end-to-end DM world tests.
    struct SimClient {
        sock: UdpSocket,
        remote: SocketAddr,
        next_rel_seq: u16,
        encryption: Option<NetEncryption>,
        inbox: std::collections::VecDeque<Vec<u8>>,
        reassembler: FragmentReassembler,
        disconnected_reason: Option<String>,
    }

    impl SimClient {
        fn connect(remote: SocketAddr) -> Self {
            let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            sock.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
            let connect = encode_connect_frame(DEFAULT_APP_ID, 0x1234_5678, 0.0, &[]).unwrap();
            sock.send_to(&connect.encode().unwrap(), remote).unwrap();

            let deadline = Instant::now() + Duration::from_secs(3);
            let mut connected = false;
            while Instant::now() < deadline {
                let mut buf = [0u8; 65_536];
                if let Ok((n, _)) = sock.recv_from(&mut buf) {
                    if let Ok(frames) = decode_datagram(&buf[..n]) {
                        for f in frames {
                            if f.msg_type == NetMessageType::ConnectResponse {
                                let est = encode_connection_established_frame(0.01);
                                sock.send_to(&est.encode().unwrap(), remote).unwrap();
                                connected = true;
                            }
                        }
                    }
                }
                if connected {
                    break;
                }
            }
            assert!(connected, "SimClient failed to complete Lidgren handshake");
            Self {
                sock,
                remote,
                next_rel_seq: 0,
                encryption: None,
                inbox: std::collections::VecDeque::new(),
                reassembler: FragmentReassembler::default(),
                disconnected_reason: None,
            }
        }

        fn connect_with_server(server: &mut Ss14Server, uid: i64) -> Self {
            let remote = server.local_addr();
            let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            sock.set_read_timeout(Some(Duration::from_millis(25))).unwrap();
            let connect = encode_connect_frame(DEFAULT_APP_ID, uid, 0.0, &[]).unwrap();
            sock.send_to(&connect.encode().unwrap(), remote).unwrap();

            let deadline = Instant::now() + Duration::from_secs(3);
            let mut connected = false;
            let mut buf = [0u8; 65_536];
            while Instant::now() < deadline && !connected {
                let _ = server.poll();
                if let Ok((n, _)) = sock.recv_from(&mut buf) {
                    if let Ok(frames) = decode_datagram(&buf[..n]) {
                        for f in frames {
                            if f.msg_type == NetMessageType::ConnectResponse {
                                let est = encode_connection_established_frame(0.01);
                                sock.send_to(&est.encode().unwrap(), remote).unwrap();
                                connected = true;
                            }
                        }
                    }
                }
            }
            assert!(connected, "SimClient failed to complete Lidgren handshake with server");
            let _ = server.poll();
            thread::sleep(Duration::from_millis(5));
            let _ = server.poll();
            Self {
                sock,
                remote,
                next_rel_seq: 0,
                encryption: None,
                inbox: std::collections::VecDeque::new(),
                reassembler: FragmentReassembler::default(),
                disconnected_reason: None,
            }
        }

        fn enable_encryption(&mut self, secret: &[u8; 32]) {
            self.encryption = Some(NetEncryption::new_client(secret));
        }

        fn send_reliable(&mut self, payload: &[u8]) {
            let wire_bytes = if let Some(enc) = self.encryption.as_mut() {
                enc.encrypt(payload).expect("SimClient AEAD encrypt")
            } else {
                payload.to_vec()
            };
            let seq = self.next_rel_seq;
            self.next_rel_seq = (self.next_rel_seq + 1) % 1024;
            let frame = LidgrenFrame::from_bytes(
                NetMessageType::UserReliableOrdered(0),
                seq,
                wire_bytes,
            )
            .unwrap();
            self.sock.send_to(&frame.encode().unwrap(), self.remote).unwrap();
        }

        fn poll_once(&mut self) {
            let mut buf = [0u8; 65_536];
            let mut acks: Vec<(u8, u16)> = Vec::new();
            while let Ok((n, _)) = self.sock.recv_from(&mut buf) {
                let now = Instant::now();
                let Ok(frames) = decode_datagram(&buf[..n]) else {
                    continue;
                };
                for frame in frames {
                    match frame.msg_type {
                        NetMessageType::Disconnect => {
                            let reason = if frame.payload_bit_len > 0 {
                                dmrun_ss14::bitbuf::BitReader::with_bit_len(
                                    &frame.payload,
                                    frame.payload_bit_len as usize,
                                )
                                .and_then(|mut r| r.read_string())
                                .unwrap_or_default()
                            } else {
                                String::new()
                            };
                            self.disconnected_reason = Some(reason);
                        }
                        mt if mt.is_user_data() => {
                            if matches!(
                                mt,
                                NetMessageType::UserReliableOrdered(_)
                                    | NetMessageType::UserReliableUnordered
                                    | NetMessageType::UserReliableSequenced(_)
                            ) {
                                acks.push((mt.to_u8(), frame.seq));
                            }
                            let raw = if frame.is_fragment {
                                match self
                                    .reassembler
                                    .insert(&frame.payload, frame.payload_bit_len, now)
                                    .unwrap()
                                {
                                    Some(reassembled) => reassembled.payload,
                                    None => continue,
                                }
                            } else {
                                frame.payload
                            };
                            let plain = if let Some(enc) = self.encryption.as_mut() {
                                enc.decrypt(&raw).expect("SimClient AEAD decrypt")
                            } else {
                                raw
                            };
                            self.inbox.push_back(plain);
                        }
                        NetMessageType::Ping => {
                            let num = frame.payload.first().copied().unwrap_or(0);
                            let mut p = vec![num];
                            p.extend_from_slice(&0.0f32.to_le_bytes());
                            let pong = LidgrenFrame::from_bytes(NetMessageType::Pong, 0, p).unwrap();
                            let _ = self.sock.send_to(&pong.encode().unwrap(), self.remote);
                        }
                        _ => {}
                    }
                }
                self.sock.set_nonblocking(true).unwrap();
            }
            self.sock.set_nonblocking(false).unwrap();
            self.sock.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
            if !acks.is_empty() {
                let mut ap = Vec::with_capacity(acks.len() * 3);
                for (t, seq) in acks {
                    ap.push(t);
                    ap.push((seq & 0xFF) as u8);
                    ap.push(((seq >> 8) & 0xFF) as u8);
                }
                let ack = LidgrenFrame::from_bytes(NetMessageType::Acknowledge, 0, ap).unwrap();
                let _ = self.sock.send_to(&ack.encode().unwrap(), self.remote);
            }
        }

        fn recv_timeout(&mut self, timeout: Duration) -> Option<Vec<u8>> {
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if let Some(msg) = self.inbox.pop_front() {
                    return Some(msg);
                }
                self.poll_once();
            }
            self.inbox.pop_front()
        }

        fn recv_with_server(
            &mut self,
            server: &mut Ss14Server,
            server_events: &mut Vec<Ss14ClientEvent>,
        ) -> Vec<u8> {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(msg) = self.inbox.pop_front() {
                    return msg;
                }
                server_events.extend(server.poll());
                self.poll_once();
            }
            panic!("timed out waiting for server UDP message");
        }

        fn expect_disconnect_with_server(&mut self, server: &mut Ss14Server) -> String {
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                let _ = server.poll();
                self.poll_once();
                if let Some(reason) = self.disconnected_reason.take() {
                    return reason;
                }
            }
            panic!("expected server to disconnect client");
        }

        fn complete_post_login_bootstrap_with_server(
            &mut self,
            server: &mut Ss14Server,
            schema: &ProtocolSchema,
            server_events: &mut Vec<Ss14ClientEvent>,
        ) -> MappedStrings {
            let raw = self.recv_with_server(server, server_events);
            let _ = MsgStringTableEntries::decode(&raw).unwrap();

            let raw = self.recv_with_server(server, server_events);
            let _ = MsgMapStrServerHandshake::decode(&raw, schema).unwrap();

            let raw = self.recv_with_server(server, server_events);
            let _ = MsgTransferInit::decode(&raw, schema).unwrap();

            self.send_reliable(&MsgMapStrClientHandshake { needs_strings: true }.encode(schema).unwrap());
            self.send_reliable(&MsgTransferAckInit::encode(schema).unwrap());

            let raw = self.recv_with_server(server, server_events);
            let ms = MsgMapStrStrings::decode(&raw, schema).unwrap();
            let (dict, _) = MappedStrings::from_package(&ms.package).unwrap();

            let raw = self.recv_with_server(server, server_events);
            let _ = MsgSyncTimeBase::decode(&raw, schema).unwrap();

            let raw = self.recv_with_server(server, server_events);
            let _ = MsgConVars::decode(&raw, schema).unwrap();

            self.send_reliable(&MsgPlayerListReq::encode(schema).unwrap());

            let raw = self.recv_with_server(server, server_events);
            let _ = MsgPlayerList::decode(&raw, schema).unwrap();

            let raw = self.recv_with_server(server, server_events);
            let _ = MsgLoadInterface::decode(&raw, schema).unwrap();

            self.send_reliable(&MsgAckLoadInterface::encode(schema).unwrap());

            let raw = self.recv_with_server(server, server_events);
            let _ = MsgAllAppearances::decode(&raw, schema).unwrap();

            let raw = self.recv_with_server(server, server_events);
            let _ = MsgUpdateClientInfo::decode(&raw, schema).unwrap();

            let raw = self.recv_with_server(server, server_events);
            let ent = MsgEntity::decode(&raw, schema).unwrap();
            let mut r = NetSerReader::new(&ent.payload, &dict);
            assert_eq!(r.read_polymorphic_type_id().unwrap(), Some(schema.core.all_verbs_event));
            let _ = AllVerbsEvent::decode_body(&mut r, schema).unwrap();

            let raw = self.recv_with_server(server, server_events);
            let ent = MsgEntity::decode(&raw, schema).unwrap();
            let mut r = NetSerReader::new(&ent.payload, &dict);
            assert_eq!(
                r.read_polymorphic_type_id().unwrap(),
                Some(schema.core.update_client_verbs_event)
            );
            let _ = UpdateClientVerbsEvent::decode_body(&mut r, schema).unwrap();

            dict
        }

        fn complete_guest_handshake(&mut self, username: &str, schema: &ProtocolSchema) -> MappedStrings {
            let login = MsgLoginStart {
                user_name: username.to_string(),
                need_pub_key: false,
                encrypt: false,
                can_auth: false,
            };
            self.send_reliable(&login.encode());

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgLoginSuccess");
            let _ = MsgLoginSuccess::decode(&raw, true).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgStringTableEntries");
            let _ = MsgStringTableEntries::decode(&raw).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgMapStrServerHandshake");
            let _ = MsgMapStrServerHandshake::decode(&raw, schema).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgTransferInit");
            let _ = MsgTransferInit::decode(&raw, schema).unwrap();

            self.send_reliable(&MsgMapStrClientHandshake { needs_strings: true }.encode(schema).unwrap());
            self.send_reliable(&MsgTransferAckInit::encode(schema).unwrap());

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgMapStrStrings");
            let ms = MsgMapStrStrings::decode(&raw, schema).unwrap();
            let (dict, _) = MappedStrings::from_package(&ms.package).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgSyncTimeBase");
            let _ = MsgSyncTimeBase::decode(&raw, schema).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgConVars");
            let cv = MsgConVars::decode(&raw, schema).unwrap();
            assert!(
                cv.vars
                    .iter()
                    .any(|(k, v)| k == "net.max_connections" && matches!(v, CvarValue::Int(n) if *n > 0)),
                "MsgConVars must send net.max_connections: {:?}",
                cv.vars
            );
            assert!(
                !cv.vars.iter().any(|(k, _)| k == "net.maxconnections" || k == "net.predict"),
                "MsgConVars must not send net.maxconnections or CLIENTONLY net.predict: {:?}",
                cv.vars
            );

            self.send_reliable(&MsgPlayerListReq::encode(schema).unwrap());

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgPlayerList");
            let _ = MsgPlayerList::decode(&raw, schema).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgLoadInterface");
            let _ = MsgLoadInterface::decode(&raw, schema).unwrap();

            self.send_reliable(&MsgAckLoadInterface::encode(schema).unwrap());

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgAllAppearances");
            let _ = MsgAllAppearances::decode(&raw, schema).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("MsgUpdateClientInfo");
            let _ = MsgUpdateClientInfo::decode(&raw, schema).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("AllVerbsEvent");
            let ent = MsgEntity::decode(&raw, schema).unwrap();
            let mut r = NetSerReader::new(&ent.payload, &dict);
            assert_eq!(r.read_polymorphic_type_id().unwrap(), Some(schema.core.all_verbs_event));
            let _ = AllVerbsEvent::decode_body(&mut r, schema).unwrap();

            let raw = self.recv_timeout(Duration::from_secs(3)).expect("UpdateClientVerbsEvent");
            let ent = MsgEntity::decode(&raw, schema).unwrap();
            let mut r = NetSerReader::new(&ent.payload, &dict);
            assert_eq!(
                r.read_polymorphic_type_id().unwrap(),
                Some(schema.core.update_client_verbs_event)
            );
            let _ = UpdateClientVerbsEvent::decode_body(&mut r, schema).unwrap();

            dict
        }

        fn disconnect(self) {
            let frame = encode_disconnect_frame("Bye!").unwrap();
            let _ = self.sock.send_to(&frame.encode().unwrap(), self.remote);
        }
    }

    #[test]
    fn pixel_movement_does_not_double_count_step_xy() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let mut missing = HashSet::new();
        let mut held = Vec::new();

        // DMRun emits `"step": [step_x, step_y]` AND `"x": pixel_x + step_x`, `"y": pixel_y + step_y`.
        // Here pixel_x = 4, pixel_y = -2, pixel_w = 1, pixel_z = 3, step_x = 16, step_y = 8.
        let app_json = json!({
            "step": [16, 8],
            "x": 20,
            "y": 6,
            "w": 1,
            "z": 3,
            "d": 4,
            "a": 200,
            "tr": [0, -1, 4, 1, 0, -2],
        });
        let (sx, sy) = extract_step_xy(&app_json);
        assert_eq!((sx, sy), (16.0, 8.0));
        let local_pos = [5.0 + sx / 32.0, 7.0 + sy / 32.0];
        assert_eq!(local_pos, [5.5, 7.25]);

        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut dyn_cache = DynamicIconCache::new();
        let app = convert_appearance_json(
            &mut server,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut held,
            None,
            "Runner",
            &app_json,
            8.0,
            (32, 32),
            false,
            false,
            None,
            0,
        );
        // PixelOffset MUST be (pixel_x + pixel_w, pixel_y + pixel_z) = (5, 1), NOT (21, 9)!
        assert_eq!(app.pixel_offset, (5, 1));
        assert_eq!(app.direction, 4);
        assert_eq!(app.alpha, 200);
        // DMRun [a,b,c,d,e,f] -> OpenDream [a,d,b,e,c,f]
        assert_eq!(app.transform, [0.0, 1.0, -1.0, 0.0, 4.0, -2.0]);
        server.shutdown();
    }

    #[test]
    fn e2e_dm_world_ss14_walk_click_state_output_and_browse() {
        let dir = tempfile::tempdir().unwrap();
        // Provide a static .dmi file so DMRun emits renderable appearances and we also verify Rsc/<id> preload.
        let dmi_path = dir.path().join("sprites.dmi");
        std::fs::write(&dmi_path, b"PNG-SYNTHETIC-DMI-FOR-E2E-TEST").unwrap();

        let dme = dir.path().join("ss14_e2e.dme");
        std::fs::write(
            &dme,
            r#"
world
    name = "SS14 E2E World"
    maxx = 10
    maxy = 10
    maxz = 1
    turf = /turf/floor
    mob = /mob/player

/turf/floor
    name = "Station Floor"
    icon = 'sprites.dmi'
    icon_state = "floor"

/obj/item/button
    name = "Red Button"
    icon = 'sprites.dmi'
    icon_state = "button"
    Click()
        usr << "Clicked Red Button!"

/mob/player
    name = "Space Explorer"
    icon = 'sprites.dmi'
    icon_state = "player"
    Login()
        ..()
        loc = locate(5, 5, 1)
        new /obj/item/button(locate(5, 6, 1))
        usr << "Hello SS14!"
        usr << browse("<html><body>TGUI OK</body></html>", "window=test_ui;size=400x300")
"#,
        )
        .unwrap();

        let pack_zip = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack_zip);

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();

        let (net_tx, net_rx) = channel();
        let next_conn = Arc::new(AtomicU64::new(1));
        let verb_catalog = extract_world_verbs(&vm);

        let mut handle = spawn(
            Ss14RuntimeConfig {
                bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
                cli: Ss14CliConfig {
                    port: 0,
                    client_pack: pack_zip,
                    auth_mode: AuthMode::Optional,
                    ckey_policy: Ss14CkeyPolicy::Namespace,
                    auth_server_url: DEFAULT_AUTH_URL.to_string(),
                    hub_urls: Vec::new(),
                    public_address: None,
                    data_dir: Some(dir.path().join("ss14_data")),
                    preload_rsc: true,
                    tags: Vec::new(),
                    desc: String::new(),
                },
                dme_dir: dir.path().to_path_buf(),
                rsc_root: dir.path().to_path_buf(),
                server_name: "SS14 E2E World".into(),
                explicit_server_name: None,
                initial_map: None,
                initial_round_id: None,
                initial_run_level: 1,
                max_players: 16,
                tick_rate: 20,
                icon_size: {
                    let (iw, ih) = vm.world_icon_size();
                    (i32::from(iw), i32::from(ih))
                },
                default_view: vm.world_view_extent(),
                dmf_source: None,
                verb_catalog,
                declared_resources: vec!["sprites.dmi".into()],
                rsc_cache: vm.ext.rsc_cache.clone(),
                web_icons: empty_web_icons(),
            },
            net_tx,
            next_conn,
        )
        .expect("spawn SS14 server");

        let schema = ProtocolSchema::opendream_299_2_2();
        let mut client = SimClient::connect(handle.local_addr());
        let dict = client.complete_guest_handshake("Ss14Tester", schema);

        // Pump DMRun world loop until Connect is processed and initial view/messages arrive
        let mut client_obj = None;
        let mut got_hello = false;
        let mut got_browse = false;
        let mut got_state = false;
        let mut button_net_entity: Option<i32> = None;

        let id_output = schema.require_msg_id("MsgOutput").unwrap();
        let id_browse = schema.require_msg_id("MsgBrowse").unwrap();
        let id_state = schema.require_msg_id("MsgState").unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !(got_hello && got_browse && got_state && button_net_entity.is_some()) {
            while let Ok(ev) = net_rx.try_recv() {
                match ev {
                    NetEvent::Connect { login, out, .. } => {
                        let cid = vm.connect(&login, out);
                        client_obj = Some(cid);
                    }
                    NetEvent::Input { text, .. } => {
                        if let Some(cid) = client_obj {
                            vm.handle_input(cid, &text);
                        }
                    }
                    NetEvent::Disconnect { .. } => {
                        if let Some(cid) = client_obj.take() {
                            vm.disconnect(cid);
                        }
                    }
                    _ => {}
                }
            }
            vm.tick();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                match raw.first().copied() {
                    Some(id) if id == id_output => {
                        let out = MsgOutput::decode(&raw, schema).unwrap();
                        if out.value.contains("Hello SS14!") {
                            got_hello = true;
                        }
                    }
                    Some(id) if id == id_browse => {
                        let b = MsgBrowse::decode(&raw, schema).unwrap();
                        if b.window.as_deref() == Some("test_ui")
                            && b.html_source.as_deref().unwrap_or("").contains("TGUI OK")
                            && b.size == (400, 300)
                        {
                            got_browse = true;
                        }
                    }
                    Some(id) if id == id_state => {
                        let st = MsgState::decode(&raw, schema, &dict).unwrap();
                        got_state = true;
                        if let Some(ents) = &st.state.entity_states {
                            for ent in ents {
                                if let Some(changes) = &ent.component_changes {
                                    for ch in changes {
                                        if let Some(ComponentState::MetaData(meta)) = &ch.state {
                                            if meta.name.as_deref() == Some("Red Button") {
                                                button_net_entity = Some(ent.net_entity);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        assert!(got_hello, "client must receive MsgOutput('Hello SS14!')");
        assert!(got_browse, "client must receive MsgBrowse('test_ui', 400x300)");
        assert!(got_state, "client must receive MsgState GameState");
        let button_ent = button_net_entity.expect("Red Button entity must be present in MsgState");

        let cid = client_obj.expect("DM client connected");
        let mob = vm.client_mob(cid).expect("mob exists");
        assert_eq!(vm.coords(mob), Some((5, 5, 1)));

        // Send ExecuteVerbEvent(".north", verb_id = 0) -> mob walks north to (5, 6, 1)!
        let walk_ev = ExecuteVerbEvent {
            arguments: Vec::new(),
            src: ClientObjectReference::CLIENT,
            verb_id: 0, // .north
        };
        let walk_wire = MsgEntity::system_message(1, 1, walk_ev.encode_payload(schema, &dict))
            .encode(schema)
            .unwrap();
        client.send_reliable(&walk_wire);

        // Send AtomClickedEvent on Red Button -> DM Click() runs and outputs "Clicked Red Button!"
        let click_ev = AtomClickedEvent {
            clicked_atom: ClientObjectReference::entity(button_ent),
            params: ClickParams {
                icon_x: 16,
                icon_y: 16,
                ..ClickParams::default()
            },
        };
        let click_wire = MsgEntity::system_message(1, 2, click_ev.encode_payload(schema, &dict))
            .encode(schema)
            .unwrap();
        client.send_reliable(&click_wire);

        let mut got_click_reply = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !(vm.coords(mob) == Some((5, 6, 1)) && got_click_reply) {
            while let Ok(ev) = net_rx.try_recv() {
                if let NetEvent::Input { text, .. } = ev {
                    vm.handle_input(cid, &text);
                }
            }
            vm.tick();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_output) {
                    let out = MsgOutput::decode(&raw, schema).unwrap();
                    if out.value.contains("Clicked Red Button!") {
                        got_click_reply = true;
                    }
                }
            }
        }

        assert_eq!(
            vm.coords(mob),
            Some((5, 6, 1)),
            "mob must have stepped north after ExecuteVerbEvent('.north')"
        );
        assert!(
            got_click_reply,
            "client must receive MsgOutput('Clicked Red Button!') after AtomClickedEvent"
        );

        client.disconnect();
        handle.shutdown();
    }

    fn connect_test_peer(
        server: &mut Ss14Server,
        username: &str,
        schema: &'static ProtocolSchema,
    ) -> (PeerId, SimClient, MappedStrings) {
        let addr = server.local_addr();
        let name = username.to_string();
        let client_thread = thread::spawn(move || {
            let mut client = SimClient::connect(addr);
            let dict = client.complete_guest_handshake(&name, schema);
            (client, dict)
        });
        let mut peer_id = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && (peer_id.is_none() || !client_thread.is_finished()) {
            for ev in server.poll() {
                if let Ss14ClientEvent::Joined { peer_id: p, .. } = ev {
                    peer_id = Some(p);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        let (client, dict) = client_thread.join().expect("SimClient handshake thread");
        let peer_id = peer_id.expect("peer joined");
        (peer_id, client, dict)
    }

    #[test]
    fn empty_grid_lobby_places_placeholder_tile_and_sets_authoritative_sight() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "LobbyTester", schema);

        let (_tx, rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, rx, (32, 32), (15, 15)));
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();

        // 1. Lobby / empty-space view: 0 turfs, 1 HUD screen object, sightFlags = 0
        let lobby_view = json!({
            "t": "view",
            "cx": 1,
            "cy": 1,
            "cz": 1,
            "rx": 7,
            "ry": 7,
            "tl": 0.5,
            "eyeId": 0,
            "sightFlags": 0,
            "atoms": [],
            "screen": [[99, "CENTER,CENTER", "LobbyTitle", {"mt": "Welcome"}]]
        });
        apply_view_message(
            peer_id,
            &lobby_view,
            false,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert!(
            sessions[&peer_id].active_turf_coords.contains(&(1, 1)),
            "placeholder tile at eye (1,1) must be tracked in active_turf_coords"
        );
        assert!(
            !sessions[&peer_id].turf_coords_to_obj.contains_key(&(1, 1, 1)),
            "placeholder tile must not register a fake clickable DM turf"
        );
        assert!(server.flush_peer_state(peer_id).unwrap());

        let id_state = schema.require_msg_id("MsgState").unwrap();
        let mut got_grid_tile = false;
        let mut got_sight = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && (!got_grid_tile || got_sight.is_none()) {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_state) {
                    let st = MsgState::decode(&raw, schema, &dict).unwrap();
                    for ent in st.state.entity_states.unwrap_or_default() {
                        for ch in ent.component_changes.unwrap_or_default() {
                            match ch.state {
                                Some(ComponentState::MapGrid(grid)) => {
                                    for (origin, chunk) in grid.full_grid_data {
                                        if origin == (0, 0) {
                                            // Tile (1, 1) -> index 1 * 16 + 1 = 17
                                            let tile = chunk.tile_data.as_ref().expect("chunk tile data")[17];
                                            assert_ne!(
                                                tile.type_id, 0,
                                                "placeholder tile must have non-zero appearance ID so TryFindGridAt succeeds"
                                            );
                                            got_grid_tile = true;
                                        }
                                    }
                                }
                                Some(ComponentState::DreamMobSight(s)) => {
                                    got_sight = Some(s);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        assert!(got_grid_tile, "MapGrid must contain non-empty placeholder tile at eye (1,1)");
        let sight = got_sight.expect("DreamMobSightComponentState must be present on eye");
        assert_eq!(sight.see_invisibility, 127);
        assert_eq!(
            sight.sight,
            sight_flags::SEE_MOBS | sight_flags::SEE_OBJS | sight_flags::SEE_TURFS
        );

        // 2. When a real turf arrives at (1, 1), it replaces the placeholder cleanly without clobbering.
        let real_view = json!({
            "t": "view",
            "cx": 1,
            "cy": 1,
            "cz": 1,
            "rx": 7,
            "ry": 7,
            "tl": 0.5,
            "eyeId": 0,
            "sightFlags": 0,
            "atoms": [[500, 1, 1, 0, "Real Floor", {"s": "floor", "l": 2.0, "p": -2.0}]],
            "screen": []
        });
        apply_view_message(
            peer_id,
            &real_view,
            false,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert_eq!(sessions[&peer_id].turf_coords_to_obj.get(&(1, 1, 1)), Some(&500));

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn transform_matrix_matches_byond_rotation_scale_and_translation() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut held = Vec::new();

        // Helper reproducing OpenDreamClient's `DreamViewOverlay.ProcessIconComponents`:
        // Matrix3x2(Transform[0], -Transform[2], -Transform[1], Transform[3], Transform[4], Transform[5])
        let to_overlay_mat = |t: [f32; 6]| -> [f32; 6] { [t[0], -t[2], -t[1], t[3], t[4], t[5]] };

        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();

        // 1. 90-degree clockwise BYOND `matrix().Turn(90)` = [0, 1, 0, -1, 0, 0]
        let rot90 = crate::natives::matrix::mat_turn(90.0);
        let rot_json = json!({ "tr": [rot90[0], rot90[1], rot90[2], rot90[3], rot90[4], rot90[5]] });
        let rot_app = convert_appearance_json(&mut server, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut held, None, "", &rot_json, 0.0, (32, 32), false, false, None, 0);
        // OpenDream [a, d, b, e, c, f] = [0, -1, 1, 0, 0, 0]
        assert_eq!(rot_app.transform, [0.0, -1.0, 1.0, 0.0, 0.0, 0.0]);
        assert_eq!(to_overlay_mat(rot_app.transform), [0.0, -1.0, 1.0, 0.0, 0.0, 0.0]);

        // 2. Scale(2, 3) = [2, 0, 0, 0, 3, 0]
        let scale_json = json!({ "tr": [2.0, 0.0, 0.0, 0.0, 3.0, 0.0] });
        let scale_app = convert_appearance_json(&mut server, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut held, None, "", &scale_json, 0.0, (32, 32), false, false, None, 0);
        assert_eq!(scale_app.transform, [2.0, 0.0, 0.0, 3.0, 0.0, 0.0]);
        assert_eq!(to_overlay_mat(scale_app.transform), [2.0, 0.0, 0.0, 3.0, 0.0, 0.0]);

        // 3. Translate(4, -5) = [1, 0, 4, 0, 1, -5]
        let trans_json = json!({ "tr": [1.0, 0.0, 4.0, 0.0, 1.0, -5.0] });
        let trans_app = convert_appearance_json(&mut server, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut held, None, "", &trans_json, 0.0, (32, 32), false, false, None, 0);
        assert_eq!(trans_app.transform, [1.0, 0.0, 0.0, 1.0, 4.0, -5.0]);
        assert_eq!(to_overlay_mat(trans_app.transform), [1.0, 0.0, 0.0, 1.0, 4.0, -5.0]);

        server.shutdown();
    }

    #[test]
    fn color_matrix_and_appearance_float_fields_filters_and_vis_contents() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let mut missing = HashSet::new();
        let mut held = Vec::new();

        // 1. DMRun appearance.rs emits floats (`128.0`, `-100.0`, `4.0`, `2.0`) via `push_json_f32`!
        let pm_json = json!({
            "s": "lighting",
            "d": 4.0,
            "m": 0.0,
            "l": 0.0,
            "p": -100.0,
            "f": 128.0,
            "b": 4.0,
            "vf": 16.0,
            "a": 200.0,
            "inv": 60.0,
            "override": 1.0,
            "rt": "*lighting_target",
            "rs": "lighting_source",
            "mt": "Darkness",
            "mw": 64.0,
            "mh": 48.0,
            "mx": -8.0,
            "my": 4.0,
            "c": [
                0.5, 0.0, 0.0, 0.0,
                0.0, 0.6, 0.0, 0.0,
                0.0, 0.0, 0.7, 0.0,
                0.0, 0.0, 0.0, 1.0,
                0.1, 0.2, 0.3, 0.0
            ],
            "filters": [
                {"type": "alpha", "name": "mask", "render_source": "*emissive", "flags": 1.0, "x": 2.0, "y": -3.0},
                {"type": "color", "color": [1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.25, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0], "space": 0.0},
                {"type": "blur", "size": 2.5},
                {"type": "greyscale"}
            ],
            "o": [
                {"s": "explicit_dir", "d": 1.0},
                {"s": "inherit_dir"}
            ],
            "vc": [
                {"s": "vc_over", "vf": 1.0},
                {"s": "vc_under", "vf": 64.0}
            ]
        });

        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut dyn_cache = DynamicIconCache::new();
        let app = convert_appearance_json(
            &mut server,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut held,
            None,
            "LightingMaster",
            &pm_json,
            0.0,
            (32, 32),
            false,
            false,
            None,
            0,
        );
        assert_eq!(app.direction, 4);
        assert!(app.inherits_direction, "root appearance inherits_direction stays true");
        assert_eq!(app.mouse_opacity, 0);
        assert_eq!(app.plane, -100, "float JSON plane -100.0 must not be dropped");
        assert_eq!(app.appearance_flags, 128, "float JSON PLANE_MASTER 128.0 must not be dropped");
        assert_eq!(app.blend_mode, 4, "float JSON BLEND_MULTIPLY 4.0 must not be dropped");
        assert_eq!(app.vis_flags, 16);
        assert_eq!(app.alpha, 200);
        assert_eq!(app.invisibility, 60);
        assert!(app.override_flag);
        assert_eq!(app.render_target.as_deref(), Some("*lighting_target"));
        assert_eq!(app.render_source.as_deref(), Some("lighting_source"));
        assert_eq!(app.maptext.as_deref(), Some("Darkness"));
        assert_eq!(app.maptext_size, (64, 48));
        assert_eq!(app.maptext_offset, (-8, 4));
        assert_eq!(app.color_matrix[0], 0.5);
        assert_eq!(app.color_matrix[5], 0.6);
        assert_eq!(app.color_matrix[10], 0.7);
        assert_eq!(app.color_matrix[15], 1.0);
        assert_eq!(app.color_matrix[16], 0.1);
        assert_eq!(app.color_matrix[17], 0.2);
        assert_eq!(app.color_matrix[18], 0.3);

        // Overlays: 2 explicit + 1 vis_contents overlay; underlays: 1 vis_contents underlay (vf=64)
        assert_eq!(app.overlays.len(), 3);
        assert_eq!(app.underlays.len(), 1);
        let ov0 = server.appearances().get(app.overlays[0]).unwrap();
        assert_eq!(ov0.direction, 1);
        assert!(!ov0.inherits_direction, "child overlay with explicit d must not inherit parent dir");
        let ov1 = server.appearances().get(app.overlays[1]).unwrap();
        assert!(ov1.inherits_direction, "child overlay without d inherits parent dir");

        // Filters: verify exact NetSerializer TypeID & field order on DreamFilterAlpha
        assert_eq!(app.filters.len(), 4);
        let schema = server.schema();
        let mut r = NetSerReader::new(&app.filters[0], server.mapped_strings());
        assert_eq!(
            r.read_polymorphic_type_id().unwrap(),
            schema.type_id("OpenDreamShared.Dream.DreamFilterAlpha")
        );
        assert_eq!(
            r.read_mapped_string_field(schema.core.string).unwrap().as_deref(),
            Some("mask")
        );
        assert_eq!(
            r.read_mapped_string_field(schema.core.string).unwrap().as_deref(),
            Some("alpha")
        );
        assert!(!r.read_bool().unwrap());
        assert_eq!(r.read_i16().unwrap(), 1);
        assert_eq!(r.read_i32().unwrap(), 0);
        assert_eq!(
            r.read_mapped_string_field(schema.core.string).unwrap().as_deref(),
            Some("*emissive")
        );
        assert_eq!(r.read_f32().unwrap(), 2.0);
        assert_eq!(r.read_f32().unwrap(), -3.0);

        // 2. Color matrix shorthand: 4 RGB strings (TianGuan13 freon_color_matrix) -> row 3 stays alpha identity, row 4 is offset!
        let freon_cm = parse_color_matrix(&[
            json!("#ff0000"),
            json!("#00ff00"),
            json!("#0000ff"),
            json!("#102030"),
        ]);
        assert!((freon_cm[0] - 1.0).abs() < 1e-6);
        assert!((freon_cm[5] - 1.0).abs() < 1e-6);
        assert!((freon_cm[10] - 1.0).abs() < 1e-6);
        assert_eq!(freon_cm[15], 1.0, "4-RGB color matrix must preserve alpha identity");
        assert!((freon_cm[16] - 0x10 as f32 / 255.0).abs() < 1e-6);
        assert!((freon_cm[17] - 0x20 as f32 / 255.0).abs() < 1e-6);
        assert!((freon_cm[18] - 0x30 as f32 / 255.0).abs() < 1e-6);

        server.shutdown();
    }

    #[test]
    fn verb_catalog_preserves_keydown_keyup_5_args_across_dynamic_verbs_and_dispatches_to_vm() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("verbs_test.dme");
        std::fs::write(
            &dme,
            r#"
world
    maxx = 5
    maxy = 5
    maxz = 1
    mob = /mob/living/human

/client
    var/last_keydown = ""
    var/last_keyup = ""
    var/reset_count = 0
    verb/keyDown(_key as text, mousepos_x as num, mousepos_y as num, sizex as num, sizey as num)
        set name = "keyDown"
        set hidden = TRUE
        set instant = TRUE
        last_keydown = "[_key]:[mousepos_x],[mousepos_y],[sizex],[sizey]"
    verb/keyUp(_key as text, mousepos_x as num, mousepos_y as num, sizex as num, sizey as num)
        set name = "keyUp"
        set hidden = TRUE
        set instant = TRUE
        last_keyup = "[_key]:[mousepos_x],[mousepos_y],[sizex],[sizey]"
    verb/reset_held_keys_verb()
        set name = "Reset Held Keys"
        set hidden = TRUE
        reset_count++

/mob/living/human
    var/last_said = ""
    verb/say(msg as text)
        set name = "Say"
        set category = "IC"
        last_said = msg
"#,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();

        let catalog = extract_world_verbs(&vm);

        // Verify all 5 typed args on keyDown / keyUp and subtype /mob/living/human/verb/say
        let kd = catalog.by_key.get("keydown").expect("keyDown in catalog");
        assert!(kd.hidden_attribute);
        assert_eq!(kd.arguments.len(), 5);
        assert_eq!(kd.arguments[0].types, dream_value_type::TEXT);
        assert_eq!(kd.arguments[1].types, dream_value_type::NUM);
        assert_eq!(kd.arguments[2].types, dream_value_type::NUM);
        assert_eq!(kd.arguments[3].types, dream_value_type::NUM);
        assert_eq!(kd.arguments[4].types, dream_value_type::NUM);

        let ku = catalog.by_key.get("keyup").expect("keyUp in catalog");
        assert!(ku.hidden_attribute);
        assert_eq!(ku.arguments.len(), 5);

        let say = catalog.by_key.get("say").expect("subtype /mob/living/human/verb/say in catalog");
        assert_eq!(say.category.as_deref(), Some("IC"));
        assert_eq!(say.arguments.len(), 1);
        assert_eq!(say.arguments[0].types, dream_value_type::TEXT);

        assert!(
            catalog
                .hidden_client_verbs
                .iter()
                .any(|v| v.name.as_deref() == Some("keyDown")),
            "keyDown must be in hidden_client_verbs"
        );
        assert!(
            catalog
                .hidden_client_verbs
                .iter()
                .any(|v| v.name.as_deref() == Some("Reset Held Keys")),
            "Reset Held Keys must be in hidden_client_verbs"
        );

        // Spawn SS14 server with catalog, connect a client, feed dynamic `"verbs"` JSON,
        // and verify `keyDown`, `keyUp`, `Reset Held Keys`, and `Say` retain all args and execute!
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.initial_verbs = catalog.initial_verbs.clone();
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "VerbTester", schema);

        let (net_tx, net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(7, ws_rx, (32, 32), (15, 15)));
        let mut missing = HashSet::new();

        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &vm.ext.rsc_cache, &web_icons);
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();
        // Simulate DMRun sending dynamic `"verbs"` list (which only includes non-hidden proc names!).
        handle_dmrun_json(
            peer_id,
            &json!({ "t": "verbs", "list": ["say"] }),
            &mut server,
            &mut sessions,
            &rsc_ctx,
            None,
            &catalog,
            &net_tx,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
            &mut browse_cache,
            None,
        );

        // Verify registered verbs on server retain 5 args for keyDown/keyUp and 1 TEXT arg for Say!
        let kd_id = server
            .verbs()
            .iter()
            .position(|v| v.name.as_deref() == Some("keyDown"))
            .expect("keyDown registered") as i32;
        assert_eq!(server.verb_info(kd_id).unwrap().arguments.len(), 5);

        let reset_id = server
            .verbs()
            .iter()
            .position(|v| v.name.as_deref() == Some("Reset Held Keys"))
            .expect("Reset Held Keys registered") as i32;

        let say_id = server
            .verbs()
            .iter()
            .position(|v| v.name.as_deref() == Some("Say"))
            .expect("Say registered with catalog metadata") as i32;
        let say_info = server.verb_info(say_id).unwrap();
        assert_eq!(say_info.arguments.len(), 1);
        assert_eq!(say_info.arguments[0].types, dream_value_type::TEXT);
        assert_eq!(say_info.category.as_deref(), Some("IC"));

        // Verify UpdateClientVerbsEvent received by client STILL includes keyDown & Reset Held Keys!
        let id_entity = schema.require_msg_id("MsgEntity").unwrap();
        let mut active_verb_ids: Option<Vec<i32>> = None;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && active_verb_ids.is_none() {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_entity) {
                    let ent = MsgEntity::decode(&raw, schema).unwrap();
                    let mut r = NetSerReader::new(&ent.payload, &dict);
                    if r.read_polymorphic_type_id().unwrap() == Some(schema.core.update_client_verbs_event) {
                        let ev = UpdateClientVerbsEvent::decode_body(&mut r, schema).unwrap();
                        active_verb_ids = Some(ev.verb_ids);
                    }
                }
            }
        }
        let ids = active_verb_ids.expect("UpdateClientVerbsEvent delivered");
        assert!(ids.contains(&kd_id), "keyDown must remain active after dynamic verbs update");
        assert!(ids.contains(&reset_id), "Reset Held Keys must remain active");
        assert!(ids.contains(&say_id), "Say must be active");

        // Now connect a real VM client and verify 5-arg ExecuteVerbEvent("keyDown") and
        // space-containing "Reset Held Keys" dispatch accurately into DMRun's command parser!
        let (out_tx, _out_rx) = channel();
        let login = Login {
            key: "VerbTester".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1234567890".into(),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let dm_client = vm.connect(&login, WsOut::from_ss14(out_tx, true));

        let sess = &sessions[&peer_id];
        emit_verb_to_dmrun(
            sess,
            "keyDown",
            &[
                VerbArgValue::String("\"W\"".into()),
                VerbArgValue::Float(120.0),
                VerbArgValue::Float(240.0),
                VerbArgValue::Float(640.0),
                VerbArgValue::Float(480.0),
            ],
            &net_tx,
        );
        emit_verb_to_dmrun(sess, "Reset Held Keys", &[], &net_tx);
        emit_verb_to_dmrun(
            sess,
            "Say",
            &[VerbArgValue::String("hello station".into())],
            &net_tx,
        );

        while let Ok(NetEvent::Input { text, .. }) = net_rx.try_recv() {
            vm.handle_input(dm_client, &text);
        }
        vm.tick();

        let last_kd = vm
            .get_var(&crate::value::Value::Ref(dm_client), "last_keydown")
            .unwrap();
        match last_kd {
            crate::value::Value::Text(t) => assert_eq!(t.flat().as_ref(), "W:120,240,640,480"),
            other => panic!("expected Text for last_keydown, got {other:?}"),
        }
        let reset_cnt = vm
            .get_var(&crate::value::Value::Ref(dm_client), "reset_count")
            .unwrap();
        assert_eq!(reset_cnt.as_num(), Some(1.0));
        let dm_mob = vm.client_mob(dm_client).unwrap();
        let last_said = vm
            .get_var(&crate::value::Value::Ref(dm_mob), "last_said")
            .unwrap();
        match last_said {
            crate::value::Value::Text(t) => assert_eq!(t.flat().as_ref(), "hello station"),
            other => panic!("expected Text for last_said, got {other:?}"),
        }

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn winset_sanitization_rewrites_info_child_and_drops_unsupported_tg13_calls() {
        let mut skipped = HashSet::new();

        // 1. Global browser-options & empty winsets skipped
        assert_eq!(
            sanitize_winset("", "", Some(&mut skipped)),
            None,
            "empty winset('', '') must be skipped"
        );
        assert_eq!(
            sanitize_winset("", "   ;  ", Some(&mut skipped)),
            None,
            "whitespace/separator-only winset must be skipped"
        );
        assert_eq!(
            sanitize_winset("mapwindow", "", Some(&mut skipped)),
            None,
            "empty params must always be skipped"
        );
        assert_eq!(
            sanitize_winset("", "browser-options=find,refresh", Some(&mut skipped)),
            None
        );
        assert_eq!(
            sanitize_winset("", "browser-options=+devtools;mapwindow.is-visible=true", Some(&mut skipped)),
            Some(("".into(), "mapwindow.is-visible=true".into()))
        );

        // 2. TianGuan13 IME release macros skipped regardless of `"default."` prefix or key,
        //    and general F16..F24 macros (and their `"default."`-prefixed teardowns) skipped,
        //    while non-IME F15 macros remain allowed!
        assert_eq!(
            sanitize_winset(
                "ime_release_abc",
                "parent=default&name=F16%2BUP&command=KeyUp+%22F16%22",
                Some(&mut skipped)
            ),
            None
        );
        assert_eq!(
            sanitize_winset(
                "ime_release_def",
                "parent=default;name=F24+UP;command=KeyUp F24",
                Some(&mut skipped)
            ),
            None
        );
        assert_eq!(
            sanitize_winset("ime_release_abc", "parent=", Some(&mut skipped)),
            None,
            "teardown of skipped IME macro should be skipped"
        );
        assert_eq!(
            sanitize_winset("default.ime_release_abc", "parent=", Some(&mut skipped)),
            None,
            "default.-prefixed ime_release_ teardown must be skipped"
        );
        assert_eq!(
            sanitize_winset("custom.ime_release_xyz", "parent=null", Some(&mut skipped)),
            None,
            "any macro-set-prefixed .ime_release_ control must be skipped"
        );
        assert_eq!(
            sanitize_winset(
                "ime_release_f15",
                "parent=default&name=F15%2BUP&command=KeyUp+%22F15%22",
                Some(&mut skipped)
            ),
            None,
            "all BYOND-IME ime_release_* macros are skipped on OpenDreamClient"
        );
        assert_eq!(
            sanitize_winset("", ";default.ime_release_abc.parent=null", Some(&mut skipped)),
            None,
            "global erase_all_macros teardown containing only default.ime_release_* must return None"
        );
        assert_eq!(
            sanitize_winset(
                "",
                ";default.ime_release_abc.parent=null;mapwindow.is-visible=true",
                Some(&mut skipped)
            ),
            Some(("".into(), "mapwindow.is-visible=true".into()))
        );
        assert_eq!(
            sanitize_winset(
                "default-f16",
                "parent=default;name=F16+UP;command=KeyUp F16",
                Some(&mut skipped)
            ),
            None
        );
        assert_eq!(
            sanitize_winset("default.default-f16", "parent=null", Some(&mut skipped)),
            None,
            "default.-prefixed teardown matching skipped_winset_controls must be skipped"
        );
        assert!(
            sanitize_winset(
                "default-f15",
                "parent=default&name=F15%2BUP&command=KeyUp+%22F15%22",
                Some(&mut skipped)
            )
            .is_some()
        );

        // 3. Legacy `info.info_child` rewritten to `infowindow.info_child` (not double-rewritten)
        assert_eq!(
            sanitize_winset("info.info_child", "left=statwindow", Some(&mut skipped)),
            Some(("infowindow.info_child".into(), "left=statwindow".into()))
        );
        assert_eq!(
            sanitize_winset("", "info.info_child.left=statwindow", Some(&mut skipped)),
            Some(("".into(), "infowindow.info_child.left=statwindow".into()))
        );
        assert_eq!(
            sanitize_winset("infowindow.info_child", "left=statwindow", Some(&mut skipped)),
            Some(("infowindow.info_child".into(), "left=statwindow".into()))
        );

        // 4. `inner-background-color` stripped cleanly
        assert_eq!(
            sanitize_winset(
                "mapwindow.escape_menu",
                "inner-background-color=transparent;is-visible=true",
                Some(&mut skipped)
            ),
            Some(("mapwindow.escape_menu".into(), "is-visible=true".into()))
        );
        assert_eq!(
            sanitize_winset(
                "",
                "mapwindow.escape_menu.inner-background-color=transparent",
                Some(&mut skipped)
            ),
            None
        );
    }

    #[test]
    fn winget_focus_replies_immediately_and_browse_display_zero_routes_to_browse_rsc() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, _dict) = connect_test_peer(&mut server, "UiTester", schema);

        let (net_tx, net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(42, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = Arc::new(Mutex::new(crate::fast::HashMap::default()));
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();

        // 1. `winget(src, "", "focus")` -> immediate server-side reply on `net_rx`, no MsgWinGet
        handle_dmrun_json(
            peer_id,
            &json!({ "t": "winget", "id": 901, "controls": [], "props": ["focus"] }),
            &mut server,
            &mut sessions,
            &rsc_ctx,
            None,
            &catalog,
            &net_tx,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
            &mut browse_cache,
            None,
        );
        let NetEvent::Input { conn, text } = net_rx.try_recv().expect("immediate winget_reply") else {
            panic!("expected NetEvent::Input");
        };
        assert_eq!(conn, 42);
        let reply: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(reply["t"], "winget_reply");
        assert_eq!(reply["id"], 901);
        assert_eq!(reply["values"][".focus"], "mapwindow.map");
        assert!(sessions[&peer_id].pending_prompts.is_empty());

        // 2. `browse(json_text, "file=asset_data.json;display=0")` -> MsgBrowseResource, NOT MsgBrowse!
        let payload_str = r#"{"manifest":"ok"}"#;
        handle_dmrun_json(
            peer_id,
            &json!({
                "t": "browse",
                "options": "file=asset_data.json;display=0",
                "html": payload_str
            }),
            &mut server,
            &mut sessions,
            &rsc_ctx,
            None,
            &catalog,
            &net_tx,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
            &mut browse_cache,
            None,
        );

        let id_browse = schema.require_msg_id("MsgBrowse").unwrap();
        let id_browse_rsc = schema.require_msg_id("MsgBrowseResource").unwrap();
        let mut got_rsc = None;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && got_rsc.is_none() {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                let first = raw.first().copied();
                assert_ne!(
                    first,
                    Some(id_browse),
                    "browse with file=...;display=0 must NEVER emit MsgBrowse"
                );
                if first == Some(id_browse_rsc) {
                    got_rsc = Some(MsgBrowseResource::decode(&raw, schema).unwrap());
                }
            }
        }
        let rsc = got_rsc.expect("MsgBrowseResource must be emitted");
        assert_eq!(rsc.filename, "asset_data.json");
        assert_eq!(rsc.data_hash, blake2b_256_bytes(payload_str.as_bytes()));

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn explicit_server_name_tags_desc_and_round_meta_override_world_name() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let (net_tx, _net_rx) = channel();
        let next_conn = Arc::new(AtomicU64::new(1));
        let rsc_cache = Arc::new(Mutex::new(crate::fast::HashMap::default()));

        let mut handle = spawn(
            Ss14RuntimeConfig {
                bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
                cli: Ss14CliConfig {
                    port: 0,
                    client_pack: pack.clone(),
                    auth_mode: AuthMode::Optional,
                    ckey_policy: Ss14CkeyPolicy::Namespace,
                    auth_server_url: DEFAULT_AUTH_URL.to_string(),
                    hub_urls: Vec::new(),
                    public_address: None,
                    data_dir: Some(dir.path().join("ss14_data")),
                    preload_rsc: false,
                    tags: vec!["lang:zh-Hans".into(), "rp:med".into()],
                    desc: "TianGuan13 Live Test Server".into(),
                },
                dme_dir: dir.path().to_path_buf(),
                rsc_root: dir.path().to_path_buf(),
                server_name: "/tg/ Station 13".into(),
                explicit_server_name: Some("TianGuan13 SS14 Live Test".into()),
                initial_map: Some("BoxStation".into()),
                initial_round_id: Some(7),
                initial_run_level: 0,
                max_players: 64,
                tick_rate: 20,
                icon_size: (32, 32),
                default_view: (7, 7),
                dmf_source: None,
                verb_catalog: WorldVerbCatalog::default(),
                declared_resources: Vec::new(),
                rsc_cache: rsc_cache.clone(),
                web_icons: empty_web_icons(),
            },
            net_tx,
            next_conn,
        )
        .unwrap();

        // Attempting to update status with DM's `world.name` MUST NOT overwrite `--server-name`!
        handle.update_status(Ss14LiveStatus {
            name: "/tg/ Station 13",
            players: 3,
            map: Some("MetaStation"),
            round_id: Some(42),
            run_level: 1,
        });

        let fetch_json = |addr: SocketAddr, path: &str| -> Json {
            use std::io::{Read, Write};
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes())
                .unwrap();
            let mut resp = String::new();
            stream.read_to_string(&mut resp).unwrap();
            let (_, body) = resp.split_once("\r\n\r\n").expect("HTTP body");
            serde_json::from_str(body).unwrap()
        };

        let status = fetch_json(handle.local_addr(), "/status");
        assert_eq!(status["name"], "TianGuan13 SS14 Live Test");
        assert_eq!(status["players"], 3);
        assert_eq!(status["map"], "MetaStation");
        assert_eq!(status["round_id"], 42);
        assert_eq!(status["run_level"], 1);
        assert_eq!(status["tags"], json!(["lang:zh-Hans", "rp:med"]));
        let start_ts = status["round_start_time"].as_str().expect("round_start_time set on InRound");
        assert!(start_ts.ends_with('Z') && start_ts.contains('T'), "ISO-8601 UTC: {start_ts}");

        let info = fetch_json(handle.local_addr(), "/info");
        assert_eq!(info["desc"], "TianGuan13 Live Test Server");
        handle.shutdown();

        // Without explicit `--server-name`, `update_status` falls back to DM's `world.name`.
        let (net_tx2, _net_rx2) = channel();
        let mut handle2 = spawn(
            Ss14RuntimeConfig {
                bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
                cli: Ss14CliConfig {
                    port: 0,
                    client_pack: pack,
                    auth_mode: AuthMode::Optional,
                    ckey_policy: Ss14CkeyPolicy::Namespace,
                    auth_server_url: DEFAULT_AUTH_URL.to_string(),
                    hub_urls: Vec::new(),
                    public_address: None,
                    data_dir: Some(dir.path().join("ss14_data2")),
                    preload_rsc: false,
                    tags: Vec::new(),
                    desc: String::new(),
                },
                dme_dir: dir.path().to_path_buf(),
                rsc_root: dir.path().to_path_buf(),
                server_name: "Initial World".into(),
                explicit_server_name: None,
                initial_map: None,
                initial_round_id: None,
                initial_run_level: 1,
                max_players: 32,
                tick_rate: 20,
                icon_size: (32, 32),
                default_view: (7, 7),
                dmf_source: None,
                verb_catalog: WorldVerbCatalog::default(),
                declared_resources: Vec::new(),
                rsc_cache,
                web_icons: empty_web_icons(),
            },
            net_tx2,
            Arc::new(AtomicU64::new(1)),
        )
        .unwrap();
        handle2.update_status(Ss14LiveStatus {
            name: "Dynamic World Name",
            players: 1,
            map: None,
            round_id: None,
            run_level: 1,
        });
        let status2 = fetch_json(handle2.local_addr(), "/status");
        assert_eq!(status2["name"], "Dynamic World Name");
        assert_eq!(format_unix_secs_iso8601(0), "1970-01-01T00:00:00Z");
        handle2.shutdown();
    }

    #[test]
    fn resolve_icon_resource_handles_diag_world_dmi_paths_prefixes_and_apply_view() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("floors.dmi"), b"PNG-FLOORS-DMI").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        // Preload floors.dmi via static scan, then add human.dmi & Icons/MixedCase.dmi after scan for dynamic resolve
        cfg.static_resources = scan_static_resources(dir.path(), &["floors.dmi".into()]);
        assert_eq!(cfg.static_resources.len(), 1);
        assert_eq!(cfg.static_resources[0].0, 1);

        std::fs::write(dir.path().join("human.dmi"), b"PNG-HUMAN-DMI").unwrap();
        std::fs::create_dir_all(dir.path().join("Icons")).unwrap();
        std::fs::write(dir.path().join("Icons/MixedCase.dmi"), b"PNG-MIXED-DMI").unwrap();

        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "DiagTester", schema);

        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let floors_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "floors.dmi")
                .expect("floors.dmi resolves");
        assert_eq!(floors_id, 1);
        assert_eq!(
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "/floors.dmi"),
            Some(floors_id)
        );
        assert_eq!(
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "./floors.dmi"),
            Some(floors_id)
        );
        assert_eq!(
            resolve_icon_resource(
                &mut server,
                &rsc_ctx,
                &mut missing,
                &mut dyn_cache,
                "/rsc/./floors.dmi?v=1",
            ),
            Some(floors_id)
        );

        let human_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "./human.dmi")
                .expect("human.dmi resolves dynamically");
        assert!(human_id > 0 && human_id != floors_id);
        assert_eq!(
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "human.dmi"),
            Some(human_id)
        );

        let mixed_id = resolve_icon_resource(
            &mut server,
            &rsc_ctx,
            &mut missing,
            &mut dyn_cache,
            "/Icons/MixedCase.dmi",
        )
        .expect("mixed-case path resolves on Linux");
        assert!(mixed_id > 0 && mixed_id != floors_id && mixed_id != human_id);

        // Verify apply_view_message assigns BOTH non-zero icon IDs and EyeComponent on Eye (3)
        let (_tx, rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, rx, (32, 32), (15, 15)));
        let diag_view = json!({
            "t": "view",
            "cx": 8,
            "cy": 8,
            "cz": 1,
            "rx": 7,
            "ry": 7,
            "tl": 0.5,
            "eyeId": 42,
            "sightFlags": 0,
            "atoms": [
                [10, 8, 8, 0, "Station Floor", {"i": "floors.dmi", "s": "floor"}],
                [42, 8, 8, 1, "Tester", {"i": "human.dmi", "s": "human_m"}]
            ],
            "screen": []
        });
        apply_view_message(
            peer_id,
            &diag_view,
            false,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert_eq!(server.flush_all_states().unwrap(), 1);

        let id_state = schema.require_msg_id("MsgState").unwrap();
        let mut saw_eye_comp = false;
        let mut saw_turf_app_id = None;
        let mut saw_eye_app_id = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !saw_eye_comp {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_state) {
                    let st = MsgState::decode(&raw, schema, &dict).unwrap();
                    for ent in st.state.entity_states.unwrap_or_default() {
                        for ch in ent.component_changes.unwrap_or_default() {
                            match ch.state {
                                Some(ComponentState::MapGrid(grid)) => {
                                    for (origin, chunk) in grid.full_grid_data {
                                        if origin == (0, 0) {
                                            // (8, 8) -> 8 * 16 + 8 = 136
                                            let t = chunk.tile_data.as_ref().unwrap()[136];
                                            saw_turf_app_id = Some(t.type_id as u32);
                                        }
                                    }
                                }
                                Some(ComponentState::Eye(eye)) if ent.net_entity == 3 => {
                                    assert_eq!(
                                        eye,
                                        dmrun_ss14::robust::EyeComponentState::opendream_default()
                                    );
                                    saw_eye_comp = true;
                                }
                                Some(ComponentState::DmiSprite(sp)) if ent.net_entity == 3 => {
                                    saw_eye_app_id = sp.appearance_id;
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        assert!(saw_eye_comp, "Eye (3) must carry EyeComponentState");
        let turf_app = server
            .appearances()
            .get(saw_turf_app_id.expect("turf appearance ID"))
            .unwrap();
        assert_eq!(turf_app.icon, Some(floors_id));
        assert_eq!(turf_app.icon_state.as_deref(), Some("floor"));

        let eye_app = server
            .appearances()
            .get(saw_eye_app_id.expect("eye appearance ID"))
            .unwrap();
        assert_eq!(eye_app.icon, Some(human_id));
        assert_eq!(eye_app.icon_state.as_deref(), Some("human_m"));

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn e2e_keydown_keyup_east_movement_and_step_xy_local_position() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("sprites.dmi"), b"PNG-SYNTHETIC-SPRITES-DMI").unwrap();

        let dme = dir.path().join("move_and_step_e2e.dme");
        std::fs::write(
            &dme,
            r#"
world
    maxx = 10
    maxy = 10
    maxz = 1
    turf = /turf/floor
    mob = /mob/runner

/turf/floor
    name = "Station Floor"
    icon = 'sprites.dmi'
    icon_state = "floor"

/client
    var/events_log = ""
    verb/KeyDown(_key as text, mousepos_x as num, mousepos_y as num, sizex as num, sizey as num)
        set name = "KeyDown"
        set hidden = TRUE
        set instant = TRUE
        events_log += "down:[_key]:[mousepos_x],[mousepos_y],[sizex],[sizey];"
    verb/KeyUp(_key as text, mousepos_x as num, mousepos_y as num, sizex as num, sizey as num)
        set name = "KeyUp"
        set hidden = TRUE
        set instant = TRUE
        events_log += "up:[_key]:[mousepos_x],[mousepos_y],[sizex],[sizey];"

/mob/runner
    name = "Runner"
    icon = 'sprites.dmi'
    icon_state = "runner"
    Login()
        ..()
        loc = locate(5, 5, 1)
"#,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();

        let catalog = extract_world_verbs(&vm);
        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.initial_verbs = catalog.initial_verbs.clone();
        cfg.static_resources = scan_static_resources(dir.path(), &["sprites.dmi".into()]);

        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let mut account_store = Ss14AccountStore::open(&dir.path().join("ss14_data")).unwrap();
        let mut sessions = HashMap::new();
        let (net_tx, net_rx) = channel();
        let next_conn = Arc::new(AtomicU64::new(1));

        // 1. Connect real UDP client and route Ss14ClientEvent::Joined through handle_ss14_client_event
        let mut client = SimClient::connect_with_server(&mut server, 3001);
        let mut events = Vec::new();
        client.send_reliable(
            &MsgLoginStart {
                user_name: "MoveTester".into(),
                can_auth: false,
                need_pub_key: false,
                encrypt: false,
            }
            .encode(),
        );
        let login_ok =
            MsgLoginSuccess::decode(&client.recv_with_server(&mut server, &mut events), true)
                .unwrap();
        assert_eq!(login_ok.user_name, "guest@MoveTester");
        let dict = client.complete_post_login_bootstrap_with_server(&mut server, schema, &mut events);

        let mut peer_id = None;
        for ev in events.drain(..) {
            if let Ss14ClientEvent::Joined { peer_id: p, .. } = &ev {
                peer_id = Some(*p);
            }
            handle_ss14_client_event(
                ev,
                &mut server,
                &mut account_store,
                &mut sessions,
                &catalog,
                &net_tx,
                &next_conn,
                (32, 32),
                (15, 15),
            );
        }
        let peer_id = peer_id.expect("peer joined event routed");

        let dm_client = match net_rx.try_recv().expect("NetEvent::Connect") {
            NetEvent::Connect { login, out, .. } => vm.connect(&login, out),
            _ => panic!("expected NetEvent::Connect"),
        };
        vm.tick();
        let mob = vm.client_mob(dm_client).expect("mob spawned");
        assert_eq!(vm.coords(mob), Some((5, 5, 1)));

        // 2. Send real ExecuteVerbEvent wire packets for `KeyDown "D" 0 0 0 0`,
        //    `KeyUp "D" 0 0 0 0`, and `.east`, routing every Ss14ClientEvent through
        //    `handle_ss14_client_event` -> `NetEvent::Input` -> DM world!
        let keydown_id = server
            .verbs()
            .iter()
            .position(|v| v.name.as_deref() == Some("KeyDown"))
            .expect("KeyDown registered") as i32;
        let keyup_id = server
            .verbs()
            .iter()
            .position(|v| v.name.as_deref() == Some("KeyUp"))
            .expect("KeyUp registered") as i32;
        let east_id = server
            .verbs()
            .iter()
            .position(|v| v.name.as_deref() == Some(".east"))
            .expect(".east registered") as i32;

        let kd_ev = ExecuteVerbEvent {
            arguments: vec![
                VerbArgValue::String("\"D\"".into()),
                VerbArgValue::Float(0.0),
                VerbArgValue::Float(0.0),
                VerbArgValue::Float(0.0),
                VerbArgValue::Float(0.0),
            ],
            src: ClientObjectReference::CLIENT,
            verb_id: keydown_id,
        };
        let ku_ev = ExecuteVerbEvent {
            arguments: vec![
                VerbArgValue::String("\"D\"".into()),
                VerbArgValue::Float(0.0),
                VerbArgValue::Float(0.0),
                VerbArgValue::Float(0.0),
                VerbArgValue::Float(0.0),
            ],
            src: ClientObjectReference::CLIENT,
            verb_id: keyup_id,
        };
        let east_ev = ExecuteVerbEvent {
            arguments: Vec::new(),
            src: ClientObjectReference::CLIENT,
            verb_id: east_id,
        };

        client.send_reliable(
            &MsgEntity::system_message(1, 1, kd_ev.encode_payload(schema, &dict))
                .encode(schema)
                .unwrap(),
        );
        client.send_reliable(
            &MsgEntity::system_message(1, 2, ku_ev.encode_payload(schema, &dict))
                .encode(schema)
                .unwrap(),
        );
        client.send_reliable(
            &MsgEntity::system_message(1, 3, east_ev.encode_payload(schema, &dict))
                .encode(schema)
                .unwrap(),
        );

        let mut verb_events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while verb_events.len() < 3 && Instant::now() < deadline {
            for ev in server.poll() {
                if matches!(ev, Ss14ClientEvent::ExecuteVerb { .. }) {
                    verb_events.push(ev);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(verb_events.len(), 3, "expected KeyDown, KeyUp, and .east ExecuteVerb events");

        for ev in verb_events {
            handle_ss14_client_event(
                ev,
                &mut server,
                &mut account_store,
                &mut sessions,
                &catalog,
                &net_tx,
                &next_conn,
                (32, 32),
                (15, 15),
            );
        }

        let mut inputs = Vec::new();
        while let Ok(ev) = net_rx.try_recv() {
            if let NetEvent::Input { text, .. } = ev {
                inputs.push(text);
            }
        }
        assert_eq!(inputs.len(), 3, "expected 3 NetEvent::Input messages: {inputs:?}");
        for text in &inputs {
            vm.handle_input(dm_client, text);
        }
        vm.tick();

        match vm
            .get_var(&crate::value::Value::Ref(dm_client), "events_log")
            .unwrap()
        {
            crate::value::Value::Text(t) => {
                assert_eq!(t.flat().as_ref(), "down:D:0,0,0,0;up:D:0,0,0,0;");
            }
            other => panic!("expected Text for events_log, got {other:?}"),
        }
        assert_eq!(
            vm.coords(mob),
            Some((6, 5, 1)),
            "mob must step east from (5, 5, 1) to (6, 5, 1) via .east"
        );

        // 3. Verify `apply_view_message` maps `step_x`/`step_y` (`"step": [12, -8]`) into
        //    `TransformComponent.LocalPosition` (`[x + 12/32, y - 8/32]`) WITHOUT
        //    double-applying `step_x`/`step_y` into `DreamAppearance.pixel_offset`!
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let view_with_step = json!({
            "t": "view",
            "cx": 6,
            "cy": 5,
            "cz": 1,
            "rx": 7,
            "ry": 7,
            "tl": 0.5,
            "eyeId": 42,
            "sightFlags": 0,
            "atoms": [
                [10, 6, 5, 0, "Station Floor", {"i": "sprites.dmi", "s": "floor"}],
                // Eye mob at (6, 5): pixel_x=0, pixel_y=0, step_x=12, step_y=-8
                // DMRun emits x = pixel_x + step_x = 12, y = pixel_y + step_y = -8
                [42, 6, 5, 1, "Runner", {"i": "sprites.dmi", "s": "runner", "step": [12, -8], "x": 12, "y": -8}],
                // Movable atom at (7, 5): pixel_x=3, pixel_y=-2, pixel_w=1, pixel_z=-2, step_x=12, step_y=-8
                // DMRun emits x = 3 + 12 = 15, y = -2 + (-8) = -10 -> expected pixel_offset = (4, -4)
                [200, 7, 5, 1, "Sliding Crate", {"i": "sprites.dmi", "s": "crate", "step": [12, -8], "x": 15, "y": -10, "w": 1, "z": -2}]
            ],
            "screen": []
        });
        apply_view_message(
            peer_id,
            &view_with_step,
            false,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert_eq!(server.flush_all_states().unwrap(), 1);

        let id_state = schema.require_msg_id("MsgState").unwrap();
        let mut eye_local_pos: Option<[f32; 2]> = None;
        let mut eye_app_id: Option<u32> = None;
        let mut crate_local_pos: Option<[f32; 2]> = None;
        let mut crate_app_id: Option<u32> = None;

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && (eye_local_pos.is_none()
                || eye_app_id.is_none()
                || crate_local_pos.is_none()
                || crate_app_id.is_none())
        {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_state) {
                    let st = MsgState::decode(&raw, schema, &dict).unwrap();
                    for ent in st.state.entity_states.unwrap_or_default() {
                        let changes = ent.component_changes.unwrap_or_default();
                        let is_crate = changes.iter().any(|ch| {
                            matches!(
                                &ch.state,
                                Some(ComponentState::MetaData(m))
                                    if m.name.as_deref() == Some("Sliding Crate")
                            )
                        });
                        for ch in &changes {
                            match &ch.state {
                                Some(ComponentState::Transform(tf)) => {
                                    if ent.net_entity == 3 {
                                        eye_local_pos = Some(tf.local_position);
                                    } else if is_crate {
                                        crate_local_pos = Some(tf.local_position);
                                    }
                                }
                                Some(ComponentState::TransformDelta(tf)) => {
                                    if let Some(pos) = tf.local_position {
                                        if ent.net_entity == 3 {
                                            eye_local_pos = Some(pos);
                                        } else if is_crate {
                                            crate_local_pos = Some(pos);
                                        }
                                    }
                                }
                                Some(ComponentState::DmiSprite(sp)) => {
                                    if ent.net_entity == 3 {
                                        eye_app_id = sp.appearance_id;
                                    } else if is_crate {
                                        crate_app_id = sp.appearance_id;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        let expected_eye_pos = [6.0 + 12.0 / 32.0, 5.0 - 8.0 / 32.0];
        let actual_eye_pos = eye_local_pos.expect("Eye TransformComponent.LocalPosition");
        assert!(
            (actual_eye_pos[0] - expected_eye_pos[0]).abs() < 1e-5
                && (actual_eye_pos[1] - expected_eye_pos[1]).abs() < 1e-5,
            "expected eye LocalPosition {expected_eye_pos:?}, got {actual_eye_pos:?}"
        );
        let eye_app = server
            .appearances()
            .get(eye_app_id.expect("Eye appearance ID"))
            .unwrap();
        assert_eq!(
            eye_app.pixel_offset,
            (0, 0),
            "step_x/step_y must NOT be double-applied into Eye DreamAppearance.pixel_offset"
        );

        let expected_crate_pos = [7.0 + 12.0 / 32.0, 5.0 - 8.0 / 32.0];
        let actual_crate_pos = crate_local_pos.expect("Crate TransformComponent.LocalPosition");
        assert!(
            (actual_crate_pos[0] - expected_crate_pos[0]).abs() < 1e-5
                && (actual_crate_pos[1] - expected_crate_pos[1]).abs() < 1e-5,
            "expected crate LocalPosition {expected_crate_pos:?}, got {actual_crate_pos:?}"
        );
        let crate_app = server
            .appearances()
            .get(crate_app_id.expect("Crate appearance ID"))
            .unwrap();
        assert_eq!(
            crate_app.pixel_offset,
            (4, -4),
            "step_x/step_y must NOT be double-applied into Crate DreamAppearance.pixel_offset"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn e2e_x25519_xchacha20_encrypted_handshake_required_auth_and_optional_info() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);

        let fetch_info_json = |addr: SocketAddr| -> Json {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .write_all(b"GET /info HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .unwrap();
            let mut resp = String::new();
            stream.read_to_string(&mut resp).unwrap();
            let (_, body) = resp.split_once("\r\n\r\n").expect("HTTP response body");
            serde_json::from_str(body).unwrap()
        };

        // 1. Spawn a loopback mock SS14 auth server for hasJoined verification
        let expected_uid = Uuid::parse_str("22345678-9abc-4def-8123-456789abcdef").unwrap();
        let auth_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let auth_addr = auth_listener.local_addr().unwrap();
        let auth_srv = Arc::new(tiny_http::Server::from_listener(auth_listener, None).unwrap());
        let (auth_url_tx, auth_url_rx) = channel();
        let auth_srv_clone = Arc::clone(&auth_srv);
        let auth_handle = thread::spawn(move || {
            if let Ok(req) = auth_srv_clone.recv() {
                let _ = auth_url_tx.send(req.url().to_string());
                let body = format!(
                    r#"{{
                        "isValid": true,
                        "userData": {{
                            "userName": "EncryptedCaptain",
                            "userId": "{expected_uid}",
                            "patronTier": "Robust"
                        }},
                        "connectionData": {{
                            "hwids": ["hwid-e2e-ss14"],
                            "trust": 0.99
                        }}
                    }}"#
                );
                let resp = tiny_http::Response::from_string(body)
                    .with_status_code(tiny_http::StatusCode(200))
                    .with_header(
                        tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap(),
                    );
                let _ = req.respond(resp);
            }
        });

        // 2. AuthMode::Required server: rejects guest login, accepts X25519 + XChaCha20-Poly1305 auth
        let mut req_cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        req_cfg.auth_mode = AuthMode::Required;
        req_cfg.auth_server_url = format!("http://{auth_addr}/");
        let mut server = Ss14Server::start(req_cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let expected_pub_key = server.keypair().public_key_bytes();
        let expected_pub_key_b64 = server.keypair().public_key_b64();

        let req_info = fetch_info_json(server.local_addr());
        assert_eq!(req_info["auth"]["mode"], "Required");
        assert_eq!(req_info["auth"]["public_key"], expected_pub_key_b64);

        // 2a. Unauthenticated guest login MUST be rejected cleanly
        let mut guest = SimClient::connect_with_server(&mut server, 4001);
        guest.send_reliable(
            &MsgLoginStart {
                user_name: "BlockedGuest".into(),
                can_auth: false,
                need_pub_key: false,
                encrypt: false,
            }
            .encode(),
        );
        let reject_reason = guest.expect_disconnect_with_server(&mut server);
        assert!(
            reject_reason.to_ascii_lowercase().contains("authentication"),
            "AuthMode::Required must reject guest with auth reason, got: {reject_reason:?}"
        );
        assert_eq!(server.in_game_peer_count(), 0);

        // 2b. Full X25519 sealed key exchange + XChaCha20-Poly1305 encrypted handshake & GameState
        let mut client = SimClient::connect_with_server(&mut server, 4002);
        let mut events = Vec::new();
        client.send_reliable(
            &MsgLoginStart {
                user_name: "EncryptedCaptain".into(),
                can_auth: true,
                need_pub_key: true,
                encrypt: true,
            }
            .encode(),
        );

        let enc_req_raw = client.recv_with_server(&mut server, &mut events);
        assert_eq!(enc_req_raw[0], 0x00, "MsgEncryptionRequest must start with 0x00");
        let enc_req = MsgEncryptionRequest::decode(&enc_req_raw).unwrap();
        assert_eq!(enc_req.verify_token.len(), 4);
        assert_eq!(enc_req.public_key.as_slice(), &expected_pub_key);

        let shared_secret = [0x5Au8; 32];
        let mut plaintext = Vec::with_capacity(36);
        plaintext.extend_from_slice(&shared_secret);
        plaintext.extend_from_slice(&enc_req.verify_token);
        let sealed = seal_to_public_key(&expected_pub_key, &plaintext).unwrap();

        client.send_reliable(
            &MsgEncryptionResponse {
                user_id: expected_uid,
                sealed_data: sealed,
                legacy_hwid: Vec::new(),
            }
            .encode(),
        );
        client.enable_encryption(&shared_secret);

        let expected_hash = auth_hash_b64url(&shared_secret, &expected_pub_key);
        let login_ok_raw = client.recv_with_server(&mut server, &mut events);
        let login_ok = MsgLoginSuccess::decode(&login_ok_raw, false).unwrap();
        assert_eq!(login_ok.user_name, "EncryptedCaptain");
        assert_eq!(login_ok.user_id, expected_uid);
        assert_eq!(login_ok.patron_tier.as_deref(), Some("Robust"));
        assert_eq!(login_ok.login_type, LoginType::LoggedIn);

        let auth_req_url = auth_url_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(
            auth_req_url.contains(&format!("hash={expected_hash}"))
                && auth_req_url.contains(&format!("userId={expected_uid}")),
            "unexpected mock auth URL: {auth_req_url}"
        );

        let dict =
            client.complete_post_login_bootstrap_with_server(&mut server, schema, &mut events);

        let mut account_store = Ss14AccountStore::open(&dir.path().join("ss14_auth_data")).unwrap();
        let mut sessions = HashMap::new();
        let (net_tx, net_rx) = channel();
        let next_conn = Arc::new(AtomicU64::new(1));
        let mut peer_id = None;
        let catalog = WorldVerbCatalog::default();
        for ev in events.drain(..) {
            if let Ss14ClientEvent::Joined {
                peer_id: p,
                ref username,
                user_id,
                auth_verified,
                ref hwids,
                ..
            } = ev
            {
                assert_eq!(username, "EncryptedCaptain");
                assert_eq!(user_id, expected_uid);
                assert!(auth_verified);
                assert_eq!(hwids, &vec!["hwid-e2e-ss14".to_string()]);
                peer_id = Some(p);
            }
            handle_ss14_client_event(
                ev,
                &mut server,
                &mut account_store,
                &mut sessions,
                &catalog,
                &net_tx,
                &next_conn,
                (32, 32),
                (15, 15),
            );
        }
        let peer_id = peer_id.expect("authenticated Joined event emitted");
        assert_eq!(server.in_game_peer_count(), 1);

        match net_rx.try_recv().expect("NetEvent::Connect") {
            NetEvent::Connect { login, .. } => {
                assert_eq!(login.key, "EncryptedCaptain@ss14");
                assert_eq!(crate::world::ckey(&login.key), "encryptedcaptain@ss14");
                assert_eq!(login.cid.len(), 10);
                assert!(login.cid.bytes().all(|b| b.is_ascii_digit()));
            }
            _ => panic!("expected NetEvent::Connect"),
        }

        // Flush GameState over encrypted XChaCha20-Poly1305 channel and verify client decodes it
        server
            .scene_mut(peer_id)
            .unwrap()
            .update_eye([4.0, 4.0], 0, DreamMobSightComponentState::default());
        assert_eq!(server.flush_all_states().unwrap(), 1);
        let enc_state_raw = client.recv_with_server(&mut server, &mut events);
        let enc_state = MsgState::decode(&enc_state_raw, schema, &dict).unwrap();
        assert_eq!(enc_state.state.from_sequence, 0);

        client.disconnect();
        server.shutdown();
        auth_handle.join().unwrap();

        // 3. AuthMode::Optional serves `/info` with `"mode": "Optional"` and non-empty base64 `public_key`
        let mut opt_cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        opt_cfg.auth_mode = AuthMode::Optional;
        let opt_server = Ss14Server::start(opt_cfg).unwrap();
        let opt_info = fetch_info_json(opt_server.local_addr());
        assert_eq!(opt_info["auth"]["mode"], "Optional");
        let opt_pub_b64 = opt_info["auth"]["public_key"]
            .as_str()
            .expect("auth.public_key string");
        assert!(!opt_pub_b64.is_empty(), "auth.public_key must be non-empty");
        assert_eq!(opt_pub_b64, opt_server.keypair().public_key_b64());
        assert_eq!(opt_pub_b64.len(), 44, "base64-encoded 32-byte X25519 key is 44 chars");
        assert!(
            opt_pub_b64
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')),
            "auth.public_key must be valid base64: {opt_pub_b64:?}"
        );
        opt_server.shutdown();
    }

    #[test]
    fn bench_steady_state_view_delta_reuses_cached_appearances() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("sprites.dmi"), b"PNG-BENCH-DMI").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["sprites.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, client, _dict) = connect_test_peer(&mut server, "BenchTester", schema);

        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut initial_atoms = Vec::with_capacity(500);
        let mut atom_order = Vec::with_capacity(500);
        let mut next_id = 1u32;
        for ty in 1..=16 {
            for tx in 1..=16 {
                let id = next_id;
                next_id += 1;
                atom_order.push(id);
                initial_atoms.push(json!([
                    id, tx, ty, 0, "Floor",
                    {"i": "sprites.dmi", "s": "floor", "l": 2.0}
                ]));
            }
        }
        let eye_dm_id = next_id;
        for m in 0..244 {
            let id = next_id;
            next_id += 1;
            let mx = 1 + (m % 16);
            let my = 1 + ((m / 16) % 16);
            atom_order.push(id);
            initial_atoms.push(json!([
                id, mx, my, 1, format!("Atom {m}"),
                {"i": "sprites.dmi", "s": "mob", "d": 2, "l": 4.0}
            ]));
        }

        let mut initial_screen = Vec::with_capacity(30);
        let mut screen_order = Vec::with_capacity(30);
        // Screen object 0 uses a cross-anchor viewport range so we also verify resize without re-convert.
        screen_order.push(5000u32);
        initial_screen.push(json!([
            5000, "WEST,SOUTH to EAST,NORTH", "Backdrop",
            {"i": "sprites.dmi", "s": "bg", "p": -10.0}
        ]));
        for s in 1..30u32 {
            let sid = 5000 + s;
            screen_order.push(sid);
            initial_screen.push(json!([
                sid, format!("WEST+{},SOUTH", s % 15), format!("HudBtn {s}"),
                {"i": "sprites.dmi", "s": "btn", "p": 20.0}
            ]));
        }

        let full_view = json!({
            "t": "view",
            "cx": 8,
            "cy": 8,
            "cz": 1,
            "rx": 7,
            "ry": 7,
            "tl": 0.5,
            "eyeId": eye_dm_id,
            "sightFlags": 0,
            "atoms": initial_atoms,
            "screen": initial_screen,
        });

        reset_convert_appearance_calls();
        apply_view_message(
            peer_id,
            &full_view,
            false,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        let initial_calls = get_convert_appearance_calls();
        // With SharedAppearanceCache: 256 identical "Floor" turfs convert ONCE + 244 uniquely-named movables + 30 uniquely-named screen objects = 275!
        assert_eq!(
            initial_calls, 275,
            "initial full view reuses shared turf appearance across 256 identical Floor turfs"
        );
        assert!(server.flush_peer_state(peer_id).unwrap());

        // Steady-state benchmark: 60 view_delta ticks where 15 movable atoms move/change per tick.
        reset_convert_appearance_calls();
        let start = Instant::now();
        for tick in 0..60u32 {
            let mut changed_atoms = Vec::with_capacity(15);
            for k in 0..15u32 {
                let dm_id = eye_dm_id + 1 + ((tick * 15 + k) % 240);
                let nx = 1 + ((tick + k) % 16) as i32;
                let ny = 1 + ((tick + k * 2) % 16) as i32;
                let dir = match (tick + k) % 4 {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => 8,
                };
                changed_atoms.push(json!([
                    dm_id, nx, ny, 1, format!("Atom {}", dm_id - eye_dm_id),
                    {"i": "sprites.dmi", "s": "mob", "d": dir, "l": 4.0, "step": [(tick % 8) as i32, 0], "x": (tick % 8) as i32}
                ]));
            }
            // Resize viewport on tick 30 to verify cross-anchor screen object refreshes without re-converting!
            let rx = if tick >= 30 { 9 } else { 7 };
            let delta = json!({
                "t": "view_delta",
                "cx": 8,
                "cy": 8,
                "cz": 1,
                "rx": rx,
                "ry": 7,
                "tl": 0.5,
                "eyeId": eye_dm_id,
                "sightFlags": 0,
                "atoms": changed_atoms,
                "atom_order": atom_order,
                "screen": [],
                "screen_order": screen_order,
            });
            apply_view_message(
                peer_id,
                &delta,
                true,
                &mut server,
                &mut sessions,
                &rsc_ctx,
                &catalog,
                &mut missing,
                &mut dyn_cache,
                &mut shared_app_cache,
            );
            assert!(server.flush_peer_state(peer_id).unwrap());
        }
        let elapsed = start.elapsed();
        let delta_calls = get_convert_appearance_calls();
        assert!(
            delta_calls <= 60 * 15 && delta_calls > 0,
            "steady-state 60 delta ticks x 15 changed atoms must perform <= 900 conversions (was 31,800), got {delta_calls}"
        );
        assert!(delta_calls < 1000, "delta conversions must stay < 1000, got {delta_calls}");
        assert_eq!(sessions[&peer_id].atoms.len(), 500);
        assert_eq!(sessions[&peer_id].screen.len(), 30);
        assert_eq!(sessions[&peer_id].last_view, (19, 15));
        eprintln!(
            "[bench] 60 delta ticks (500 atoms + 30 screen, 15 mutations/tick): {} convert_appearance_json calls in {:.2} ms",
            delta_calls,
            elapsed.as_secs_f64() * 1000.0
        );

        // Disconnect & sweep: EVERY appearance refcount must drop to 0 (leaving only pinned id = 0)!
        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        let swept = server.sweep_unused_appearances().unwrap();
        assert!(swept > 0, "expected interned appearances to be swept on disconnect");
        assert_eq!(
            server.appearances().len(),
            1,
            "zero appearance refcount leak after disconnect (only pinned id=0 should remain)"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn dynamic_icon_and_sound_resolution_handles_cache_web_icons_gags_without_poisoning_missing() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("static_mob.dmi"), b"PNG-STATIC-MOB").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["static_mob.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();

        let rsc_cache = empty_rsc_cache();
        let mut web_icons_map = crate::fast::HashMap::default();
        web_icons_map.insert("[0xc000001]".to_string(), "static_mob.dmi".to_string());
        let web_icons = Arc::new(web_icons_map);
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();

        // 1. `web_icons` bare reference and `/cache/<scope>/<ref>` both reuse static_mob.dmi's ID!
        let static_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "static_mob.dmi")
                .expect("static_mob.dmi");
        assert_eq!(
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "[0xc000001]"),
            Some(static_id)
        );
        assert_eq!(
            resolve_icon_resource(
                &mut server,
                &rsc_ctx,
                &mut missing,
                &mut dyn_cache,
                "/cache/s1/[0xc000001]",
            ),
            Some(static_id)
        );

        // 2. Dynamic `/cache/<scope>/<key>` icon missing on tick 1 must NOT poison `missing`,
        //    and MUST resolve once populated in `rsc_cache`!
        let cache_icon_url = "/cache/s1/gags_suit%20red.dmi";
        assert_eq!(
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, cache_icon_url),
            None
        );
        assert!(
            !missing.contains("cache/s1/gags_suit%20red.dmi"),
            "dynamic /cache/ path must not poison missing set"
        );
        {
            let mut guard = rsc_cache.lock().unwrap();
            guard.entry("s1".to_string()).or_default().insert(
                "gags_suit red.dmi".to_string(),
                CachedFile::from(Arc::<[u8]>::from(&b"PNG-GAGS-SUIT"[..])),
            );
        }
        let gags_cache_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, cache_icon_url)
                .expect("dynamic rsc_cache icon resolves after population");
        assert_eq!(
            server.resources().get_bytes(gags_cache_id as u32).as_deref(),
            Some(&b"PNG-GAGS-SUIT"[..])
        );

        // 3. Late-generated `data/dmrun-rsc/...` and `tmp/...` GAGS icons on disk do not poison `missing`.
        let late_dmi_rel = "data/dmrun-rsc/icon-late1234.dmi";
        assert_eq!(
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, late_dmi_rel),
            None
        );
        assert!(!missing.contains(late_dmi_rel));
        std::fs::create_dir_all(dir.path().join("data/dmrun-rsc")).unwrap();
        std::fs::write(dir.path().join(late_dmi_rel), b"PNG-RUNTIME-ICON").unwrap();
        let late_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, late_dmi_rel)
                .expect("late runtime icon resolves once written");
        assert_eq!(
            server.resources().get_bytes(late_id as u32).as_deref(),
            Some(&b"PNG-RUNTIME-ICON"[..])
        );

        // 4. Dynamic `/cache/...` sounds resolve via rsc_cache with magic-byte format sniffing.
        let cache_ogg_url = "/cache/s1/tts_alert.ogg";
        let cache_wav_noext_url = "/cache/s1/voice_clip";
        assert_eq!(
            resolve_sound_resource(&mut server, &rsc_ctx, &mut missing, cache_ogg_url),
            None
        );
        assert_eq!(
            resolve_sound_resource(&mut server, &rsc_ctx, &mut missing, cache_wav_noext_url),
            None
        );
        {
            let mut guard = rsc_cache.lock().unwrap();
            let scope = guard.entry("s1".to_string()).or_default();
            scope.insert(
                "tts_alert.ogg".to_string(),
                CachedFile::from(Arc::<[u8]>::from(&b"OggS-DYNAMIC-TTS"[..])),
            );
            scope.insert(
                "voice_clip".to_string(),
                CachedFile::from(Arc::<[u8]>::from(&b"RIFF\x24\x00\x00\x00WAVEfmt "[..])),
            );
        }
        let (ogg_id, ogg_fmt) =
            resolve_sound_resource(&mut server, &rsc_ctx, &mut missing, cache_ogg_url)
                .expect("dynamic ogg resolves from rsc_cache");
        assert_eq!(ogg_fmt, SoundFormat::Ogg);
        assert!(ogg_id > 0);
        let (wav_id, wav_fmt) =
            resolve_sound_resource(&mut server, &rsc_ctx, &mut missing, cache_wav_noext_url)
                .expect("extensionless dynamic wav resolves via magic bytes");
        assert_eq!(wav_fmt, SoundFormat::Wav);
        assert!(wav_id > 0 && wav_id != ogg_id);

        server.shutdown();
    }

    #[test]
    fn byond_animate_emits_chained_animation_events_without_retriggering_or_leaking_refcounts() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("sprites.dmi"), b"PNG-ANIM-DMI").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["sprites.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "AnimTester", schema);

        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();

        // View with 3 animated objects:
        // - Turf (id=10): infinite looping alpha pulse -> turf_id: Some(turf_app_id)
        // - Movable (id=20): 2-step chained animation (hold alpha=255 for 3ds, then fade to 0 + pixel_x=16 over 5ds with Cubic easing=3 and delay=2 via s-wt)
        // - Screen (id=30): 1-step transform spin animation
        let anim_view = json!({
            "t": "view",
            "cx": 5,
            "cy": 5,
            "cz": 1,
            "rx": 7,
            "ry": 7,
            "tl": 0.5,
            "wt": 100.0,
            "eyeId": 0,
            "sightFlags": 0,
            "atoms": [
                [10, 5, 5, 0, "Pulse Floor", {
                    "i": "sprites.dmi", "s": "floor", "a": 128,
                    "an": [{"l": -1, "s": 100.0, "st": [{"t": 4, "v": [["a", 255, 128]]}]}]
                }],
                [20, 5, 6, 1, "Runechat", {
                    "i": "sprites.dmi", "s": "text", "a": 0, "x": 16,
                    "an": [{
                        "l": 1,
                        "s": 102.0,
                        "st": [
                            {"t": 3, "v": [["a", 255, 255], ["x", 0, 0]]},
                            {"t": 5, "e": 3, "v": [["a", 255, 0], ["x", 0, 16]]}
                        ]
                    }]
                }]
            ],
            "screen": [
                [30, "CENTER,CENTER", "HudSpin", {
                    "i": "sprites.dmi", "s": "spinner", "tr": [0, 1, 0, -1, 0, 0],
                    "an": [{"l": 2, "s": 100.0, "st": [{"t": 10, "v": [["tr", [1, 0, 0, 0, 1, 0], [0, 1, 0, -1, 0, 0]]]}]}]
                }]
            ]
        });

        apply_view_message(
            peer_id,
            &anim_view,
            false,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert_eq!(sessions[&peer_id].pending_animations.len(), 4);
        assert!(server.flush_peer_state(peer_id).unwrap());
        let sent_anims = flush_peer_animations(peer_id, &mut server, &mut sessions);
        assert_eq!(sent_anims, 4);

        let id_entity = schema.require_msg_id("MsgEntity").unwrap();
        let mut received: Vec<AnimationEvent> = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && received.len() < 4 {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_entity) {
                    let ent = MsgEntity::decode(&raw, schema).unwrap();
                    let mut r = NetSerReader::new(&ent.payload, &dict);
                    if r.read_polymorphic_type_id().unwrap() == Some(schema.core.animation_event) {
                        received.push(AnimationEvent::decode_body(&mut r).unwrap());
                    }
                }
            }
        }
        assert_eq!(received.len(), 4, "client must receive all 4 AnimationEvents");

        // Turf animation
        let turf_ev = received[0];
        assert_eq!(turf_ev.entity, 0);
        assert!(turf_ev.turf_id.is_some());
        assert_eq!(turf_ev.loop_count, -1);
        assert_eq!(turf_ev.duration_ticks_100ns, 4_000_000);
        assert_eq!(
            server.appearances().get(turf_ev.target_appearance_id).unwrap().alpha,
            128
        );

        // Movable 2-step chained animation (BYOND l=1 -> OpenDream loop_count=0 = play once)
        let step0 = received[1];
        let step1 = received[2];
        assert_ne!(step0.entity, 0);
        assert_eq!(step0.entity, step1.entity);
        assert_eq!(step0.loop_count, 0);
        assert!(!step0.chain_anim);
        assert!(step1.chain_anim);
        assert_eq!(step0.delay, 2);
        assert_eq!(step1.delay, 0);
        assert_eq!(step0.duration_ticks_100ns, 3_000_000);
        assert_eq!(step1.duration_ticks_100ns, 5_000_000);
        assert_eq!(step1.easing, 3);
        let step0_app = server.appearances().get(step0.target_appearance_id).unwrap();
        let step1_app = server.appearances().get(step1.target_appearance_id).unwrap();
        assert_eq!(step0_app.alpha, 255);
        assert_eq!(step0_app.pixel_offset, (0, 0));
        assert_eq!(step1_app.alpha, 0);
        assert_eq!(step1_app.pixel_offset, (16, 0));

        // Screen object animation (BYOND l=2 -> OpenDream loop_count=1 = play twice)
        let scr_ev = received[3];
        assert_ne!(scr_ev.entity, 0);
        assert_eq!(scr_ev.turf_id, None);
        assert_eq!(scr_ev.loop_count, 1);
        assert_eq!(scr_ev.duration_ticks_100ns, 10_000_000);
        assert_eq!(
            server.appearances().get(scr_ev.target_appearance_id).unwrap().transform,
            [0.0, -1.0, 1.0, 0.0, 0.0, 0.0]
        );

        // Subsequent delta tick where movable moves to (6, 6) with the SAME `"an"` must NOT re-trigger AnimationEvent!
        let same_anim_delta = json!({
            "t": "view_delta",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "wt": 101.0, "eyeId": 0,
            "atoms": [
                [20, 6, 6, 1, "Runechat", {
                    "i": "sprites.dmi", "s": "text", "a": 0, "x": 16,
                    "an": [{
                        "l": 1,
                        "s": 102.0,
                        "st": [
                            {"t": 3, "v": [["a", 255, 255], ["x", 0, 0]]},
                            {"t": 5, "e": 3, "v": [["a", 255, 0], ["x", 0, 16]]}
                        ]
                    }]
                }]
            ],
            "atom_order": [10, 20],
            "screen": [],
            "screen_order": [30]
        });
        apply_view_message(
            peer_id,
            &same_anim_delta,
            true,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert!(
            sessions[&peer_id].pending_animations.is_empty(),
            "unchanged animation signature must not re-emit AnimationEvent"
        );

        // A new icon_state 2 of 5 ds into the second step sends the rest of the fade from where it is
        let mut changed_mid_anim = same_anim_delta.clone();
        changed_mid_anim["wt"] = json!(107.0);
        changed_mid_anim["atoms"][0][5]["s"] = json!("text2");
        apply_view_message(
            peer_id,
            &changed_mid_anim,
            true,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        let session = &sessions[&peer_id];
        assert_eq!(session.pending_animations.len(), 1);
        let rest = session.pending_animations[0];
        assert_eq!((rest.delay, rest.duration_ticks_100ns), (0, 3_000_000));
        let end = server.appearances().get(rest.target_appearance_id).unwrap();
        assert_eq!((end.alpha, end.pixel_offset), (0, (16, 0)));
        let now = server.appearances().get(session.atoms[&20].cached.app_id).unwrap();
        assert_eq!((now.alpha, now.pixel_offset), (153, (6, 0)));
        assert_eq!(now.icon_state.as_deref(), Some("text2"));
        flush_peer_animations(peer_id, &mut server, &mut sessions);

        // The same row again keeps what was sent
        changed_mid_anim["wt"] = json!(108.0);
        let sent_app = sessions[&peer_id].atoms[&20].cached.app_id;
        apply_view_message(
            peer_id,
            &changed_mid_anim,
            true,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert!(sessions[&peer_id].pending_animations.is_empty());
        assert_eq!(sessions[&peer_id].atoms[&20].cached.app_id, sent_app);

        // When animation ends & session disconnects, ALL animation target appearance refcounts must drop to 0!
        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(
            server.appearances().len(),
            1,
            "zero leaked animation target appearances after disconnect"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn spatial_audio_attenuation_stop_all_and_sound_update() {
        // 1. Unit check BYOND inverse-distance spatial falloff
        assert_eq!(compute_spatial_sound_volume(100.0, 0.0, 0.0, 0.0, 1.0, 0), 100.0);
        assert_eq!(compute_spatial_sound_volume(100.0, 1.0, 0.0, 0.0, 1.0, 0), 100.0);
        assert!((compute_spatial_sound_volume(100.0, 4.0, 0.0, 0.0, 2.0, 0) - 50.0).abs() < 1e-4);
        assert!((compute_spatial_sound_volume(100.0, 6.0, 8.0, 0.0, 1.0, 0) - 10.0).abs() < 1e-4);
        assert_eq!(
            compute_spatial_sound_volume(100.0, 0.0, 0.0, 0.0, 1.0, byond_sound_status::MUTE),
            0.0
        );
        assert_eq!(
            compute_spatial_sound_volume(100.0, 0.0, 0.0, 0.0, 1.0, byond_sound_status::PAUSED),
            0.0
        );

        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("shot.ogg"), b"OggS-GUNSHOT").unwrap();
        std::fs::write(dir.path().join("ambience.ogg"), b"OggS-AMBIENCE").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources =
            scan_static_resources(dir.path(), &["shot.ogg".into(), "ambience.ogg".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, _dict) = connect_test_peer(&mut server, "AudioTester", schema);

        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();

        // Play distant gunshot at distance 4 with falloff 1 -> volume 25 -> OpenDream calibrated sqrt(25*100) = 50
        handle_dmrun_json(
            peer_id,
            &json!({"t": "sound", "file": "shot.ogg", "channel": 1, "volume": 100.0, "x": 4.0, "y": 0.0, "z": 0.0, "falloff": 1.0}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        // Play ambience on channel 2
        handle_dmrun_json(
            peer_id,
            &json!({"t": "sound", "file": "ambience.ogg", "channel": 2, "volume": 80.0, "repeat": 1}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        // SOUND_UPDATE | SOUND_MUTE on channel 1 -> silences channel 1
        handle_dmrun_json(
            peer_id,
            &json!({"t": "sound", "file": "", "channel": 1, "status": byond_sound_status::UPDATE | byond_sound_status::MUTE}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        // Stop-all (channel 0, empty file) -> stops tracked channels 1..=1024 WITHOUT emitting channel 0!
        handle_dmrun_json(
            peer_id,
            &json!({"t": "sound", "file": "", "channel": 0}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        assert!(sessions[&peer_id].active_sound_channels.is_empty());
        // Calling stop-all again with no tracked channels must emit ZERO stop packets.
        handle_dmrun_json(
            peer_id,
            &json!({"t": "sound", "file": "", "channel": 0}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );

        // `soundquery` (DMRun's actual JSON tag) must register a pending prompt!
        handle_dmrun_json(
            peer_id,
            &json!({"t": "soundquery", "id": 77}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        assert_eq!(sessions[&peer_id].pending_prompts.len(), 1);

        let id_sound = schema.require_msg_id("MsgSound").unwrap();
        let id_sound_query = schema.require_msg_id("MsgSoundQuery").unwrap();
        let mut sounds: Vec<MsgSound> = Vec::new();
        let mut saw_query = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && (sounds.len() < 5 || !saw_query) {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                match raw.first().copied() {
                    Some(id) if id == id_sound => {
                        sounds.push(MsgSound::decode(&raw, schema).unwrap());
                    }
                    Some(id) if id == id_sound_query => {
                        saw_query = true;
                    }
                    _ => {}
                }
            }
        }
        assert!(saw_query, "soundquery must emit MsgSoundQuery");
        assert_eq!(sounds.len(), 5, "expected play1, play2, mute1, stop1, stop2 (never stop0)");
        assert_eq!(sounds[0].sound_data.channel, 1);
        assert_eq!(sounds[0].sound_data.volume, 50, "attenuated 25% BYOND vol -> calibrated 50");
        assert_eq!(sounds[1].sound_data.channel, 2);
        assert_eq!(sounds[2].sound_data.channel, 1);
        assert_eq!(sounds[2].sound_data.volume, 0, "SOUND_UPDATE | SOUND_MUTE sets volume 0");
        let stopped_channels: HashSet<u16> = sounds[3..]
            .iter()
            .filter(|s| s.resource.is_none())
            .map(|s| s.sound_data.channel)
            .collect();
        assert_eq!(stopped_channels, HashSet::from([1, 2]));
        assert!(
            sounds
                .iter()
                .all(|s| !(s.resource.is_none() && s.sound_data.channel == 0)),
            "stop-all must never emit channel=0 stop (crashes unpatched OpenDreamClient)"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn interactive_ux_cursor_mouse_events_and_context_verbs() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("crosshair.dmi"), b"PNG-CROSSHAIR").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["crosshair.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, _dict) = connect_test_peer(&mut server, "UxTester", schema);

        let (net_tx, net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(9, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let mut missing = HashSet::new();

        // Build verb catalog with a right-click context verb ("Pull Object" -> DM proc "pull_obj").
        let mut catalog = WorldVerbCatalog::default();
        let pull_info = VerbInfo {
            accessibility: VerbAccessibility::View,
            arguments: Vec::new(),
            category: Some("Object".into()),
            hidden_attribute: false,
            invisibility: 0,
            name: Some("Pull Object".into()),
            range: 1,
            show_in_popup_attribute: true,
        };
        catalog.by_key.insert("pull-obj".into(), pull_info.clone());
        catalog.by_key.insert("pull-object".into(), pull_info);
        catalog.proc_by_key.insert("pull-obj".into(), "pull_obj".into());
        catalog.proc_by_key.insert("pull-object".into(), "pull_obj".into());

        // 1. Custom cursor via `"map_cursor"` -> MsgUpdateClientInfo.cursor_resource, preserved across popup_mode!
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();
        handle_dmrun_json(
            peer_id,
            &json!({"t": "map_cursor", "cursor": "crosshair.dmi"}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        let cursor_res = sessions[&peer_id].cursor_resource;
        assert!(cursor_res > 0, "map_cursor must resolve crosshair.dmi resource ID");
        assert_eq!(server.peer(peer_id).unwrap().client_info().cursor_resource, cursor_res);

        handle_dmrun_json(
            peer_id,
            &json!({"t": "popup_mode", "enabled": false}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        assert_eq!(
            server.peer(peer_id).unwrap().client_info().cursor_resource,
            cursor_res,
            "popup_mode update must preserve cursor_resource"
        );
        assert!(!server.peer(peer_id).unwrap().client_info().show_popup_menus);

        // 2. Mouse events, mouse_drop_zone, and per-atom context verbs
        let mut held = Vec::new();
        let hud_app = convert_appearance_json(
            &mut server, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut held, None,
            "HudSlot", &json!({"s": "slot"}), 0.0, (32, 32), true, false, None, 0,
        );
        assert_eq!(hud_app.enabled_mouse_events, atom_mouse_events::HOVER);

        let plain_turf = convert_appearance_json(
            &mut server, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut held, None,
            "Floor", &json!({"s": "floor"}), 0.0, (32, 32), false, false, None, 0,
        );
        assert_eq!(plain_turf.enabled_mouse_events, atom_mouse_events::HOVER);

        let transparent_fx = convert_appearance_json(
            &mut server, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut held, None,
            "Glow", &json!({"s": "glow", "m": 0}), 0.0, (32, 32), false, false, None, 0,
        );
        assert_eq!(transparent_fx.enabled_mouse_events, 0);

        let interactive_crate = convert_appearance_json(
            &mut server, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut held, None,
            "Crate", &json!({"s": "crate", "dp": 1, "dz": 1, "verbs": ["pull_obj"]}), 0.0, (32, 32), false, false, None, 0,
        );
        assert_eq!(interactive_crate.mouse_drag_pointer, 1);
        assert!(interactive_crate.mouse_drop_zone);
        assert_eq!(interactive_crate.enabled_mouse_events, atom_mouse_events::HOVER);
        assert_eq!(interactive_crate.verbs.len(), 1);
        let pull_vid = interactive_crate.verbs[0];
        assert_eq!(server.verb_name(pull_vid), Some("Pull Object"));

        // 3. Inbound ExecuteVerb targeting an Entity dispatches `invoke_obj_verb` with DM proc name!
        let crate_net = sessions
            .get_mut(&peer_id)
            .unwrap()
            .alloc_net_entity(SceneEntityKey::Atom(555), 555);
        let mut account_store = Ss14AccountStore::open(&dir.path().join("ss14_ux")).unwrap();
        let next_conn = Arc::new(AtomicU64::new(10));
        handle_ss14_client_event(
            Ss14ClientEvent::ExecuteVerb {
                peer_id,
                event: ExecuteVerbEvent {
                    arguments: Vec::new(),
                    src: ClientObjectReference::entity(crate_net),
                    verb_id: pull_vid,
                },
                verb_name: Some("Pull Object".into()),
            },
            &mut server,
            &mut account_store,
            &mut sessions,
            &catalog,
            &net_tx,
            &next_conn,
            (32, 32),
            (15, 15),
        );
        let NetEvent::Input { conn, text } = net_rx.try_recv().expect("invoke_obj_verb NetEvent") else {
            panic!("expected NetEvent::Input");
        };
        assert_eq!(conn, 9);
        let parsed: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed, json!({"t": "invoke_obj_verb", "id": 555, "proc": "pull_obj"}));

        let _ = client.recv_timeout(Duration::from_millis(25));
        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn winset_dmf_allowlist_filters_phantom_theme_targets_and_allows_dynamic_windows() {
        let dmf = r#"
macro "default"
    elem "macro_w"
        name = "W"
        command = ".north"

window "mainwindow"
    elem "mainwindow"
        type = MAIN
    elem "mainvsplit"
        type = CHILD

window "mapwindow"
    elem "mapwindow"
        type = MAIN
    elem "map"
        type = MAP

window "infowindow"
    elem "infowindow"
        type = MAIN
    elem "info_child"
        type = CHILD

window "dialog"
    elem "dialog"
        type = MAIN
    elem "body"
        type = BROWSER
"#;
        let dmf_controls = extract_dmf_controls(Some(dmf)).expect("parsed DMF controls");
        let mut skipped = HashSet::new();
        let mut dynamic = HashSet::new();

        // 1. Phantom TG theme targets not in DMF skin are cleanly dropped.
        assert_eq!(
            sanitize_winset_with_allowlist(
                "info",
                "background-color=#202020",
                Some(&mut skipped),
                Some(&dmf_controls),
                Some(&mut dynamic),
            ),
            None
        );
        assert_eq!(
            sanitize_winset_with_allowlist(
                "",
                "info.background-color=#111;emotes.text-color=#fff;chat.background-color=#222;character.background-color=#333",
                Some(&mut skipped),
                Some(&dmf_controls),
                Some(&mut dynamic),
            ),
            None
        );

        // 2. Mixed global winset drops phantom targets while keeping valid DMF controls & rewrites!
        assert_eq!(
            sanitize_winset_with_allowlist(
                "",
                "chat.background-color=#111;info.info_child.left=statwindow;mapwindow.map.zoom=1",
                Some(&mut skipped),
                Some(&dmf_controls),
                Some(&mut dynamic),
            ),
            Some(("".into(), "infowindow.info_child.left=statwindow;mapwindow.map.zoom=1".into()))
        );

        // 3. Dynamic browse() window & winclone() window + children are allowed!
        dynamic.insert("tgui_panel".into());
        assert_eq!(
            sanitize_winset_with_allowlist(
                "tgui_panel.browser",
                "is-visible=true",
                Some(&mut skipped),
                Some(&dmf_controls),
                Some(&mut dynamic),
            ),
            Some(("tgui_panel.browser".into(), "is-visible=true".into()))
        );
        dynamic.insert("dialog_clone".into());
        dynamic.insert("dialog_clone.body".into());
        assert_eq!(
            sanitize_winset_with_allowlist(
                "dialog_clone.body",
                "background-color=#000",
                Some(&mut skipped),
                Some(&dmf_controls),
                Some(&mut dynamic),
            ),
            Some(("dialog_clone.body".into(), "background-color=#000".into()))
        );

        // 4. Dynamic macro creation (`parent=default`) and its subsequent teardown pass cleanly!
        assert_eq!(
            sanitize_winset_with_allowlist(
                "custom_bind_1",
                "parent=default;name=Q;command=KeyDown Q",
                Some(&mut skipped),
                Some(&dmf_controls),
                Some(&mut dynamic),
            ),
            Some(("custom_bind_1".into(), "parent=default;name=Q;command=KeyDown Q".into()))
        );
        assert_eq!(
            sanitize_winset_with_allowlist(
                "",
                "default.custom_bind_1.parent=null",
                Some(&mut skipped),
                Some(&dmf_controls),
                Some(&mut dynamic),
            ),
            Some(("".into(), "default.custom_bind_1.parent=null".into()))
        );
    }

    #[test]
    fn particles_json_parses_generators_gradient_bounds_textures_and_cleans_refcounts() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("sparks.dmi"), b"PNG-SPARKS").unwrap();
        std::fs::write(dir.path().join("mob.dmi"), b"PNG-MOB").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources =
            scan_static_resources(dir.path(), &["sparks.dmi".into(), "mob.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "ParticlesTester", schema);

        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();

        let sparks_particles = json!({
            "id": 9001,
            "width": 64,
            "height": 48,
            "count": 40,
            "spawning": 3.5,
            "bound1": [-20.0, -10.0, -5.0],
            "bound2": [20.0, 10.0, 5.0],
            "gravity": [0.0, -1.5, 0.0],
            "gradient": {"stops": [0.0, "#ff0000", 1.0, "#00ff0080"], "space": 3.0},
            "transform": [2.0, 0.0, 1.0, 0.0, 3.0, -1.0],
            "icon": "sparks.dmi",
            "icon_state": {"choices": [["spark1", 2.0], ["spark2", 1.0]]},
            "lifespan": {"gen": "num", "a": 5.0, "b": 15.0, "rand": 0},
            "fadein": 2.0,
            "fade": {"gen": "num", "a": 3.0, "b": 6.0, "rand": 2},
            "position": {"gen": "circle", "a": 0.0, "b": 8.0, "rand": 1},
            "velocity": {"op": "*", "x": 2.0, "of": {"gen": "box", "a": [-1.0, 1.0], "b": [1.0, 3.0], "rand": 0}},
            "friction": 0.15,
            "scale": [0.5, 1.5],
            "grow": [-0.05, -0.05],
            "rotation": {"gen": "num", "a": 0.0, "b": 360.0, "rand": 0},
            "spin": 12.0,
            "drift": {"gen": "sphere", "a": 0.0, "b": 0.5, "rand": 3}
        });
        let eye_particles = json!({
            "id": 9002,
            "width": 32,
            "height": 32,
            "count": 12,
            "spawning": 1.0,
            "gradient": ["#00aaff", "loop"],
            "transform": [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.01, 4.0, -2.0, 0.0, 1.0],
            "lifespan": 10.0,
            "velocity": {"gen": "vector", "a": [0.0, 1.0, 0.0], "b": [0.0, 2.0, 0.5], "rand": 1}
        });

        let full_view = json!({
            "t": "view",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5,
            "eyeId": 100,
            "atoms": [
                [10, 5, 5, 0, "Floor", {"i": "mob.dmi", "s": "floor"}],
                [100, 5, 5, 1, "Player", {"i": "mob.dmi", "s": "human", "particles": eye_particles}],
                [200, 6, 5, 1, "Welder", {"i": "mob.dmi", "s": "welder", "particles": sparks_particles}]
            ],
            "screen": []
        });

        reset_parse_particles_calls();
        apply_view_message(
            peer_id, &full_view, false, &mut server, &mut sessions, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert_eq!(get_parse_particles_calls(), 2, "initial view parses eye + movable particles once each");
        assert!(server.flush_peer_state(peer_id).unwrap());

        let welder_net = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::Atom(200)];
        let id_state = schema.require_msg_id("MsgState").unwrap();
        let mut saw_welder: Option<ParticleData> = None;
        let mut saw_eye: Option<ParticleData> = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && (saw_welder.is_none() || saw_eye.is_none()) {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_state) {
                    let st = MsgState::decode(&raw, schema, &dict).unwrap();
                    if let Some(ents) = st.state.entity_states {
                        for ent in ents {
                            if let Some(changes) = ent.component_changes {
                                for ch in changes {
                                    if let Some(ComponentState::DreamParticles(dp)) = ch.state {
                                        if ent.net_entity == welder_net {
                                            saw_welder = dp.data.map(|b| *b);
                                        } else if ent.net_entity == 3 {
                                            saw_eye = dp.data.map(|b| *b);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let wp = saw_welder.expect("welder DreamParticlesComponentState");
        assert_eq!((wp.width, wp.height, wp.count), (64, 48, 40));
        assert_eq!(wp.spawning, 3.5);
        assert_eq!(wp.bound1, [-20.0, -10.0, -5.0]);
        assert_eq!(wp.bound2, [20.0, 10.0, 5.0]);
        assert_eq!(wp.gravity, [0.0, -1.5, 0.0]);
        assert_eq!(wp.gradient.len(), 2);
        assert!((wp.gradient[0][0] - 1.0).abs() < 1e-4 && (wp.gradient[1][1] - 1.0).abs() < 1e-4);
        assert!((wp.gradient[1][3] - 128.0 / 255.0).abs() < 1e-3);
        assert_eq!(wp.transform, [2.0, 0.0, 0.0, 3.0, 1.0, -1.0]);
        assert_eq!(wp.texture_list.len(), 2, "both spark1 and spark2 texture appearances interned");
        let tex0 = server.appearances().get(wp.texture_list[0]).unwrap();
        let tex1 = server.appearances().get(wp.texture_list[1]).unwrap();
        assert_eq!(tex0.icon_state.as_deref(), Some("spark1"));
        assert_eq!(tex1.icon_state.as_deref(), Some("spark2"));
        assert_eq!(wp.lifespan, Some(GeneratorNum::new(5.0, 15.0, GeneratorDistribution::Uniform)));
        assert_eq!(wp.fade_in, Some(GeneratorNum::constant(2.0)));
        assert_eq!(wp.fade_out, Some(GeneratorNum::new(3.0, 6.0, GeneratorDistribution::Linear)));
        assert_eq!(
            wp.spawn_position,
            Some(ParticleVectorGenerator::circle(0.0, 8.0, GeneratorDistribution::Normal))
        );
        assert_eq!(
            wp.spawn_velocity,
            Some(ParticleVectorGenerator::box2([-2.0, 2.0], [2.0, 6.0], GeneratorDistribution::Uniform))
        );
        assert_eq!(wp.friction, Some(ParticleVectorGenerator::constant_num(0.15)));
        assert_eq!(wp.scale, Some(ParticleVectorGenerator::constant_vec2([0.5, 1.5])));
        assert_eq!(wp.growth, Some(ParticleVectorGenerator::constant_vec2([-0.05, -0.05])));
        assert_eq!(wp.rotation, Some(GeneratorNum::new(0.0, 360.0, GeneratorDistribution::Uniform)));
        assert_eq!(wp.spin, Some(GeneratorNum::constant(12.0)));
        assert_eq!(
            wp.drift,
            Some(ParticleVectorGenerator::sphere(0.0, 0.5, GeneratorDistribution::Square))
        );

        let ep = saw_eye.expect("eye DreamParticlesComponentState");
        assert_eq!(ep.count, 12);
        assert_eq!(ep.gradient.len(), 1);
        assert_eq!(ep.transform, [1.0, 0.0, 0.0, 1.0, 4.0, -2.0]);
        assert!(ep.scale.is_some(), "omitted scale must preserve non-null default scale=1");
        assert_eq!(
            ep.spawn_velocity,
            Some(ParticleVectorGenerator::vector3(
                [0.0, 1.0, 0.0],
                [0.0, 2.0, 0.5],
                GeneratorDistribution::Normal,
            ))
        );

        // Steady-state delta: moving the welder with UNCHANGED `"particles"` must reuse cached ParticleData (0 re-parses!).
        reset_parse_particles_calls();
        let move_delta = json!({
            "t": "view_delta",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5,
            "eyeId": 100,
            "atoms": [
                [200, 7, 5, 1, "Welder", {"i": "mob.dmi", "s": "welder", "particles": sparks_particles}]
            ],
            "atom_order": [10, 100, 200],
            "screen": [],
            "screen_order": []
        });
        apply_view_message(
            peer_id, &move_delta, true, &mut server, &mut sessions, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert_eq!(
            get_parse_particles_calls(),
            0,
            "unchanged particles_sig on moving atom must NOT re-parse particles"
        );
        assert!(server.flush_peer_state(peer_id).unwrap());

        // Clearing `"particles"` on the welder reconciles `net_components` (omitting `dream_particles`).
        let clear_delta = json!({
            "t": "view_delta",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5,
            "eyeId": 100,
            "atoms": [
                [200, 7, 5, 1, "Welder", {"i": "mob.dmi", "s": "welder"}]
            ],
            "atom_order": [10, 100, 200],
            "screen": [],
            "screen_order": []
        });
        apply_view_message(
            peer_id, &clear_delta, true, &mut server, &mut sessions, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert!(server.flush_peer_state(peer_id).unwrap());
        let mut saw_cleared = false;
        let deadline2 = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline2 && !saw_cleared {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_state) {
                    let st = MsgState::decode(&raw, schema, &dict).unwrap();
                    if let Some(ents) = st.state.entity_states {
                        for ent in ents {
                            if ent.net_entity == welder_net
                                && ent
                                    .net_components
                                    .as_ref()
                                    .is_some_and(|nc| !nc.contains(&schema.components.dream_particles))
                            {
                                saw_cleared = true;
                            }
                        }
                    }
                }
            }
        }
        assert!(
            saw_cleared,
            "removing particles must reconcile net_components without dream_particles"
        );

        // Disconnect & sweep: zero appearance refcount leaks (including particle texture IDs)!
        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(
            server.appearances().len(),
            1,
            "zero leaked appearance/particle-texture refcounts after disconnect"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn client_images_entity_and_turf_targets_override_and_refcount_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("hud.dmi"), b"PNG-HUD-IMG").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["hud.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "ImageTester", schema);

        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(2, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();

        // Notice image 301 (attached to movable 200) deliberately appears BEFORE movable 200 in `atoms`!
        // Image 302 targets Eye (100) with `ov: 1` (override_flag).
        // Image 303 targets Turf (50) at (6, 7) with FLOAT_PLANE (-32767) + loc_plane (-4.0) at index 11.
        let full_view = json!({
            "t": "view",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5,
            "eyeId": 100,
            "atoms": [
                [50, 6, 7, 0, "Deck", {"i": "hud.dmi", "s": "floor"}],
                [301, 5, 6, 1, "MedHud", {"i": "hud.dmi", "s": "health_full"}, 0.0, 200, 0.0, 0.0, 0],
                [302, 5, 5, 1, "Disguise", {"i": "hud.dmi", "s": "syndie", "ov": 1}, 0.0, 100, 0.0, 0.0, 1],
                [303, 6, 7, 1, "HoloSign", {"i": "hud.dmi", "s": "sign", "p": -32767.0}, 0.0, 50, 0.0, 0.0, 0, -4.0],
                [100, 5, 5, 1, "EyeMob", {"i": "hud.dmi", "s": "human"}],
                [200, 5, 6, 1, "Patient", {"i": "hud.dmi", "s": "human"}]
            ],
            "screen": []
        });

        apply_view_message(
            peer_id, &full_view, false, &mut server, &mut sessions, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert!(server.flush_peer_state(peer_id).unwrap());

        let patient_net = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::Atom(200)];
        let img301_net = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::ClientImage(301)];
        let img302_net = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::ClientImage(302)];
        let img303_net = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::ClientImage(303)];
        assert!(!sessions[&peer_id].entity_key_to_net.contains_key(&SceneEntityKey::Atom(301)));
        assert!(!sessions[&peer_id].entity_key_to_net.contains_key(&SceneEntityKey::Atom(302)));
        assert!(!sessions[&peer_id].entity_key_to_net.contains_key(&SceneEntityKey::Atom(303)));

        // Verify override_flag on image 302 and loc_plane resolution on image 303!
        let app302 = server
            .appearances()
            .get(sessions[&peer_id].atoms[&302].cached.app_id)
            .unwrap();
        assert!(app302.override_flag, "ov:1 client.image must set DreamAppearance.override_flag");
        let app303 = server
            .appearances()
            .get(sessions[&peer_id].atoms[&303].cached.app_id)
            .unwrap();
        assert_eq!(app303.plane, -4, "FLOAT_PLANE client.image must inherit arr[11] loc_plane");

        let id_entity = schema.require_msg_id("MsgEntity").unwrap();
        let mut adds: Vec<AddClientImageEvent> = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && adds.len() < 3 {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_entity) {
                    let ent = MsgEntity::decode(&raw, schema).unwrap();
                    let mut r = NetSerReader::new(&ent.payload, &dict);
                    if r.read_polymorphic_type_id().unwrap() == Some(schema.core.add_client_image_event)
                    {
                        adds.push(AddClientImageEvent::decode_body(&mut r).unwrap());
                    }
                }
            }
        }
        assert_eq!(adds.len(), 3, "must receive AddClientImageEvent for all 3 client.images");
        let find_add = |img_net: i32| adds.iter().find(|e| e.image_entity == img_net).copied().unwrap();
        assert_eq!(find_add(img301_net).attached_entity, patient_net);
        assert_eq!(find_add(img302_net).attached_entity, 3);
        let add303 = find_add(img303_net);
        assert_eq!(add303.attached_entity, 0);
        assert_eq!(add303.turf_coords, [6.0, 7.0, 1.0]);

        // Delta tick: evict patient (200) and image 303, while image 301 remains ->
        // 303 emits RemoveClientImageEvent, and 301 detaches from patient_net and transitions to
        // a standalone SceneAtom (because (5, 6) has no live non-empty turf in active_turfs)!
        let evict_delta = json!({
            "t": "view_delta",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5,
            "eyeId": 100,
            "atoms": [],
            "atom_order": [50, 100, 301, 302],
            "screen": [],
            "screen_order": []
        });
        apply_view_message(
            peer_id, &evict_delta, true, &mut server, &mut sessions, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert!(server.flush_peer_state(peer_id).unwrap());

        let mut removes: Vec<RemoveClientImageEvent> = Vec::new();
        let deadline2 = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline2 && removes.len() < 2 {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_entity) {
                    let ent = MsgEntity::decode(&raw, schema).unwrap();
                    let mut r = NetSerReader::new(&ent.payload, &dict);
                    if r.read_polymorphic_type_id().unwrap() == Some(schema.core.remove_client_image_event)
                    {
                        removes.push(RemoveClientImageEvent::decode_body(&mut r).unwrap());
                    }
                }
            }
        }
        assert!(
            removes.iter().any(|e| e.image_entity == img303_net && e.attached_entity == 0),
            "evicted turf client.image must emit RemoveClientImageEvent"
        );
        assert!(
            removes
                .iter()
                .any(|e| e.image_entity == img301_net && e.attached_entity == patient_net),
            "detached entity client.image must emit RemoveClientImageEvent for old entity"
        );
        let standalone301_net = sessions[&peer_id]
            .entity_key_to_net
            .get(&SceneEntityKey::StandaloneImage(301))
            .copied()
            .expect("surviving client.image with no live target entity or turf must spawn StandaloneImage");
        assert_eq!(
            sessions[&peer_id].net_entity_to_obj.get(&standalone301_net),
            Some(&200),
            "standalone image must map clicks to loc_id=200"
        );

        // Disconnect & sweep: zero appearance refcount leaks!
        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(
            server.appearances().len(),
            1,
            "zero leaked client.images appearance refcounts after disconnect"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn dynamic_resource_hot_update_and_shared_browse_rsc_dedup() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);

        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer1, mut client1, _dict1) = connect_test_peer(&mut server, "DynPeer1", schema);
        let (peer2, mut client2, _dict2) = connect_test_peer(&mut server, "DynPeer2", schema);

        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();
        let (net_tx, _net_rx) = channel();
        let mut sessions = HashMap::new();
        let (_tx1, rx1) = channel();
        let (_tx2, rx2) = channel();
        sessions.insert(peer1, ClientSession::new(1, rx1, (32, 32), (15, 15)));
        sessions.insert(peer2, ClientSession::new(2, rx2, (32, 32), (15, 15)));

        // 1. Dynamic `/cache/...` icon initial insert + unchanged re-resolve -> NO MsgNotifyResourceUpdate.
        let dyn_url = "/cache/s1/gags_hat.dmi";
        {
            let mut guard = rsc_cache.lock().unwrap();
            guard.entry("s1".to_string()).or_default().insert(
                "gags_hat.dmi".to_string(),
                CachedFile::from(Arc::<[u8]>::from(&b"PNG-GAGS-V1"[..])),
            );
        }
        let id_v1 =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, dyn_url)
                .unwrap();
        let id_v1_again =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, dyn_url)
                .unwrap();
        assert_eq!(id_v1, id_v1_again);
        assert_eq!(
            server.resources().get_bytes(id_v1 as u32).as_deref(),
            Some(&b"PNG-GAGS-V1"[..])
        );

        let id_notify = schema.require_msg_id("MsgNotifyResourceUpdate").unwrap();
        let _ = server.poll();
        while let Some(raw) = client1.recv_timeout(Duration::from_millis(30)) {
            assert_ne!(
                raw.first().copied(),
                Some(id_notify),
                "initial register & unchanged bytes must NOT emit MsgNotifyResourceUpdate"
            );
        }
        while let Some(raw) = client2.recv_timeout(Duration::from_millis(30)) {
            assert_ne!(raw.first().copied(), Some(id_notify));
        }

        // 2. Mutate `/cache/s1/gags_hat.dmi` bytes to V2 -> after TTL expiry, same res_id + MsgNotifyResourceUpdate broadcast!
        {
            let mut guard = rsc_cache.lock().unwrap();
            guard.entry("s1".to_string()).or_default().insert(
                "gags_hat.dmi".to_string(),
                CachedFile::from(Arc::<[u8]>::from(&b"PNG-GAGS-V2-UPDATED"[..])),
            );
        }
        dyn_cache.expire_all();
        let id_v2 =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, dyn_url)
                .unwrap();
        assert_eq!(id_v2, id_v1, "hot-updated dynamic resource must keep the same resource ID");
        assert_eq!(
            server.resources().get_bytes(id_v2 as u32).as_deref(),
            Some(&b"PNG-GAGS-V2-UPDATED"[..])
        );

        let mut got_notify1 = None;
        let mut got_notify2 = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && (got_notify1.is_none() || got_notify2.is_none()) {
            let _ = server.poll();
            if let Some(raw) = client1.recv_timeout(Duration::from_millis(20)) {
                if raw.first().copied() == Some(id_notify) {
                    got_notify1 = Some(MsgNotifyResourceUpdate::decode(&raw, schema).unwrap());
                }
            }
            if let Some(raw) = client2.recv_timeout(Duration::from_millis(20)) {
                if raw.first().copied() == Some(id_notify) {
                    got_notify2 = Some(MsgNotifyResourceUpdate::decode(&raw, schema).unwrap());
                }
            }
        }
        assert_eq!(got_notify1.map(|m| m.resource_id), Some(id_v1));
        assert_eq!(got_notify2.map(|m| m.resource_id), Some(id_v1));

        // 3. Shared `browse_rsc` dedup across multiple peers & hidden browse(display=0):
        //    identical TGUI bundle hashes ONCE and skips duplicate sends!
        reset_browse_hash_calls();
        let bundle_bytes = b"console.log('tgui bundle v1');";
        // Peer1 first send via WsPayload::Ss14BrowseResource -> hashes once, sends once.
        handle_dmrun_outbound_payload(
            peer1,
            WsPayload::Ss14BrowseResource {
                filename: "tgui.bundle.js".into(),
                data: Arc::from(&bundle_bytes[..]),
            },
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        // Peer1 duplicate send with a freshly allocated Arc<[u8]> -> 0 rehash, deduped!
        handle_dmrun_outbound_payload(
            peer1,
            WsPayload::Ss14BrowseResource {
                filename: "tgui.bundle.js".into(),
                data: Arc::from(&bundle_bytes[..]),
            },
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        // Peer2 send with identical bytes -> 0 rehash (reuses cached hash & Arc), sends once to Peer2!
        handle_dmrun_outbound_payload(
            peer2,
            WsPayload::Ss14BrowseResource {
                filename: "tgui.bundle.js".into(),
                data: Arc::from(&bundle_bytes[..]),
            },
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        // Peer1 hidden browse(display=0) with identical bytes -> 0 rehash, deduped!
        handle_dmrun_json(
            peer1,
            &json!({
                "t": "browse",
                "options": "file=tgui.bundle.js;display=0",
                "html": std::str::from_utf8(bundle_bytes).unwrap()
            }),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );

        assert_eq!(
            get_browse_hash_calls(),
            1,
            "identical browse_rsc bundle across peers & display=0 must hash BLAKE2b-256 exactly once"
        );
        let stats = server.perf_stats();
        assert_eq!(stats.browse_rsc_sent, 2, "sent once to peer1 and once to peer2");
        assert_eq!(stats.browse_rsc_deduped, 2, "deduped both duplicate sends to peer1");

        client1.disconnect();
        client2.disconnect();
        server.shutdown();
    }

    #[test]
    fn prompt_list_maps_index_to_choice_handles_cancel_oob_and_empty_choices() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);

        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, _dict) = connect_test_peer(&mut server, "PromptTester", schema);

        let (net_tx, net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(7, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();
        let mut account_store = Ss14AccountStore::open(&dir.path().join("ss14_prompt")).unwrap();
        let next_conn = Arc::new(AtomicU64::new(1));

        // 1. Empty choices list replies immediately with null WITHOUT sending MsgPromptList.
        handle_dmrun_json(
            peer_id,
            &json!({"t": "prompt", "id": 100, "kind": "list", "title": "Empty", "message": "None", "choices": []}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
            &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        assert!(sessions[&peer_id].pending_prompts.is_empty());
        let NetEvent::Input { conn, text } = net_rx.try_recv().expect("immediate empty-list reply") else {
            panic!("expected NetEvent::Input");
        };
        assert_eq!(conn, 7);
        assert_eq!(
            serde_json::from_str::<Json>(&text).unwrap(),
            json!({"t": "prompt_reply", "id": 100, "value": null})
        );

        // 2. Non-empty list sends MsgPromptList and maps 0-based PromptValue::Num(n) -> choices[n].
        for (dm_id, reply_val, expected) in [
            (101u64, PromptValue::Num(1.0), json!("Banana")),
            (102u64, PromptValue::Num(99.0), json!(null)),
            (103u64, PromptValue::Num(-1.0), json!(null)),
            (104u64, PromptValue::Null, json!(null)),
        ] {
            handle_dmrun_json(
                peer_id,
                &json!({
                    "t": "prompt",
                    "id": dm_id,
                    "kind": "list",
                    "title": "Fruit",
                    "message": "Pick one",
                    "choices": ["Apple", "Banana", "Cherry"]
                }),
                &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
                &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
            );
            let (&ss14_prompt_id, _) = sessions[&peer_id]
                .pending_prompts
                .iter()
                .next()
                .expect("pending list prompt");

            // On first prompt, verify wire MsgPromptList contents on the UDP client!
            if dm_id == 101 {
                let id_list = schema.require_msg_id("MsgPromptList").unwrap();
                let mut got_list = None;
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline && got_list.is_none() {
                    let _ = server.poll();
                    if let Some(raw) = client.recv_timeout(Duration::from_millis(20)) {
                        if raw.first().copied() == Some(id_list) {
                            got_list = Some(MsgPromptList::decode(&raw, schema).unwrap());
                        }
                    }
                }
                let pl = got_list.expect("client must receive MsgPromptList");
                assert_eq!(pl.prompt_id, ss14_prompt_id);
                assert_eq!(pl.values, vec!["Apple", "Banana", "Cherry"]);
            }

            handle_ss14_client_event(
                Ss14ClientEvent::PromptResponse {
                    peer_id,
                    prompt_id: ss14_prompt_id,
                    value: reply_val,
                },
                &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
                (32, 32), (15, 15),
            );
            let NetEvent::Input { text, .. } = net_rx.try_recv().expect("prompt_reply") else {
                panic!("expected NetEvent::Input");
            };
            assert_eq!(
                serde_json::from_str::<Json>(&text).unwrap(),
                json!({"t": "prompt_reply", "id": dm_id, "value": expected})
            );
        }

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn atom_mouse_events_constants_match_opendream_shared_bitflags() {
        assert_eq!(atom_mouse_events::DOWN, 1);
        assert_eq!(atom_mouse_events::UP, 2);
        assert_eq!(atom_mouse_events::DRAG, 4);
        assert_eq!(atom_mouse_events::ENTER, 8);
        assert_eq!(atom_mouse_events::EXIT, 16);
        assert_eq!(atom_mouse_events::MOVE, 32);
        assert_eq!(atom_mouse_events::WHEEL, 64);
        assert_eq!(atom_mouse_events::HOVER, 24);
        assert_eq!(
            atom_mouse_events::HOVER,
            atom_mouse_events::ENTER | atom_mouse_events::EXIT
        );
    }

    #[test]
    fn mouse_click_screen_loc_dblclick_drag_mouseup_and_stat_click_modifiers() {
        let loc = ScreenLocation {
            horizontal_anchor: HorizontalAnchor::West,
            vertical_anchor: VerticalAnchor::South,
            x: 7,
            y: 7,
            pixel_offset_x: 16,
            pixel_offset_y: 16,
            range: None,
            map_control: None,
        };
        assert_eq!(format_click_screen_loc(&loc), "8:16,8:16");

        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, client, _dict) = connect_test_peer(&mut server, "MouseTester", schema);

        let (net_tx, net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        let mut sess = ClientSession::new(3, ws_rx, (32, 32), (15, 15));
        let net_a = sess.alloc_net_entity(SceneEntityKey::Atom(100), 100);
        let net_b = sess.alloc_net_entity(SceneEntityKey::Atom(200), 200);
        sessions.insert(peer_id, sess);
        let mut account_store = Ss14AccountStore::open(&dir.path().join("ss14_mouse")).unwrap();
        let catalog = WorldVerbCatalog::default();
        let next_conn = Arc::new(AtomicU64::new(1));

        let click_params = ClickParams {
            alt: false,
            ctrl: false,
            icon_x: 16,
            icon_y: 16,
            middle: false,
            right: false,
            screen_loc: Some(loc.clone()),
            shift: false,
        };

        // 1. First click -> single regular click with "8:16,8:16" screen_loc
        handle_ss14_client_event(
            Ss14ClientEvent::AtomClicked {
                peer_id,
                event: AtomClickedEvent {
                    clicked_atom: ClientObjectReference::entity(net_a),
                    params: click_params.clone(),
                },
            },
            &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        let first: Json = match net_rx.try_recv().unwrap() {
            NetEvent::Input { text, .. } => serde_json::from_str(&text).unwrap(),
            _ => panic!("expected click"),
        };
        assert_eq!(first["t"], "click");
        assert_eq!(first["id"], 100);
        assert_eq!(first["sl"], "8:16,8:16");
        assert!(first.get("double").is_none());
        assert!(net_rx.try_recv().is_err());

        // 2. Second click on same atom within 250ms -> DblClick ("double": true) BEFORE regular click!
        handle_ss14_client_event(
            Ss14ClientEvent::AtomClicked {
                peer_id,
                event: AtomClickedEvent {
                    clicked_atom: ClientObjectReference::entity(net_a),
                    params: click_params.clone(),
                },
            },
            &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        let dbl: Json = match net_rx.try_recv().unwrap() {
            NetEvent::Input { text, .. } => serde_json::from_str(&text).unwrap(),
            _ => panic!("expected dblclick"),
        };
        let second_click: Json = match net_rx.try_recv().unwrap() {
            NetEvent::Input { text, .. } => serde_json::from_str(&text).unwrap(),
            _ => panic!("expected regular click after dblclick"),
        };
        assert_eq!(dbl["t"], "click");
        assert_eq!(dbl["double"], true);
        assert_eq!(dbl["sl"], "8:16,8:16");
        assert_eq!(second_click["t"], "click");
        assert!(second_click.get("double").is_none());

        // 3. Third rapid click must NOT synthesize another DblClick (last_click was consumed)
        handle_ss14_client_event(
            Ss14ClientEvent::AtomClicked {
                peer_id,
                event: AtomClickedEvent {
                    clicked_atom: ClientObjectReference::entity(net_a),
                    params: click_params.clone(),
                },
            },
            &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        let third: Json = match net_rx.try_recv().unwrap() {
            NetEvent::Input { text, .. } => serde_json::from_str(&text).unwrap(),
            _ => panic!("expected third click"),
        };
        assert!(third.get("double").is_none());
        assert!(net_rx.try_recv().is_err());

        // 4. AtomDragged emits mouse_down -> mouse_drop -> mouse_up (no vm.mouse_down leak!)
        handle_ss14_client_event(
            Ss14ClientEvent::AtomDragged {
                peer_id,
                event: dmrun_ss14::opendream::AtomDraggedEvent {
                    over_atom: Some(ClientObjectReference::entity(net_b)),
                    params: click_params.clone(),
                    src_atom: ClientObjectReference::entity(net_a),
                },
            },
            &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        let mut drag_msgs = Vec::new();
        while let Ok(NetEvent::Input { text, .. }) = net_rx.try_recv() {
            drag_msgs.push(serde_json::from_str::<Json>(&text).unwrap());
        }
        assert_eq!(drag_msgs.len(), 3, "expected mouse_down, mouse_drop, mouse_up: {drag_msgs:?}");
        assert_eq!(drag_msgs[0]["t"], "mouse_down");
        assert_eq!(drag_msgs[0]["id"], 100);
        assert_eq!(drag_msgs[0]["sl"], "8:16,8:16");
        assert_eq!(drag_msgs[1]["t"], "mouse_drop");
        assert_eq!(drag_msgs[1]["id"], 200);
        assert_eq!(drag_msgs[1]["sl"], "8:16,8:16");
        assert_eq!(drag_msgs[2]["t"], "mouse_up");
        assert_eq!(drag_msgs[2]["id"], 200);

        // 5. StatClicked forwards right/middle/shift/ctrl/alt modifiers
        handle_ss14_client_event(
            Ss14ClientEvent::StatClicked {
                peer_id,
                event: dmrun_ss14::opendream::StatClickedEvent {
                    atom_ref: "[0x64]".into(),
                    params: ClickParams {
                        alt: true,
                        ctrl: true,
                        icon_x: 1,
                        icon_y: 2,
                        middle: false,
                        right: true,
                        screen_loc: None,
                        shift: true,
                    },
                },
            },
            &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        let stat_msg: Json = match net_rx.try_recv().unwrap() {
            NetEvent::Input { text, .. } => serde_json::from_str(&text).unwrap(),
            _ => panic!("expected stat_click"),
        };
        assert_eq!(stat_msg["t"], "stat_click");
        assert_eq!(stat_msg["id"], 0x64);
        assert_eq!(stat_msg["button"], "right");
        assert_eq!(stat_msg["right"], true);
        assert_eq!(stat_msg["middle"], false);
        assert_eq!(stat_msg["shift"], true);
        assert_eq!(stat_msg["ctrl"], true);
        assert_eq!(stat_msg["alt"], true);

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn guest_ckey_isolation_prevents_impersonation_and_debounced_writer_flushes_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("ss14_accounts_iso");
        let admin_uid = Uuid::parse_str("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee").unwrap();
        let guest_uid = Uuid::parse_str("11111111-2222-4333-8444-555555555555").unwrap();

        {
            let mut store = Ss14AccountStore::open_with_options(
                &data_dir,
                AuthMode::Optional,
                Ss14CkeyPolicy::Raw,
                HashSet::new(),
            )
            .unwrap();
            let (admin_key, admin_ckey, _) = store.resolve_identity(admin_uid, "AdminBob", true);
            assert_eq!(admin_key, "AdminBob");
            assert_eq!(admin_ckey, "adminbob");

            // Unauthenticated guest claiming AdminBob (or guest@AdminBob) under Optional MUST be quarantined
            let (g_key, g_ckey, _) = store.resolve_identity(guest_uid, "AdminBob", false);
            assert_ne!(g_ckey, "adminbob", "guest must NEVER claim registered/admin ckey");
            assert!(g_key.starts_with("Guest "), "quarantined guest key: {g_key}");
            assert!(g_key.len() <= 24, "guest key must fit world::clean_key 24-char limit: {g_key}");
            assert_eq!(
                crate::world::clean_key(&g_key),
                g_key,
                "world::clean_key must preserve guest display key verbatim"
            );
            assert_eq!(crate::world::ckey(&g_key), g_ckey);

            // No double "guest" prefix when dmrun-ss14 prepends `guest@`
            let (g2_key, g2_ckey, _) = store.resolve_identity(guest_uid, "guest@AdminBob", false);
            assert_eq!(g2_key, g_key);
            assert_eq!(g2_ckey, g_ckey);
            // Store drops here WELL BEFORE 1s debounce — Drop must synchronously flush ss14_accounts.json!
        }

        // Reopen under AuthMode::Disabled: persisted AdminBob MUST still be protected from guest impersonation!
        let mut disabled_store = Ss14AccountStore::open_with_options(
            &data_dir,
            AuthMode::Disabled,
            Ss14CkeyPolicy::Raw,
            HashSet::new(),
        )
        .unwrap();
        let (impostor_key, impostor_ckey, _) =
            disabled_store.resolve_identity(guest_uid, "AdminBob", false);
        assert_ne!(
            impostor_ckey, "adminbob",
            "even under AuthMode::Disabled, guest must NEVER collide with persisted ckey_owners"
        );
        assert!(impostor_key.starts_with("Guest "));
        // Unregistered name under AuthMode::Disabled keeps clean dev ergonomics
        let (dev_key, dev_ckey, _) =
            disabled_store.resolve_identity(guest_uid, "LocalTester", false);
        assert_eq!(dev_key, "LocalTester");
        assert_eq!(dev_ckey, "localtester");

        // Verify handle_ss14_client_event(Joined) propagates auth_verified accurately to WsOut
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let mut sessions = HashMap::new();
        let (net_tx, net_rx) = channel();
        let next_conn = Arc::new(AtomicU64::new(1));
        let catalog = WorldVerbCatalog::default();

        handle_ss14_client_event(
            Ss14ClientEvent::Joined {
                peer_id: PeerId(10),
                username: "guest@AdminBob".into(),
                user_id: guest_uid,
                ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
                auth_verified: false,
                hwids: Vec::new(),
            },
            &mut server, &mut disabled_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        match net_rx.try_recv().unwrap() {
            NetEvent::Connect { login, out, .. } => {
                assert!(!out.auth_verified(), "guest WsOut must have auth_verified == false");
                assert_ne!(crate::world::ckey(&login.key), "adminbob");
            }
            _ => panic!("expected NetEvent::Connect"),
        }

        handle_ss14_client_event(
            Ss14ClientEvent::Joined {
                peer_id: PeerId(11),
                username: "AdminBob".into(),
                user_id: admin_uid,
                ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
                auth_verified: true,
                hwids: Vec::new(),
            },
            &mut server, &mut disabled_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        match net_rx.try_recv().unwrap() {
            NetEvent::Connect { login, out, .. } => {
                assert!(out.auth_verified(), "verified WsOut must have auth_verified == true");
                assert_eq!(login.key, "AdminBob");
            }
            _ => panic!("expected NetEvent::Connect"),
        }

        server.shutdown();
    }

    #[test]
    fn verb_object_ref_resolution_obj_verb_args_and_repeating_verb_src() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("sprites.dmi"), b"PNG-VERB-TEST").unwrap();

        let dme = dir.path().join("obj_verb_args.dme");
        std::fs::write(
            &dme,
            r#"
world
    maxx = 5
    maxy = 5
    maxz = 1
    turf = /turf/floor
    mob = /mob/tester

/turf/floor
    name = "Floor"
    icon = 'sprites.dmi'
    icon_state = "floor"

/obj/target_box
    name = "Power Cell"
    icon = 'sprites.dmi'
    icon_state = "cell"
    var/label = "first"

/obj/console
    name = "Main Console"
    icon = 'sprites.dmi'
    icon_state = "console"
    var/last_log = ""
    verb/configure(mode as text, obj/target_box/target as obj in view())
        set name = "Configure"
        set src in view(2)
        if(target)
            last_log = "[mode]:[target.name]:[target.label]"
        else
            last_log = "[mode]:null"

/mob/tester
    name = "Tester"
    icon = 'sprites.dmi'
    icon_state = "human"
    var/obj/console/con
    var/obj/target_box/box1
    var/obj/target_box/box2
    Login()
        ..()
        loc = locate(3, 3, 1)
        con = new /obj/console(locate(3, 3, 1))
        box1 = new /obj/target_box(locate(3, 3, 1))
        box2 = new /obj/target_box(locate(3, 3, 1))
        box2.label = "second"
"#,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();

        let catalog = extract_world_verbs(&vm);
        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.initial_verbs = catalog.initial_verbs.clone();
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, client, _dict) = connect_test_peer(&mut server, "VerbArgTester", schema);

        let (net_tx, net_rx) = channel();
        let (ws_tx, ws_rx) = channel();
        let dm_client = vm.connect(
            &Login {
                key: "VerbArgTester".into(),
                locale: "en".into(),
                token: String::new(),
                cid: "1234567890".into(),
                address: "127.0.0.1".into(),
                view_delta: true,
            },
            WsOut::from_ss14(ws_tx, true),
        );
        vm.tick();
        vm.send_views();
        let mob = vm.client_mob(dm_client).unwrap();
        let console_obj = match vm.get_var(&crate::value::Value::Ref(mob), "con").unwrap() {
            crate::value::Value::Ref(id) => id,
            other => panic!("expected console ref, got {other:?}"),
        };
        let box_obj = match vm.get_var(&crate::value::Value::Ref(mob), "box2").unwrap() {
            crate::value::Value::Ref(id) => id,
            other => panic!("expected box2 ref, got {other:?}"),
        };
        let console_id = console_obj.0;
        let box_id = box_obj.0;

        let mut sessions = HashMap::new();
        let mut sess = ClientSession::new(5, ws_rx, (32, 32), (15, 15));
        let console_net = sess.alloc_net_entity(SceneEntityKey::Atom(console_id), console_id);
        let box_net = sess.alloc_net_entity(SceneEntityKey::Atom(box_id), box_id);
        sessions.insert(peer_id, sess);
        let mut account_store = Ss14AccountStore::open(&dir.path().join("ss14_verb")).unwrap();
        let next_conn = Arc::new(AtomicU64::new(1));

        // 1. format_verb_arg resolves ObjectRef to DM "[0x{dm_id:x}]", NEVER raw SS14 NetEntity!
        assert_ne!(box_net as u32, box_id);
        assert_eq!(
            format_verb_arg(&sessions[&peer_id], &VerbArgValue::ObjectRef(ClientObjectReference::entity(box_net))),
            format!("[0x{box_id:x}]")
        );

        // 2. ExecuteVerb targeting non-Client console with [String, ObjectRef] forwards `"args"` into Vm::handle_input!
        let cfg_info = catalog
            .by_key
            .get("configure")
            .cloned()
            .expect("Configure verb extracted into catalog");
        let cfg_vid = server.register_verb(cfg_info).unwrap();
        handle_ss14_client_event(
            Ss14ClientEvent::ExecuteVerb {
                peer_id,
                event: ExecuteVerbEvent {
                    arguments: vec![
                        VerbArgValue::String("boost".into()),
                        VerbArgValue::ObjectRef(ClientObjectReference::entity(box_net)),
                    ],
                    src: ClientObjectReference::entity(console_net),
                    verb_id: cfg_vid,
                },
                verb_name: Some("Configure".into()),
            },
            &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        let NetEvent::Input { text, .. } = net_rx.try_recv().expect("invoke_obj_verb with args") else {
            panic!("expected NetEvent::Input");
        };
        let parsed: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(
            parsed,
            json!({
                "t": "invoke_obj_verb",
                "id": console_id,
                "proc": "configure",
                "args": ["boost", format!("[0x{box_id:x}]")]
            })
        );
        vm.handle_input(dm_client, &text);
        vm.tick();
        match vm.get_var(&crate::value::Value::Ref(console_obj), "last_log").unwrap() {
            crate::value::Value::Text(t) => assert_eq!(t.flat().as_ref(), "boost:Power Cell:second"),
            other => panic!("expected Text last_log, got {other:?}"),
        }

        // 3. RegisterRepeatVerb does NOT double-fire on keypress and preserves exact `src` for tick dispatch!
        handle_ss14_client_event(
            Ss14ClientEvent::RegisterRepeatVerb {
                peer_id,
                event: dmrun_ss14::opendream::RepeatVerbEvent {
                    src: ClientObjectReference::entity(console_net),
                    verb_id: cfg_vid,
                },
                verb_name: Some("Configure".into()),
            },
            &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        assert!(
            net_rx.try_recv().is_err(),
            "RegisterRepeatVerb must NOT double-fire immediately on keypress"
        );
        let (rep_name, rep_src) = sessions[&peer_id].repeating_verbs[&cfg_vid].clone();
        assert_eq!(rep_src, ClientObjectReference::entity(console_net));
        dispatch_verb_to_dmrun(&sessions[&peer_id], &rep_src, &rep_name, &[], &catalog, &net_tx);
        let NetEvent::Input { text: rep_text, .. } = net_rx.try_recv().expect("repeated obj verb") else {
            panic!("expected NetEvent::Input");
        };
        assert_eq!(
            serde_json::from_str::<Json>(&rep_text).unwrap(),
            json!({"t": "invoke_obj_verb", "id": console_id, "proc": "configure"})
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn winget_focus_key_and_parse_winget_response_map_preserves_equals() {
        // 1. Values containing `=` must NOT be mangled when prefix != prop / control.prop
        let m1 = parse_winget_response_map(
            &["win.ctrl".into()],
            &["text".into()],
            "a=b=c",
        );
        assert_eq!(m1.get("win.ctrl.text"), Some(&json!("a=b=c")));

        // 2. Prefix matching `prop=` or `control.prop=` strips the prefix cleanly
        let m2 = parse_winget_response_map(
            &["win.ctrl".into()],
            &["size".into()],
            "size=640x480",
        );
        assert_eq!(m2.get("win.ctrl.size"), Some(&json!("640x480")));

        let m3 = parse_winget_response_map(
            &["win.ctrl".into()],
            &["size".into()],
            "win.ctrl.size=800x600",
        );
        assert_eq!(m3.get("win.ctrl.size"), Some(&json!("800x600")));
    }

    #[test]
    fn animate_loops_parallel_tracks_zero_duration_clamp_and_queued_refcounts() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("sprites.dmi"), b"PNG-ANIM2").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["sprites.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "AnimFixTester", schema);

        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();

        // Two parallel animation tracks on atom 20:
        // Track 0: l=1 (one-shot -> loop_count=0), t=0 (clamped to duration_ticks_100ns >= 1)
        // Track 1: l=3 (3x -> loop_count=2), parallel=true (ANIMATION_PARALLEL -> chain_anim=true & flags |= 4)
        let parallel_view = json!({
            "t": "view",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "wt": 50.0, "eyeId": 0,
            "atoms": [
                [20, 5, 5, 1, "MultiTrack", {
                    "i": "sprites.dmi", "s": "mob",
                    "an": [
                        {"l": 1, "s": 50.0, "st": [{"t": 0, "v": [["a", 255, 100]]}]},
                        {"l": 3, "parallel": true, "s": 50.0, "st": [{"t": 5, "v": [["x", 0, 12]]}]}
                    ]
                }]
            ],
            "screen": []
        });
        apply_view_message(
            peer_id, &parallel_view, false, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert_eq!(sessions[&peer_id].pending_animations.len(), 2);
        assert!(server.flush_peer_state(peer_id).unwrap());
        assert_eq!(flush_peer_animations(peer_id, &mut server, &mut sessions), 2);

        let id_entity = schema.require_msg_id("MsgEntity").unwrap();
        let mut received: Vec<AnimationEvent> = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && received.len() < 2 {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_entity) {
                    let ent = MsgEntity::decode(&raw, schema).unwrap();
                    let mut r = NetSerReader::new(&ent.payload, &dict);
                    if r.read_polymorphic_type_id().unwrap() == Some(schema.core.animation_event) {
                        received.push(AnimationEvent::decode_body(&mut r).unwrap());
                    }
                }
            }
        }
        assert_eq!(received.len(), 2);
        assert_eq!(received[0].loop_count, 0, "BYOND l=1 must emit OpenDream loop_count=0 (1x)");
        assert!(received[0].duration_ticks_100ns >= 1, "t=0 must clamp to >= 1 tick to prevent NaN");
        assert!(!received[0].chain_anim);
        assert_eq!(received[1].loop_count, 2, "BYOND l=3 must emit OpenDream loop_count=2 (3x)");
        assert!(received[1].chain_anim, "parallel second track must set chain_anim=true");
        assert_ne!(received[1].flags & 4, 0, "parallel second track must set ANIMATION_PARALLEL (4)");

        // Queue a new animation WITHOUT flushing, then disconnect & sweep:
        // pinned refcounts in pending_animations must be released with ZERO leak!
        let queued_view = json!({
            "t": "view",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "wt": 60.0, "eyeId": 0,
            "atoms": [
                [21, 5, 6, 1, "QueuedUnflushed", {
                    "i": "sprites.dmi", "s": "mob",
                    "an": [{"l": 1, "s": 60.0, "st": [{"t": 2, "v": [["a", 255, 50]]}]}]
                }]
            ],
            "screen": []
        });
        apply_view_message(
            peer_id, &queued_view, false, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert!(!sessions[&peer_id].pending_animations.is_empty());
        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(
            server.appearances().len(),
            1,
            "zero leaked appearance refcounts from unflushed pending_animations"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn filter_and_particle_transform_matrix_layout_and_negative_vec_ops() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();

        // Non-symmetric BYOND matrix [a=1, b=2, c=3, d=4, e=5, f=6] -> Matrix3x2(A, D, B, E, C, F) = [1, 4, 2, 5, 3, 6]
        let filter_bytes = encode_dream_filter_json(
            &mut server,
            &rsc_ctx,
            &mut missing,
            &mut dyn_cache,
            &json!({"type": "layer", "transform": [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]}),
        )
        .expect("encoded DreamFilterLayer");
        let schema = server.schema();
        let mut r = NetSerReader::new(&filter_bytes, server.mapped_strings());
        let _tid = r.read_polymorphic_type_id().unwrap();
        let _name = r.read_mapped_string_field(schema.core.string).unwrap();
        let ftype = r.read_mapped_string_field(schema.core.string).unwrap();
        assert_eq!(ftype.as_deref(), Some("layer"));
        let _used = r.read_bool().unwrap();
        let _blend = r.read_f32().unwrap();
        let _color = r.read_color_rgba_f32().unwrap();
        let _flags = r.read_f32().unwrap();
        let _icon = r.read_i32().unwrap();
        let _rs = r.read_mapped_string_field(schema.core.string).unwrap();
        let layer_mat = r.read_matrix3x2().unwrap();
        assert_eq!(
            layer_mat,
            [1.0, 4.0, 2.0, 5.0, 3.0, 6.0],
            "DreamFilterLayer.Transform must use Matrix3x2(A, D, B, E, C, F)"
        );

        let mut held = Vec::new();
        let pdata = parse_particles_json(
            &mut server,
            &rsc_ctx,
            &mut missing,
            &mut dyn_cache,
            &mut held,
            &json!({"id": 1, "transform": [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]}),
        )
        .expect("parsed ParticleData");
        assert_eq!(
            pdata.transform,
            [1.0, 4.0, 2.0, 5.0, 3.0, 6.0],
            "ParticleData.Transform must use Matrix3x2(A, D, B, E, C, F)"
        );

        // Negative scalar mul/div swaps (low, high) so low <= high!
        let (v2_lo, v2_hi) = apply_vec2_op([1.0, 2.0], [5.0, 6.0], "*", [-2.0, 3.0]);
        assert_eq!(v2_lo, [-10.0, 6.0]);
        assert_eq!(v2_hi, [-2.0, 18.0]);

        let (v3_lo, v3_hi) = apply_vec3_op([2.0, -4.0, 1.0], [6.0, 8.0, 3.0], "/", [-2.0, -2.0, 0.5]);
        assert_eq!(v3_lo, [-3.0, -4.0, 2.0]);
        assert_eq!(v3_hi, [-1.0, 2.0, 6.0]);

        server.shutdown();
    }

    #[test]
    fn overriding_client_images_float_plane_anchor_offset_and_standalone_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("hud.dmi"), b"PNG-OVR-IMG").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["hud.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "OvrImgTester", schema);

        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(4, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();

        // Image 401 overrides hidden turf 50 at (6, 7): omitted "p" defaults to FLOAT_PLANE (-32767)
        // so arr[11] (-5.0) applies, anchor=(8, -4), mouse=2.
        // Image 402 overrides hidden movable 200 at (4, 4): omitted "p" and no arr[11] -> standalone fallback plane=0!
        let view1 = json!({
            "t": "view",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "eyeId": 0,
            "atoms": [
                [401, 6, 7, 1, "HiddenTurfOverride", {"i": "hud.dmi", "s": "wall", "ov": 1}, 0.0, 50, 8.0, -4.0, 2, -5.0],
                [402, 4, 4, 1, "HiddenMobOverride", {"i": "hud.dmi", "s": "ghost", "ov": 1}, 0.0, 200, 0.0, 0.0, 1]
            ],
            "screen": []
        });
        apply_view_message(
            peer_id, &view1, false, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert!(server.flush_peer_state(peer_id).unwrap());

        let net401 = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::StandaloneImage(401)];
        let net402 = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::StandaloneImage(402)];
        assert_eq!(sessions[&peer_id].net_entity_to_obj[&net401], 50);
        assert_eq!(sessions[&peer_id].net_entity_to_obj[&net402], 200);

        let app401 = server.appearances().get(sessions[&peer_id].atoms[&401].cached.app_id).unwrap();
        assert_eq!(app401.plane, -5, "omitted 'p' on client.image must default to FLOAT_PLANE and inherit arr[11]");
        assert_eq!(app401.mouse_opacity, 2);

        let app402_id = sessions[&peer_id].atoms[&402]
            .standalone_app_id
            .expect("standalone fallback app_id when plane==-32767");
        assert_eq!(server.appearances().get(app402_id).unwrap().plane, 0);

        let id_state = schema.require_msg_id("MsgState").unwrap();
        let mut pos401: Option<[f32; 2]> = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && pos401.is_none() {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                if raw.first().copied() == Some(id_state) {
                    let st = MsgState::decode(&raw, schema, &dict).unwrap();
                    for ent in st.state.entity_states.unwrap_or_default() {
                        if ent.net_entity == net401 {
                            for ch in ent.component_changes.unwrap_or_default() {
                                if let Some(ComponentState::Transform(tf)) = ch.state {
                                    pos401 = Some(tf.local_position);
                                }
                            }
                        }
                    }
                }
            }
        }
        let pos401 = pos401.expect("StandaloneImage(401) Transform");
        assert!((pos401[0] - (6.0 + 8.0 / 32.0)).abs() < 1e-5);
        assert!((pos401[1] - (7.0 - 4.0 / 32.0)).abs() < 1e-5);

        // Delta tick: turf 50 becomes visible -> 401 transitions from StandaloneImage to attached ClientImage!
        let view2 = json!({
            "t": "view_delta",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "eyeId": 0,
            "atoms": [
                [50, 6, 7, 0, "Deck", {"i": "hud.dmi", "s": "floor"}]
            ],
            "atom_order": [50, 401, 402],
            "screen": [],
            "screen_order": []
        });
        apply_view_message(
            peer_id, &view2, true, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert!(server.flush_peer_state(peer_id).unwrap());
        assert!(!sessions[&peer_id].entity_key_to_net.contains_key(&SceneEntityKey::StandaloneImage(401)));
        assert!(sessions[&peer_id].entity_key_to_net.contains_key(&SceneEntityKey::ClientImage(401)));

        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(server.appearances().len(), 1, "zero refcount leaks on standalone/attached client.images");

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn flick_event_queues_until_after_flush_all_states() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("sprites.dmi"), b"PNG-FLICK").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["sprites.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "FlickTester", schema);

        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();

        // 1. `"flick"` arrives BEFORE atom 777 spawns in `"view"`!
        handle_dmrun_json(
            peer_id,
            &json!({"t": "flick", "id": 777, "kind": "state", "icon": "sprites.dmi", "value": "spark"}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
            &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        assert_eq!(sessions[&peer_id].pending_flicks.len(), 1);

        // 2. `"view"` spawns atom 777, then flush_all_states() runs BEFORE flush_all_pending_flicks()!
        let view = json!({
            "t": "view",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "eyeId": 0,
            "atoms": [
                [777, 5, 5, 1, "SparkFX", {"i": "sprites.dmi", "s": "base"}]
            ],
            "screen": []
        });
        apply_view_message(
            peer_id, &view, false, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert_eq!(server.flush_all_states().unwrap(), 1);
        assert_eq!(flush_all_pending_flicks(&mut server, &mut sessions), 1);

        let expected_net = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::Atom(777)];
        let id_state = schema.require_msg_id("MsgState").unwrap();
        let id_entity = schema.require_msg_id("MsgEntity").unwrap();
        let mut state_order: Option<usize> = None;
        let mut flick_order: Option<usize> = None;
        let mut got_flick: Option<FlickEvent> = None;
        let mut seq = 0usize;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && (state_order.is_none() || got_flick.is_none()) {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(25)) {
                match raw.first().copied() {
                    Some(id) if id == id_state => {
                        let st = MsgState::decode(&raw, schema, &dict).unwrap();
                        if st
                            .state
                            .entity_states
                            .unwrap_or_default()
                            .iter()
                            .any(|e| e.net_entity == expected_net)
                        {
                            state_order = Some(seq);
                            seq += 1;
                        }
                    }
                    Some(id) if id == id_entity => {
                        let ent = MsgEntity::decode(&raw, schema).unwrap();
                        let mut r = NetSerReader::new(&ent.payload, &dict);
                        if r.read_polymorphic_type_id().unwrap() == Some(schema.core.flick_event) {
                            got_flick = Some(FlickEvent::decode_body(&mut r, schema).unwrap());
                            flick_order = Some(seq);
                            seq += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        let flick = got_flick.expect("client must receive FlickEvent");
        assert_eq!(flick.client_ref, ClientObjectReference::entity(expected_net));
        assert_eq!(flick.icon_state.as_deref(), Some("spark"));
        assert!(
            state_order.unwrap() < flick_order.unwrap(),
            "MsgState spawning entity MUST arrive strictly before FlickEvent"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn perf_dynamic_icon_cache_async_audio_transcoder_and_shared_appearance_cache() {
        // 1. Prefix fast-path for ignored DMRun JSON tags
        assert!(is_ignored_dmrun_json(r#"{"t":"clock","time":123}"#));
        assert!(is_ignored_dmrun_json(r#"{"t":"stats","fps":60}"#));
        assert!(is_ignored_dmrun_json(r#"{"t":"preload","urls":[]}"#));
        assert!(is_ignored_dmrun_json(r#"{"t":"map_format","v":2}"#));
        assert!(!is_ignored_dmrun_json(r#"{"t":"view","cx":1}"#));
        assert!(!is_ignored_dmrun_json(r#"{"t":"sound","file":"a.ogg"}"#));

        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("room.dmi"), b"PNG-ROOM").unwrap();
        std::fs::create_dir_all(dir.path().join("data/dmrun-rsc")).unwrap();
        std::fs::write(dir.path().join("data/dmrun-rsc/gags_dyn.dmi"), b"PNG-DYN-V1").unwrap();

        // Build a valid 2-frame MPEG-1 Layer III 128kbps 44.1kHz mono silent MP3 (417 * 2 bytes)
        let mut tiny_mp3 = Vec::with_capacity(834);
        for _ in 0..2 {
            tiny_mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0xC4]);
            tiny_mp3.resize(tiny_mp3.len() + 413, 0);
        }
        std::fs::write(dir.path().join("bgm.mp3"), &tiny_mp3).unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources = scan_static_resources(dir.path(), &["room.dmi".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_audio, mut client_audio, _dict) = connect_test_peer(&mut server, "AudioAsync", schema);

        let rsc_cache = empty_rsc_cache();
        {
            let mut guard = rsc_cache.lock().unwrap();
            guard.entry("s1".into()).or_default().insert(
                "badge.dmi".into(),
                CachedFile::from(Arc::<[u8]>::from(&b"PNG-BADGE-V1"[..])),
            );
        }
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();

        // 2. DynamicIconCache 250ms TTL: ZERO rsc_cache locks & ZERO disk reads on steady-state hits!
        let badge_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "/cache/s1/badge.dmi")
                .unwrap();
        let gags_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "data/dmrun-rsc/gags_dyn.dmi")
                .unwrap();
        reset_dyn_icon_io_counters();
        for _ in 0..50 {
            assert_eq!(
                resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "/cache/s1/badge.dmi"),
                Some(badge_id)
            );
            assert_eq!(
                resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "data/dmrun-rsc/gags_dyn.dmi"),
                Some(gags_id)
            );
        }
        assert_eq!(
            get_dyn_icon_io_counters(),
            (0, 0),
            "DynamicIconCache TTL hits must perform 0 rsc_cache locks and 0 disk reads"
        );
        // After TTL expiry, updates are picked up cleanly under the same res_id
        {
            let mut guard = rsc_cache.lock().unwrap();
            guard.entry("s1".into()).or_default().insert(
                "badge.dmi".into(),
                CachedFile::from(Arc::<[u8]>::from(&b"PNG-BADGE-V2"[..])),
            );
        }
        dyn_cache.expire_all();
        assert_eq!(
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, "/cache/s1/badge.dmi"),
            Some(badge_id)
        );
        assert_eq!(
            server.resources().get_bytes(badge_id as u32).as_deref(),
            Some(&b"PNG-BADGE-V2"[..])
        );

        // 3. AudioTranscodeWorker: non-blocking MP3 -> PCM WAV transcoding + in-flight coalescing!
        let (net_tx, _net_rx) = channel();
        let mut sessions = HashMap::new();
        let (_ws_tx, ws_rx) = channel();
        sessions.insert(peer_audio, ClientSession::new(1, ws_rx, (32, 32), (15, 15)));
        let mut audio_worker = AudioTranscodeWorker::spawn();
        for ch in [1u16, 2u16] {
            handle_dmrun_json(
                peer_audio,
                &json!({"t": "sound", "file": "bgm.mp3", "channel": ch, "volume": 90.0}),
                &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
                &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, Some(&mut audio_worker),
            );
        }
        assert_eq!(
            audio_worker.in_flight.len(),
            1,
            "duplicate in-flight MP3 requests must coalesce into 1 worker job"
        );
        let id_sound = schema.require_msg_id("MsgSound").unwrap();
        let mut got_sounds = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got_sounds.len() < 2 {
            audio_worker.drain_completed(&mut server, &mut sessions, &mut missing);
            let _ = server.poll();
            if let Some(raw) = client_audio.recv_timeout(Duration::from_millis(20)) {
                if raw.first().copied() == Some(id_sound) {
                    got_sounds.push(MsgSound::decode(&raw, schema).unwrap());
                }
            }
        }
        assert_eq!(got_sounds.len(), 2, "both coalesced waiters must receive transcoded MsgSound");
        let (wav_res_id, fmt0) = got_sounds[0].resource.expect("WAV resource 0");
        let (_, fmt1) = got_sounds[1].resource.expect("WAV resource 1");
        assert_eq!(fmt0, SoundFormat::Wav);
        assert_eq!(fmt1, SoundFormat::Wav);
        let wav_bytes = server.resources().get_bytes(wav_res_id as u32).expect("WAV bytes");
        assert!(wav_bytes.starts_with(b"RIFF") && &wav_bytes[8..12] == b"WAVE");
        drop(audio_worker);

        // 4. SharedAppearanceCache across 50 peers viewing the same 15-atom room:
        //    converts ONCE (15 total, NOT 50*15 = 750) with ZERO refcount leaks!
        let mut room_atoms = Vec::with_capacity(15);
        for tx in 1..=10i32 {
            room_atoms.push(json!([tx as u32, tx, 1, 0, format!("Tile {tx}"), {"i": "room.dmi", "s": "floor"}]));
        }
        for m in 0..5u32 {
            room_atoms.push(json!([100 + m, 1 + m as i32, 2, 1, format!("Crew {m}"), {"i": "room.dmi", "s": "human"}]));
        }
        let shared_view = json!({
            "t": "view",
            "cx": 5, "cy": 2, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "eyeId": 0,
            "atoms": room_atoms,
            "screen": []
        });
        let mut peer_ids = Vec::with_capacity(50);
        for i in 0..50u64 {
            let pid = PeerId(10_000 + i);
            let (_tx, rx) = channel();
            sessions.insert(pid, ClientSession::new(100 + i, rx, (32, 32), (15, 15)));
            peer_ids.push(pid);
        }
        reset_convert_appearance_calls();
        for &pid in &peer_ids {
            apply_view_message(
                pid, &shared_view, false, &mut server, &mut sessions,
                &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
            );
        }
        assert_eq!(
            get_convert_appearance_calls(),
            15,
            "50 peers viewing the same 15-atom room must convert appearances ONCE (not 750x)"
        );
        for &pid in &peer_ids {
            cleanup_session(pid, &mut server, &mut sessions, &net_tx, false);
        }
        cleanup_session(peer_audio, &mut server, &mut sessions, &net_tx, false);
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(
            server.appearances().len(),
            1,
            "zero leaked refcounts after all 50 peers disconnect"
        );

        client_audio.disconnect();
        server.shutdown();
    }

    #[test]
    fn gameplay_parity_measure_text_eye_pixel_sound_update_icon_size_and_vis_contents() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        std::fs::write(dir.path().join("sprites.dmi"), b"PNG-PARITY").unwrap();
        std::fs::write(dir.path().join("hum.ogg"), b"OggS-HUM").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        cfg.static_resources =
            scan_static_resources(dir.path(), &["sprites.dmi".into(), "hum.ogg".into()]);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "ParityTester", schema);

        let (net_tx, net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(8, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::new();
        let mut account_store = Ss14AccountStore::open(&dir.path().join("ss14_parity")).unwrap();
        let next_conn = Arc::new(AtomicU64::new(1));

        // 1. MeasureText ("measure") and RenderIcon ("render_icon") reply immediately (no 5.1s stall!)
        handle_dmrun_json(
            peer_id,
            &json!({"t": "measure", "id": 501, "text": "<b>Hello Space Station!</b>", "style": "font-size: 12px;", "width": 80}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
            &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        let m_reply: Json = match net_rx.try_recv().expect("immediate measure reply") {
            NetEvent::Input { text, .. } => serde_json::from_str(&text).unwrap(),
            _ => panic!("expected winget_reply"),
        };
        assert_eq!(m_reply["t"], "winget_reply");
        assert_eq!(m_reply["id"], 501);
        let size_str = m_reply["values"]["size"].as_str().expect("WxH size");
        let (w_s, h_s) = size_str.split_once('x').expect("WxH format");
        let w: i32 = w_s.parse().unwrap();
        let h: i32 = h_s.parse().unwrap();
        assert!(w > 0 && w <= 80 && h >= 15, "measured size should wrap to <=80px: {size_str}");

        handle_dmrun_json(
            peer_id,
            &json!({"t": "render_icon", "id": 502}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
            &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        let r_reply: Json = match net_rx.try_recv().expect("immediate render_icon reply") {
            NetEvent::Input { text, .. } => serde_json::from_str(&text).unwrap(),
            _ => panic!("expected winget_reply"),
        };
        assert_eq!(r_reply, json!({"t": "winget_reply", "id": 502, "values": {}}));

        // 2. Non-32 icon_size (64x64) in fractional screen_loc and maptext_size
        let frac = parse_screen_loc_with_icon_size("1.5,2.25", (64, 64)).expect("fractional screen_loc");
        assert_eq!((frac.x, frac.pixel_offset_x, frac.y, frac.pixel_offset_y), (0, 32, 1, 16));
        let mut held = Vec::new();
        let big_mt = convert_appearance_json(
            &mut server, &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut held, None,
            "Sign", &json!({"mt": "Hi"}), 0.0, (64, 64), false, false, None, 0,
        );
        assert_eq!(big_mt.maptext_size, (64, 64));

        // 3. SOUND_UPDATE skips <1.0 volume deltas and advances offset via started_at!
        handle_dmrun_json(
            peer_id,
            &json!({"t": "sound", "file": "hum.ogg", "channel": 3, "volume": 80.0}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
            &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        thread::sleep(Duration::from_millis(30));
        // Tiny volume delta (< 1.0) must be skipped (no restart!)
        handle_dmrun_json(
            peer_id,
            &json!({"t": "sound", "file": "", "channel": 3, "volume": 80.4, "status": byond_sound_status::UPDATE}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
            &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        // Real volume delta (>= 1.0) advances offset > 0.0
        handle_dmrun_json(
            peer_id,
            &json!({"t": "sound", "file": "", "channel": 3, "volume": 50.0, "status": byond_sound_status::UPDATE}),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx, &mut missing,
            &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        let id_sound = schema.require_msg_id("MsgSound").unwrap();
        let mut sound_pkts = Vec::new();
        let deadline_s = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline_s && sound_pkts.len() < 2 {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(20)) {
                if raw.first().copied() == Some(id_sound) {
                    sound_pkts.push(MsgSound::decode(&raw, schema).unwrap());
                }
            }
        }
        assert_eq!(sound_pkts.len(), 2, "0.4 volume delta must be skipped; only play + real update emitted");
        assert!(
            sound_pkts[1].sound_data.offset > 0.0,
            "SOUND_UPDATE must advance offset via started_at, got {}",
            sound_pkts[1].sound_data.offset
        );

        // 4. eye_px/eye_py (camera-only entity 3 + normal Atom(eye_id)) AND clickable "vi" vis_contents!
        let view_vis = json!({
            "t": "view",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5,
            "eyeId": 100,
            "eyePixel": [16, -8],
            "atoms": [
                [100, 5, 5, 1, "PlayerWithVis", {
                    "i": "sprites.dmi", "s": "human",
                    "o": [{"i": "sprites.dmi", "s": "btn_ov", "vi": 501}],
                    "u": [{"i": "sprites.dmi", "s": "btn_un", "vi": 502}]
                }]
            ],
            "screen": []
        });
        apply_view_message(
            peer_id, &view_vis, false, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert!(server.flush_peer_state(peer_id).unwrap());

        // When eyePixel != (0, 0), eye mob (100) renders as a normal Atom(100) while entity 3 is camera-only!
        assert!(sessions[&peer_id].entity_key_to_net.contains_key(&SceneEntityKey::Atom(100)));
        assert!(!sessions[&peer_id].last_eye_rendered_as_entity3);

        // Clickable "vi" vis_contents children live in DreamAppearance.vis_contents & map clicks to exact child DM ID!
        let parent_app = server
            .appearances()
            .get(sessions[&peer_id].atoms[&100].cached.app_id)
            .unwrap();
        assert_eq!(parent_app.vis_contents.len(), 2, "both overlay + underlay 'vi' children registered");
        let net_501 = parent_app.vis_contents[0];
        let net_502 = parent_app.vis_contents[1];
        assert_eq!(sessions[&peer_id].net_entity_to_obj[&net_501], 501);
        assert_eq!(sessions[&peer_id].net_entity_to_obj[&net_502], 502);

        let vis_entries = &sessions[&peer_id].atoms[&100].cached.vis_children;
        let app_501 = server.appearances().get(vis_entries[0].app_id).unwrap();
        let app_502 = server.appearances().get(vis_entries[1].app_id).unwrap();
        assert_eq!(app_501.vis_flags & 0x40, 0, "overlay vis child must NOT have VIS_UNDERLAY");
        assert_ne!(app_502.vis_flags & 0x40, 0, "underlay vis child must set VIS_UNDERLAY (0x40)");

        // Verify entity 3 received camera-only appearance_id=0 at offset (5.5, 4.75)
        let id_state = schema.require_msg_id("MsgState").unwrap();
        let mut eye_pos: Option<[f32; 2]> = None;
        let mut eye_app: Option<u32> = None;
        let deadline_v = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline_v && (eye_pos.is_none() || eye_app.is_none()) {
            let _ = server.poll();
            if let Some(raw) = client.recv_timeout(Duration::from_millis(20)) {
                if raw.first().copied() == Some(id_state) {
                    let st = MsgState::decode(&raw, schema, &dict).unwrap();
                    for ent in st.state.entity_states.unwrap_or_default() {
                        if ent.net_entity == 3 {
                            for ch in ent.component_changes.unwrap_or_default() {
                                match ch.state {
                                    Some(ComponentState::Transform(tf)) => eye_pos = Some(tf.local_position),
                                    Some(ComponentState::TransformDelta(tf)) if tf.local_position.is_some() => {
                                        eye_pos = tf.local_position;
                                    }
                                    Some(ComponentState::DmiSprite(sp)) => eye_app = sp.appearance_id,
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(eye_app, Some(0), "entity 3 must be camera-only (appearance_id=0) when eyePixel != 0");
        let ep = eye_pos.expect("eye local position");
        assert!((ep[0] - 5.5).abs() < 1e-5 && (ep[1] - 4.75).abs() < 1e-5);

        // Clicking net_501 routes directly to child DM ID 501!
        handle_ss14_client_event(
            Ss14ClientEvent::AtomClicked {
                peer_id,
                event: AtomClickedEvent {
                    clicked_atom: ClientObjectReference::entity(net_501),
                    params: ClickParams {
                        alt: false, ctrl: false, icon_x: 16, icon_y: 16,
                        middle: false, right: false, screen_loc: None, shift: false,
                    },
                },
            },
            &mut server, &mut account_store, &mut sessions, &catalog, &net_tx, &next_conn,
            (32, 32), (15, 15),
        );
        let vis_click: Json = match net_rx.try_recv().expect("vis_contents click") {
            NetEvent::Input { text, .. } => serde_json::from_str(&text).unwrap(),
            _ => panic!("expected click"),
        };
        assert_eq!(vis_click["t"], "click");
        assert_eq!(vis_click["id"], 501);

        // Delta tick: return eyePixel to [0, 0] AND remove underlay vis child 502 -> clean teardown!
        let view_vis_delta = json!({
            "t": "view_delta",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5,
            "eyeId": 100,
            "eyePixel": [0, 0],
            "atoms": [
                [100, 5, 5, 1, "PlayerWithVis", {
                    "i": "sprites.dmi", "s": "human",
                    "o": [{"i": "sprites.dmi", "s": "btn_ov", "vi": 501}]
                }]
            ],
            "atom_order": [100],
            "screen": [],
            "screen_order": []
        });
        apply_view_message(
            peer_id, &view_vis_delta, true, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        assert!(sessions[&peer_id].last_eye_rendered_as_entity3);
        assert!(!sessions[&peer_id].entity_key_to_net.contains_key(&SceneEntityKey::Atom(100)));
        assert!(!sessions[&peer_id].net_entity_to_obj.contains_key(&net_502));
        assert_eq!(sessions[&peer_id].net_entity_to_obj.get(&net_501), Some(&501));

        // Disconnect & sweep: ZERO appearance refcount leaks!
        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(
            server.appearances().len(),
            1,
            "zero leaked appearance refcounts for eye_pixel and clickable vis_contents"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn vis_contents_particles_get_their_own_entity_and_component() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, client, _dict) = connect_test_peer(&mut server, "RainTester", schema);
        let (net_tx, _net_rx) = channel();
        let (_ws_tx, ws_rx) = channel();
        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, ws_rx, (32, 32), (15, 15)));
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();

        let view = |count: i32| {
            json!({
                "t": "view", "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "wt": 1.0,
                "eyeId": 0, "sightFlags": 0, "screen": [],
                "atoms": [[20, 5, 5, 1, "Holder", {
                    "o": [
                        {"vi": 501, "oid": 501, "particles": {"id": 1, "count": count}},
                        {"oid": 502, "particles": {"id": 2, "count": 7}}
                    ]
                }]]
            })
        };
        for count in [5, 9] {
            apply_view_message(
                peer_id, &view(count), false, &mut server, &mut sessions,
                &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
            );
            let row = &sessions[&peer_id].atoms[&20].cached;
            let children = &row.vis_children;
            let counts: Vec<i32> =
                children.iter().map(|c| c.particles.as_ref().unwrap().count).collect();
            assert_eq!(counts, [count, 7]);
            let parent = server.appearances().get(row.app_id).unwrap();
            assert_eq!(parent.vis_contents, [children[0].net_entity, children[1].net_entity]);
            let inherits_id = |i: usize| {
                let app = server.appearances().get(children[i].app_id).unwrap();
                i32::from(app.vis_flags) & crate::appearance::VIS_INHERIT_ID != 0
            };
            assert_eq!((inherits_id(0), inherits_id(1)), (false, true));
            assert!(server.flush_peer_state(peer_id).unwrap());
        }

        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn downscale_oversized_browse_png_shrinks_high_res_png_and_preserves_aspect_ratio() {
        // Synthesize a 400x200 noisy RGBA PNG and verify downscaling to <= 100x100
        let w = 400usize;
        let h = 200usize;
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let r = ((x.wrapping_mul(37) ^ y.wrapping_mul(91)) & 0xFF) as u8;
                let g = ((x.wrapping_mul(13) + y.wrapping_mul(53)) & 0xFF) as u8;
                let b = ((x.wrapping_mul(71) ^ y.wrapping_mul(19)) & 0xFF) as u8;
                pixels.push(lodepng::RGBA::new(r, g, b, 255));
            }
        }
        let raw_png = lodepng::encode32(&pixels, w, h).unwrap();

        let (scaled, src_dims, dst_dims) =
            downscale_oversized_browse_png(&raw_png, 100, 100).expect("must downscale");
        assert_eq!(src_dims, (400, 200));
        assert_eq!(dst_dims, (100, 50));
        assert!(scaled.len() < raw_png.len());

        let decoded = lodepng::decode32(&scaled).unwrap();
        assert_eq!((decoded.width, decoded.height), (100, 50));

        // Non-PNG payloads return None cleanly
        assert!(downscale_oversized_browse_png(b"not a png", 100, 100).is_none());
    }

    #[test]
    fn ss14_view_packet_matches_json_view_and_hits_uid_cache_and_pose_deltas() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();

        let rsc = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc, &web_icons);
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::default();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let mut browse_cache = BrowseRscCache::default();
        let (net_tx, _net_rx) = channel();

        let pid_json = PeerId(40_001);
        let pid_pkt1 = PeerId(40_002);
        let pid_pkt2 = PeerId(40_003);
        let mut sessions = HashMap::new();
        for (i, pid) in [pid_json, pid_pkt1, pid_pkt2].into_iter().enumerate() {
            let (_tx, rx) = channel();
            sessions.insert(pid, ClientSession::new(200 + i as u64, rx, (32, 32), (15, 15)));
        }

        let turf_app_json = json!({"i": "room.dmi", "s": "floor"});
        let mob_app_json = json!({"i": "room.dmi", "s": "human", "d": 4, "step": [4, 2], "x": 6, "y": 2});
        let img_attached_json = json!({"i": "room.dmi", "s": "badge"});
        let img_standalone_json = json!({"i": "room.dmi", "s": "beacon"});
        let hud_app_json = json!({"i": "hud.dmi", "s": "slot", "p": 20});

        let turf_app = Arc::new(build_ss14_app_data_from_value(9001, turf_app_json.clone()));
        let mob_app = Arc::new(build_ss14_app_data_from_value(9002, mob_app_json.clone()));
        let img_att_app = Arc::new(build_ss14_app_data_from_value(9003, img_attached_json.clone()));
        let img_sta_app = Arc::new(build_ss14_app_data_from_value(9004, img_standalone_json.clone()));
        let hud_app = Arc::new(build_ss14_app_data_from_value(9005, hud_app_json.clone()));

        let json_frame1 = json!({
            "t": "view",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "wt": 10.0,
            "eyeId": 0, "sightFlags": 0,
            "atoms": [
                [10, 5, 5, 0, "Floor A", turf_app_json],
                [11, 6, 5, 0, "Floor B", turf_app_json],
                [200, 5, 5, 1, "Crew", mob_app_json, 8.0],
                [300, 5, 5, 2, "", img_attached_json, 0.0, 200, 0.0, 0.0],
                [301, 6, 6, 2, "", img_standalone_json, 0.0, 9999, 6.0, 6.0]
            ],
            "screen": [
                [500, "1,1", "Slot", hud_app_json]
            ]
        });

        let make_pkt_frame1 = || {
            Box::new(crate::net::Ss14ViewPacket {
                is_delta: false,
                cx: 5,
                cy: 5,
                cz: 1,
                rx: 7,
                ry: 7,
                tick_lag: 0.5,
                world_time: Some(10.0),
                eye_id: 0,
                eye_step: [0.0, 0.0],
                eye_pixel: [0.0, 0.0],
                sight_flags: 0,
                edge_forget: Vec::new(),
                removed_atoms: Vec::new(),
                removed_screen: Vec::new(),
                pose_deltas: Vec::new(),
                atoms: vec![
                    Arc::new(crate::net::Ss14AtomRowData {
                        id: 10, x: 5, y: 5, rank: 0, name: "Floor A".into(),
                        app: Arc::clone(&turf_app), glide: 0.0, is_image: false,
                        image_loc_id: None, image_anchor_x: 0.0, image_anchor_y: 0.0,
                        image_mouse: None, image_loc_plane: None,
                    }),
                    Arc::new(crate::net::Ss14AtomRowData {
                        id: 11, x: 6, y: 5, rank: 0, name: "Floor B".into(),
                        app: Arc::clone(&turf_app), glide: 0.0, is_image: false,
                        image_loc_id: None, image_anchor_x: 0.0, image_anchor_y: 0.0,
                        image_mouse: None, image_loc_plane: None,
                    }),
                    Arc::new(crate::net::Ss14AtomRowData {
                        id: 200, x: 5, y: 5, rank: 1, name: "Crew".into(),
                        app: Arc::clone(&mob_app), glide: 8.0, is_image: false,
                        image_loc_id: None, image_anchor_x: 0.0, image_anchor_y: 0.0,
                        image_mouse: None, image_loc_plane: None,
                    }),
                    Arc::new(crate::net::Ss14AtomRowData {
                        id: 300, x: 5, y: 5, rank: 2, name: "".into(),
                        app: Arc::clone(&img_att_app), glide: 0.0, is_image: true,
                        image_loc_id: Some(200), image_anchor_x: 0.0, image_anchor_y: 0.0,
                        image_mouse: None, image_loc_plane: None,
                    }),
                    Arc::new(crate::net::Ss14AtomRowData {
                        id: 301, x: 6, y: 6, rank: 2, name: "".into(),
                        app: Arc::clone(&img_sta_app), glide: 0.0, is_image: true,
                        image_loc_id: Some(9999), image_anchor_x: 6.0, image_anchor_y: 6.0,
                        image_mouse: None, image_loc_plane: None,
                    }),
                ],
                screen: vec![Arc::new(crate::net::Ss14ScreenRowData {
                    id: 500, screen_loc: "1,1".into(), name: "Slot".into(), app: Arc::clone(&hud_app),
                })],
            })
        };

        apply_view_message(
            pid_json, &json_frame1, false, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );
        handle_dmrun_outbound_payload(
            pid_pkt1,
            crate::net::WsPayload::Ss14View(make_pkt_frame1()),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx,
            &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );

        // Second packet peer must hit the O(1) app_uid cache for EVERY row with ZERO appearance conversions!
        reset_convert_appearance_calls();
        reset_uid_appearance_cache_hits();
        handle_dmrun_outbound_payload(
            pid_pkt2,
            crate::net::WsPayload::Ss14View(make_pkt_frame1()),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx,
            &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        assert_eq!(get_convert_appearance_calls(), 0, "second SS14 peer must convert 0 appearances");
        assert!(get_uid_appearance_cache_hits() >= 5, "second SS14 peer must hit O(1) uid appearance cache");

        // Compare pid_json vs pid_pkt1 field-for-field!
        {
            let sj = &sessions[&pid_json];
            let sp = &sessions[&pid_pkt1];
            assert_eq!(sj.active_turfs, sp.active_turfs);
            assert_eq!(sj.atoms.len(), sp.atoms.len());
            for (&id, rj) in &sj.atoms {
                let rp = &sp.atoms[&id];
                assert_eq!((rj.x, rj.y, rj.rank, &rj.name, rj.is_image, rj.image_loc_id),
                           (rp.x, rp.y, rp.rank, &rp.name, rp.is_image, rp.image_loc_id));
                assert_eq!(rj.cached.app_id, rp.cached.app_id, "atom {id} app_id mismatch");
                assert_eq!(rj.cached.step_xy, rp.cached.step_xy, "atom {id} step_xy mismatch");
            }
            assert_eq!(sj.screen.len(), sp.screen.len());
            assert_eq!(sj.screen[&500].cached.app_id, sp.screen[&500].cached.app_id);
            assert_eq!(sj.screen[&500].parsed_screen_loc, sp.screen[&500].parsed_screen_loc);
            assert_eq!(sj.active_client_images.len(), sp.active_client_images.len());
            assert_eq!(sj.active_standalone_images.len(), sp.active_standalone_images.len());
        }

        // Frame 2 (Delta): pose-only move of mob 200 (same dir=4 & glide=8.0), evict turf 11 and screen 500!
        let mob_moved_json = json!({"i": "room.dmi", "s": "human", "d": 4, "step": [8, -4], "x": 10, "y": -4});
        let json_frame2 = json!({
            "t": "view_delta",
            "cx": 5, "cy": 5, "cz": 1, "rx": 7, "ry": 7, "tl": 0.5, "wt": 11.0,
            "eyeId": 0, "sightFlags": 0,
            "atoms": [
                [200, 6, 5, 1, "Crew", mob_moved_json, 8.0]
            ],
            "atom_order": [10, 200, 300, 301],
            "screen": [],
            "screen_order": []
        });
        apply_view_message(
            pid_json, &json_frame2, true, &mut server, &mut sessions,
            &rsc_ctx, &catalog, &mut missing, &mut dyn_cache, &mut shared_app_cache,
        );

        let pkt_frame2 = Box::new(crate::net::Ss14ViewPacket {
            is_delta: true,
            cx: 5,
            cy: 5,
            cz: 1,
            rx: 7,
            ry: 7,
            tick_lag: 0.5,
            world_time: Some(11.0),
            eye_id: 0,
            eye_step: [0.0, 0.0],
            eye_pixel: [0.0, 0.0],
            sight_flags: 0,
            edge_forget: Vec::new(),
            removed_atoms: vec![11],
            removed_screen: vec![500],
            pose_deltas: vec![crate::net::Ss14PoseUpdate {
                id: 200, x: 6, y: 5, step_x: 8.0, step_y: -4.0,
            }],
            atoms: Vec::new(),
            screen: Vec::new(),
        });
        reset_convert_appearance_calls();
        handle_dmrun_outbound_payload(
            pid_pkt1,
            crate::net::WsPayload::Ss14View(pkt_frame2),
            &mut server, &mut sessions, &rsc_ctx, None, &catalog, &net_tx,
            &mut missing, &mut dyn_cache, &mut shared_app_cache, &mut browse_cache, None,
        );
        assert_eq!(get_convert_appearance_calls(), 0, "pose-only delta must convert 0 appearances");

        {
            let sj = &sessions[&pid_json];
            let sp = &sessions[&pid_pkt1];
            assert!(!sp.atoms.contains_key(&11) && !sj.atoms.contains_key(&11));
            assert!(!sp.active_turfs.contains_key(&(6, 5)) && !sj.active_turfs.contains_key(&(6, 5)));
            assert!(sp.screen.is_empty() && sj.screen.is_empty());
            assert_eq!(sp.atoms[&200].x, 6);
            assert_eq!(sp.atoms[&200].y, 5);
            assert_eq!(sp.atoms[&200].cached.step_xy, (8.0, -4.0));
            assert_eq!(sp.atoms[&200].cached.app_id, sj.atoms[&200].cached.app_id);
        }

        for pid in [pid_json, pid_pkt1, pid_pkt2] {
            cleanup_session(pid, &mut server, &mut sessions, &net_tx, false);
        }
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(server.appearances().len(), 1, "zero leaked appearance refcounts");
        server.shutdown();
    }

    #[test]
    fn ws_out_ss14_drops_ignored_telemetry_and_shares_broadcast_arc() {
        let (tx1, rx1) = channel();
        let (tx2, rx2) = channel();
        let (tx_b, rx_b) = channel();
        let ss14_1 = crate::net::WsOut::from_ss14(tx1, true);
        let ss14_2 = crate::net::WsOut::from_ss14(tx2, true);
        let browser = crate::net::WsOut::from_channel(tx_b);

        for t in ["clock", "stats", "server_stats", "preload", "map_format"] {
            let msg = format!("{{\"t\":\"{t}\",\"v\":1}}");
            assert!(ss14_1.send(msg.clone()).is_ok());
            assert!(browser.send(msg.clone()).is_ok());
            let shared: Arc<str> = Arc::from(msg);
            ss14_1.broadcast_event(&shared);
            ss14_2.broadcast_event(&shared);
        }
        assert!(rx1.try_recv().is_err(), "SS14 WsOut must drop ignored telemetry before enqueueing");
        assert!(rx2.try_recv().is_err(), "SS14 WsOut must drop ignored telemetry broadcasts");
        assert_eq!(rx_b.try_iter().count(), 5, "browser WsOut must still receive all telemetry");

        // Non-ignored broadcast shares a single Arc<str> across all SS14 peers
        let chat: Arc<str> = Arc::from("{\"t\":\"out\",\"html\":\"hello\"}");
        ss14_1.broadcast_event(&chat);
        ss14_2.broadcast_event(&chat);
        match (rx1.try_recv().unwrap(), rx2.try_recv().unwrap()) {
            (crate::net::WsPayload::SharedJson(a), crate::net::WsPayload::SharedJson(b)) => {
                assert!(Arc::ptr_eq(&a, &chat));
                assert!(Arc::ptr_eq(&a, &b));
            }
            other => panic!("expected SharedJson on both SS14 peers, got {other:?}"),
        }
    }

    #[test]
    fn vm_ss14_pipeline_emits_zero_json_view_and_pose_deltas_single_and_parallel() {
        let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	view = "7x7"
	turf = /turf/floor
	mob = /mob/player
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/player
	icon = 't.dmi'
	icon_state = "mob"
/obj/cart
	icon = 't.dmi'
	icon_state = "cart"
	dir = 4
/obj/hud_btn
	icon = 't.dmi'
	icon_state = "btn"
	screen_loc = "1,1"
"#;
        for (threads, client_count) in [(1usize, 1usize), (4usize, 5usize)] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join(format!("ss14_pipe_{threads}.dme"));
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = crate::interp::Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
            vm.headless = true;
            vm.boot(&[]).unwrap();

            let cart = vm.create(vm.find_type("/obj/cart").unwrap(), Vec::new(), crate::value::Value::Null).unwrap();
            vm.relocate(cart, Some(*vm.grid.get(&(11, 10, 1)).unwrap()));
            let hud_ty = vm.find_type("/obj/hud_btn").unwrap();

            let mut rxs = Vec::with_capacity(client_count);
            for i in 0..client_count {
                let (tx, rx) = channel();
                let c = vm.connect(
                    &crate::net::Login {
                        key: format!("Ss14User{i}"),
                        locale: "en".into(),
                        address: "127.0.0.1".into(),
                        token: String::new(),
                        cid: format!("c_{i}"),
                        view_delta: true,
                    },
                    crate::net::WsOut::from_ss14(tx, true),
                );
                let m = vm.client_mob(c).unwrap();
                vm.relocate(m, Some(*vm.grid.get(&(10, 10, 1)).unwrap()));
                let hud = vm.instantiate(hud_ty).unwrap();
                let scr = vm.get_var(&crate::value::Value::Ref(c), "screen").unwrap();
                vm.call_value_method(scr, "Add", vec![crate::value::Value::Ref(hud)]).unwrap();
                rxs.push(rx);
            }
            for rx in &rxs {
                for _ in rx.try_iter() {}
            }

            let drain_ss14_views = |rx: &std::sync::mpsc::Receiver<crate::net::WsPayload>| {
                let mut views = Vec::new();
                for p in rx.try_iter() {
                    match p {
                        crate::net::WsPayload::Ss14View(pkt) => views.push(pkt),
                        crate::net::WsPayload::Json(s) if s.contains("\"map_format\"") => {
                            panic!("map_format must NOT be sent to SS14 clients: {s}");
                        }
                        crate::net::WsPayload::Json(s) if s.contains("\"t\":\"view") => {
                            panic!("SS14 clients must receive WsPayload::Ss14View, not JSON view: {s}");
                        }
                        _ => {}
                    }
                }
                views
            };

            // Tick 1: initial full Ss14ViewPacket
            vm.tick_count = 1;
            vm.send_views();
            for rx in &rxs {
                let views = drain_ss14_views(rx);
                assert_eq!(views.len(), 1, "threads={threads}: expected 1 initial Ss14ViewPacket");
                assert!(!views[0].is_delta);
                assert!(views[0].atoms.iter().any(|a| a.id == cart.0));
                assert_eq!(views[0].screen.len(), 1);
            }

            // Tick 2: stationary -> fast-skip, 0 packets
            vm.tick_count = 2;
            vm.send_views();
            for rx in &rxs {
                assert!(drain_ss14_views(rx).is_empty(), "threads={threads}: stationary tick must skip");
            }

            // Tick 3: move cart 1 tile East with same dir=4 & glide=0 -> Ss14PoseUpdate (NOT full atom row!)
            vm.relocate(cart, Some(*vm.grid.get(&(12, 10, 1)).unwrap()));
            vm.tick_count = 3;
            vm.send_views();
            for rx in &rxs {
                let views = drain_ss14_views(rx);
                assert_eq!(views.len(), 1, "threads={threads}: expected pose delta packet");
                assert!(views[0].is_delta);
                assert!(
                    views[0].pose_deltas.iter().any(|p| p.id == cart.0 && p.x == 12 && p.y == 10),
                    "threads={threads}: pure tile move with unchanged dir must emit Ss14PoseUpdate"
                );
                assert!(
                    !views[0].atoms.iter().any(|a| a.id == cart.0),
                    "threads={threads}: pose-only move must NOT resend full atom row"
                );
            }

            // Tick 4: change cart dir (4 -> 1 North) AND move -> must emit full atom row (NOT pose_delta!)
            vm.set_var(&crate::value::Value::Ref(cart), "dir", crate::value::Value::Num(1.0)).unwrap();
            vm.relocate(cart, Some(*vm.grid.get(&(12, 11, 1)).unwrap()));
            vm.tick_count = 4;
            vm.send_views();
            for rx in &rxs {
                let views = drain_ss14_views(rx);
                assert_eq!(views.len(), 1);
                assert!(views[0].is_delta);
                assert!(
                    !views[0].pose_deltas.iter().any(|p| p.id == cart.0),
                    "threads={threads}: dir change must NOT use appearance-free pose_delta"
                );
                assert!(
                    views[0].atoms.iter().any(|a| a.id == cart.0 && a.x == 12 && a.y == 11),
                    "threads={threads}: dir change must resend full atom row"
                );
            }

            // Tick 5: move cart out of viewport -> removed_atoms contains cart.0
            vm.relocate(cart, Some(*vm.grid.get(&(1, 1, 1)).unwrap()));
            vm.tick_count = 5;
            vm.send_views();
            for rx in &rxs {
                let views = drain_ss14_views(rx);
                assert_eq!(views.len(), 1);
                assert!(views[0].is_delta);
                assert!(
                    views[0].removed_atoms.contains(&cart.0),
                    "threads={threads}: departed cart must appear in removed_atoms"
                );
            }
        }
    }

    #[test]
    fn trailing_edge_glide_buffer_retains_evicts_and_cleans_up_refcounts() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, client, _dict) = connect_test_peer(&mut server, "EdgeTester", schema);

        let (tx, rx) = channel();
        let ss14_out = crate::net::WsOut::from_ss14(tx, true);
        assert!(
            ss14_out.edge_guard(),
            "SS14 transport must opt into view.rs edge_guard leading strips"
        );

        let mut sessions = HashMap::new();
        sessions.insert(peer_id, ClientSession::new(1, rx, (32, 32), (15, 15)));
        let (net_tx, _net_rx) = channel();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let mut shared_app_cache = SharedAppearanceCache::default();
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let catalog = WorldVerbCatalog::default();

        let turf_app = Arc::new(build_ss14_app_data_from_value(
            9101,
            json!({"i": "room.dmi", "s": "floor"}),
        ));
        let obj_app = Arc::new(build_ss14_app_data_from_value(
            9102,
            json!({"i": "room.dmi", "s": "crate"}),
        ));

        let mk_turf = |id: u32, x: i32, y: i32| {
            Arc::new(crate::net::Ss14AtomRowData {
                id,
                x,
                y,
                rank: 0,
                name: "floor".into(),
                app: Arc::clone(&turf_app),
                glide: 0.0,
                is_image: false,
                image_loc_id: None,
                image_anchor_x: 0.0,
                image_anchor_y: 0.0,
                image_mouse: None,
                image_loc_plane: None,
            })
        };
        let mk_obj = |id: u32, x: i32, y: i32, name: &str| {
            Arc::new(crate::net::Ss14AtomRowData {
                id,
                x,
                y,
                rank: 1,
                name: name.into(),
                app: Arc::clone(&obj_app),
                glide: 8.0,
                is_image: false,
                image_loc_id: None,
                image_anchor_x: 0.0,
                image_anchor_y: 0.0,
                image_mouse: None,
                image_loc_plane: None,
            })
        };

        // Full view centered at (20, 20), rx=2, ry=2 -> visible x in [18..=22], y in [18..=22].
        let full_pkt = crate::net::Ss14ViewPacket {
            is_delta: false,
            cx: 20,
            cy: 20,
            cz: 1,
            rx: 2,
            ry: 2,
            tick_lag: 0.5,
            world_time: Some(1.0),
            eye_id: 0,
            eye_step: [0.0, 0.0],
            eye_pixel: [0.0, 0.0],
            sight_flags: 0,
            edge_forget: Vec::new(),
            removed_atoms: Vec::new(),
            removed_screen: Vec::new(),
            pose_deltas: Vec::new(),
            atoms: vec![
                mk_turf(10, 18, 20),
                mk_turf(11, 20, 20),
                mk_obj(101, 18, 20, "EdgeCrate"),
                mk_obj(102, 20, 20, "CenterCrate"),
            ],
            screen: Vec::new(),
        };
        apply_ss14_view_packet(
            peer_id,
            &full_pkt,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        let crate_101_ent = sessions[&peer_id].entity_key_to_net[&SceneEntityKey::Atom(101)];
        assert!(sessions[&peer_id].atoms.contains_key(&102));

        // Delta 1: Eye pans 1 tile East to (21, 20) (visible x in [19..=23]).
        // Turf 10 at (18, 20) (with a plane-10 lighting_object vis_child!) and EdgeCrate 101 at (18, 20)
        // leave the view on the trailing west edge, while CenterCrate 102 is deleted inside the viewport.
        let mk_lit_turf = |id: u32, x: i32, y: i32, light_id: u32| {
            let app = Arc::new(build_ss14_app_data_from_value(
                u64::from(id) + 5000,
                json!({
                    "i": "room.dmi",
                    "s": "floor",
                    "o": [{"i": "room.dmi", "s": "light", "vi": light_id, "p": 10, "m": 0}]
                }),
            ));
            Arc::new(crate::net::Ss14AtomRowData {
                id,
                x,
                y,
                rank: 0,
                name: "LitFloor".into(),
                app,
                glide: 0.0,
                is_image: false,
                image_loc_id: None,
                image_anchor_x: 0.0,
                image_anchor_y: 0.0,
                image_mouse: None,
                image_loc_plane: None,
            })
        };
        // First upgrade turf 10 to a lit turf (carrying a vis_contents lighting_object) before panning east.
        let delta_lit_init = crate::net::Ss14ViewPacket {
            is_delta: true,
            cx: 20,
            cy: 20,
            cz: 1,
            rx: 2,
            ry: 2,
            tick_lag: 0.5,
            world_time: Some(1.5),
            eye_id: 0,
            eye_step: [0.0, 0.0],
            eye_pixel: [0.0, 0.0],
            sight_flags: 0,
            edge_forget: Vec::new(),
            removed_atoms: Vec::new(),
            removed_screen: Vec::new(),
            pose_deltas: Vec::new(),
            atoms: vec![mk_lit_turf(10, 18, 20, 9010)],
            screen: Vec::new(),
        };
        apply_ss14_view_packet(
            peer_id,
            &delta_lit_init,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        let light_9010_net = sessions[&peer_id].atoms[&10].cached.vis_children[0].net_entity;
        assert!(sessions[&peer_id].active_vis_entities.contains(&light_9010_net));

        let delta_pan = crate::net::Ss14ViewPacket {
            is_delta: true,
            cx: 21,
            cy: 20,
            cz: 1,
            rx: 2,
            ry: 2,
            tick_lag: 0.5,
            world_time: Some(2.0),
            eye_id: 0,
            eye_step: [0.0, 0.0],
            eye_pixel: [0.0, 0.0],
            sight_flags: 0,
            edge_forget: Vec::new(),
            removed_atoms: vec![10, 101, 102],
            removed_screen: Vec::new(),
            pose_deltas: Vec::new(),
            atoms: vec![mk_lit_turf(12, 23, 20, 9012)],
            screen: Vec::new(),
        };
        apply_ss14_view_packet(
            peer_id,
            &delta_pan,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        let light_9012_net = sessions[&peer_id].atoms[&12].cached.vis_children[0].net_entity;
        {
            let sess = &sessions[&peer_id];
            assert!(
                sess.trailing_turfs.contains_key(&(18, 20)),
                "trailing-edge turf (18,20) must be retained during glide"
            );
            assert!(
                sess.active_vis_entities.contains(&light_9010_net),
                "trailing-edge turf (18,20) MUST keep its lighting_object vis_child alive during glide"
            );
            assert!(
                sess.trailing_movables.contains_key(&101),
                "trailing-edge movable 101 must be retained during glide"
            );
            assert!(
                !sess.trailing_movables.contains_key(&102) && !sess.atoms.contains_key(&102),
                "in-view deleted movable 102 must be removed immediately, not buffered"
            );
        }

        // Delta 2: Eye steps 1 tile back West to (20, 20) -> EdgeCrate 101 and lit turf 10 re-enter view
        // and MUST reuse their live NetEntities cleanly while turf 12 moves to trailing_turfs with its light intact.
        let delta_back = crate::net::Ss14ViewPacket {
            is_delta: true,
            cx: 20,
            cy: 20,
            cz: 1,
            rx: 2,
            ry: 2,
            tick_lag: 0.5,
            world_time: Some(3.0),
            eye_id: 0,
            eye_step: [0.0, 0.0],
            eye_pixel: [0.0, 0.0],
            sight_flags: 0,
            edge_forget: Vec::new(),
            removed_atoms: vec![12],
            removed_screen: Vec::new(),
            pose_deltas: Vec::new(),
            atoms: vec![mk_lit_turf(10, 18, 20, 9010), mk_obj(101, 18, 20, "EdgeCrate")],
            screen: Vec::new(),
        };
        apply_ss14_view_packet(
            peer_id,
            &delta_back,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        {
            let sess = &sessions[&peer_id];
            assert!(
                !sess.trailing_turfs.contains_key(&(18, 20)),
                "re-entered turf (18,20) must leave trailing_turfs"
            );
            assert!(
                sess.active_vis_entities.contains(&light_9010_net),
                "re-entered lit turf (18,20) must keep its live lighting_object vis_child"
            );
            assert!(
                !sess.trailing_movables.contains_key(&101),
                "re-entered movable 101 must leave trailing_movables"
            );
            assert_eq!(
                sess.entity_key_to_net.get(&SceneEntityKey::Atom(101)).copied(),
                Some(crate_101_ent),
                "re-entered trailing movable must reuse its live NetEntity"
            );
            assert!(
                sess.trailing_turfs.contains_key(&(23, 20)),
                "newly departed east turf (23,20) must enter trailing_turfs"
            );
            assert!(
                sess.active_vis_entities.contains(&light_9012_net),
                "newly departed east turf (23,20) must retain its lighting_object vis_child"
            );
        }

        // Delta 3: edge_forget explicitly revokes (23, 20) — BOTH the trailing turf AND its lighting vis_child must be evicted.
        let delta_forget = crate::net::Ss14ViewPacket {
            is_delta: true,
            cx: 20,
            cy: 20,
            cz: 1,
            rx: 2,
            ry: 2,
            tick_lag: 0.5,
            world_time: Some(4.0),
            eye_id: 0,
            eye_step: [0.0, 0.0],
            eye_pixel: [0.0, 0.0],
            sight_flags: 0,
            edge_forget: vec![(23, 20)],
            removed_atoms: Vec::new(),
            removed_screen: Vec::new(),
            pose_deltas: Vec::new(),
            atoms: Vec::new(),
            screen: Vec::new(),
        };
        apply_ss14_view_packet(
            peer_id,
            &delta_forget,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert!(
            !sessions[&peer_id].trailing_turfs.contains_key(&(23, 20)),
            "edge_forget must immediately revoke trailing turf (23,20)"
        );
        assert!(
            !sessions[&peer_id].active_vis_entities.contains(&light_9012_net),
            "edge_forget must also release the revoked trailing turf's lighting_object vis_child"
        );

        // Delta 4: pan east again to repopulate trailing buffers, then cleanup_session must release
        // all live + trailing appearance refcounts cleanly.
        let delta_pan2 = crate::net::Ss14ViewPacket {
            is_delta: true,
            cx: 21,
            cy: 20,
            cz: 1,
            rx: 2,
            ry: 2,
            tick_lag: 0.5,
            world_time: Some(5.0),
            eye_id: 0,
            eye_step: [0.0, 0.0],
            eye_pixel: [0.0, 0.0],
            sight_flags: 0,
            edge_forget: Vec::new(),
            removed_atoms: vec![10, 101],
            removed_screen: Vec::new(),
            pose_deltas: Vec::new(),
            atoms: Vec::new(),
            screen: Vec::new(),
        };
        apply_ss14_view_packet(
            peer_id,
            &delta_pan2,
            &mut server,
            &mut sessions,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut shared_app_cache,
        );
        assert!(!sessions[&peer_id].trailing_turfs.is_empty());
        assert!(!sessions[&peer_id].trailing_movables.is_empty());

        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
        let _ = server.sweep_unused_appearances().unwrap();
        assert_eq!(
            server.appearances().len(),
            1,
            "cleanup_session must release all trailing and live appearance refcounts"
        );

        client.disconnect();
        server.shutdown();
    }

    #[test]
    fn scan_static_resources_unions_declared_walked_and_prewarmed_gags_deterministically() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        // 1. Declared resource + undeclared static .dmi / .ogg files found via directory walk
        std::fs::create_dir_all(root.join("icons/mob")).unwrap();
        std::fs::create_dir_all(root.join("sound")).unwrap();
        std::fs::write(root.join("icons/declared.dmi"), b"PNG-DECLARED").unwrap();
        std::fs::write(root.join("icons/mob/Undeclared.dmi"), b"PNG-UNDECLARED").unwrap();
        std::fs::write(root.join("sound/alarm.ogg"), b"OggS-ALARM").unwrap();

        // 2. Pre-warmed GAGS icons under tmp/gags/icons (.dmi and .png included, .json ignored)
        std::fs::create_dir_all(root.join("tmp/gags/icons")).unwrap();
        std::fs::write(root.join("tmp/gags/icons/jumpsuit_red.dmi"), b"PNG-GAGS-DMI").unwrap();
        std::fs::write(root.join("tmp/gags/icons/badge.png"), b"PNG-GAGS-PNG").unwrap();
        std::fs::write(root.join("tmp/gags/icons/meta.json"), b"{}").unwrap();

        // 3. Excluded directories (data/, .git/, node_modules/, other tmp/ subdirs) must be skipped
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("data/secret.dmi"), b"PNG-DATA-EXCLUDED").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/ignored.dmi"), b"PNG-GIT-EXCLUDED").unwrap();
        std::fs::create_dir_all(root.join("tmp/other")).unwrap();
        std::fs::write(root.join("tmp/other/scratch.dmi"), b"PNG-TMP-EXCLUDED").unwrap();

        let scanned = scan_static_resources(
            root,
            &[
                "icons/declared.dmi".into(),
                "icons/mob/undeclared.dmi".into(), // also declared in lowercase -> deduplicated cleanly
            ],
        );

        let paths: Vec<&str> = scanned.iter().map(|(_, p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "icons/declared.dmi",
                "icons/mob/undeclared.dmi",
                "sound/alarm.ogg",
                "tmp/gags/icons/badge.png",
                "tmp/gags/icons/jumpsuit_red.dmi",
            ],
            "scan_static_resources must union declared + walked + tmp/gags/icons in sorted order"
        );
        // Sequential deterministic 1..=N IDs
        let ids: Vec<u32> = scanned.iter().map(|(id, _, _)| *id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5]);
        // Second scan produces identical deterministic output
        let scanned2 = scan_static_resources(root, &["icons/declared.dmi".into()]);
        assert_eq!(scanned, scanned2);
    }

    #[test]
    fn build_row_animations_clears_parallel_flag_on_subsequent_steps_only() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);

        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();

        let base_app = DreamAppearance::default();
        // Track 0: non-parallel, 2 steps (step 1 erroneously carries ANIMATION_PARALLEL (4) | ANIMATION_LINEAR_TRANSFORM (2))
        // Track 1: parallel=true, 2 steps (step 0 must preserve/set ANIMATION_PARALLEL (4);
        //          step 1 must clear ANIMATION_PARALLEL (4) while preserving other flag bits like 2)
        let app_obj = json!({
            "an": [
                {
                    "l": 1,
                    "s": 10.0,
                    "st": [
                        {"t": 2, "v": [["a", 255, 128]]},
                        {"t": 3, "f": 6, "v": [["a", 128, 0]]}
                    ]
                },
                {
                    "l": 1,
                    "parallel": true,
                    "s": 10.0,
                    "st": [
                        {"t": 1, "f": 2, "v": [["x", 0, 8]]},
                        {"t": 2, "f": 6, "v": [["x", 8, 0]]}
                    ]
                }
            ]
        });

        let mut anim_held = Vec::new();
        let mut events = Vec::new();
        let _start_app = build_row_animations(
            &mut server,
            &rsc_ctx,
            &mut missing,
            &mut dyn_cache,
            &base_app,
            &app_obj,
            (0.0, 0.0),
            Some(10.0),
            true,
            &mut anim_held,
            &mut events,
        );

        assert_eq!(events.len(), 4);
        // Track 0, step 0: base start
        assert!(!events[0].chain_anim);
        assert_eq!(events[0].flags & 4, 0);
        // Track 0, step 1: chains sequentially, ANIMATION_PARALLEL cleared, ANIMATION_LINEAR_TRANSFORM preserved
        assert!(events[1].chain_anim);
        assert_eq!(events[1].flags & 4, 0, "step_idx > 0 must clear ANIMATION_PARALLEL (4)");
        assert_eq!(events[1].flags & 2, 2, "step_idx > 0 must preserve non-parallel flags");
        // Track 1, step 0: starts in parallel with Track 0
        assert!(events[2].chain_anim);
        assert_ne!(events[2].flags & 4, 0, "step_idx == 0 of parallel track must preserve ANIMATION_PARALLEL (4)");
        assert_eq!(events[2].flags & 2, 2, "step_idx == 0 must preserve existing flags");
        // Track 1, step 1: chains sequentially after Track 1 step 0, ANIMATION_PARALLEL cleared
        assert!(events[3].chain_anim);
        assert_eq!(events[3].flags & 4, 0, "step_idx > 0 of parallel track must clear ANIMATION_PARALLEL (4)");
        assert_eq!(events[3].flags & 2, 2, "step_idx > 0 of parallel track must preserve non-parallel flags");

        for id in anim_held {
            server.release_appearance(id);
        }
        server.shutdown();
    }

    #[test]
    fn parse_browse_options_extracts_tgui_chrome_flags() {
        let opts = "window=tgui-window-1;file=tgui-window-1.html;can_minimize=0;auto_format=0;titlebar=0;can_resize=0;size=400x600";
        let parsed = parse_browse_options(opts);
        assert_eq!(parsed.window.as_deref(), Some("tgui-window-1"));
        assert_eq!(parsed.file.as_deref(), Some("tgui-window-1.html"));
        assert_eq!(parsed.size, (400, 600));
        assert!(!parsed.display_zero);
        assert_eq!(parsed.titlebar, Some(false));
        assert_eq!(parsed.can_resize, Some(false));
        assert_eq!(parsed.can_minimize, Some(false));
        assert_eq!(parsed.can_close, None);
        assert_eq!(parsed.statusbar, None);
        assert_eq!(parsed.title, None);
        assert_eq!(
            build_browse_chrome_winset(&parsed).as_deref(),
            Some("titlebar=false;can-resize=false;can-minimize=false")
        );

        let quoted = "window=notes;titlebar=true;can-resize=1;can-close=false;statusbar=0;title=\"Log; \\\"Admin\\\"\"";
        let parsed_quoted = parse_browse_options(quoted);
        assert_eq!(parsed_quoted.window.as_deref(), Some("notes"));
        assert_eq!(parsed_quoted.titlebar, Some(true));
        assert_eq!(parsed_quoted.can_resize, Some(true));
        assert_eq!(parsed_quoted.can_close, Some(false));
        assert_eq!(parsed_quoted.statusbar, Some(false));
        assert_eq!(parsed_quoted.title.as_deref(), Some("Log; \"Admin\""));
        assert_eq!(
            build_browse_chrome_winset(&parsed_quoted).as_deref(),
            Some("titlebar=true;can-resize=true;can-close=false;statusbar=false;title=\"Log%3B \\\"Admin\\\"\"")
        );
    }

    #[test]
    fn rewrite_ss14_inline_icons_rewrites_maptext_icons_and_borrows_plain_text() {
        use crate::icons::{INLINE_ICON_HEAD, INLINE_ICON_TAIL};

        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let gen_dir = dir.path().join("data/dmrun-rsc");
        std::fs::create_dir_all(&gen_dir).unwrap();
        let lmb_rel = "data/dmrun-rsc/icon-lmb.dmi";
        let rmb_rel = "data/dmrun-rsc/icon-rmb.dmi";
        std::fs::write(dir.path().join(lmb_rel), b"PNG-LMB-HINT").unwrap();
        std::fs::write(dir.path().join(rmb_rel), b"PNG-RMB-HINT").unwrap();

        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let mut missing = HashSet::new();
        let mut dyn_cache = DynamicIconCache::new();
        let rsc_cache = empty_rsc_cache();
        let web_icons = empty_web_icons();
        let rsc_ctx = test_rsc_ctx(dir.path(), &rsc_cache, &web_icons);

        // 1. Plain maptext without inline icon tags takes the zero-allocation Cow::Borrowed fast path.
        let plain = "<span class='context' style='text-align: center'>空气锁</span>";
        let plain_out =
            rewrite_ss14_inline_icons(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, plain);
        assert!(
            matches!(plain_out, std::borrow::Cow::Borrowed(s) if std::ptr::eq(s, plain)),
            "non-icon maptext must borrow input with zero allocation"
        );

        // 2. Inline icon tags resolve via resolve_icon_resource and rewrite to <img rsc="ID">.
        let with_icons = format!(
            "<span class='subcontext'>{INLINE_ICON_HEAD}{lmb_rel}{INLINE_ICON_TAIL} 打开 | {INLINE_ICON_HEAD}{rmb_rel}{INLINE_ICON_TAIL} 关闭 | {INLINE_ICON_HEAD}{lmb_rel}{INLINE_ICON_TAIL} 再次<br></span>"
        );
        let rewritten = rewrite_ss14_inline_icons(
            &mut server,
            &rsc_ctx,
            &mut missing,
            &mut dyn_cache,
            &with_icons,
        );
        let lmb_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, lmb_rel)
                .expect("lmb icon must resolve");
        let rmb_id =
            resolve_icon_resource(&mut server, &rsc_ctx, &mut missing, &mut dyn_cache, rmb_rel)
                .expect("rmb icon must resolve");
        assert!(lmb_id > 0 && rmb_id > 0 && lmb_id != rmb_id);
        assert_eq!(
            rewritten.as_ref(),
            format!(
                "<span class='subcontext'><img rsc=\"{lmb_id}\"> 打开 | <img rsc=\"{rmb_id}\"> 关闭 | <img rsc=\"{lmb_id}\"> 再次<br></span>"
            )
        );

        // 3. Unresolved icon path and unclosed tag remain intact without panicking.
        let missing_tag = format!("{INLINE_ICON_HEAD}data/dmrun-rsc/missing.dmi{INLINE_ICON_TAIL}");
        let unresolved = format!("prefix {missing_tag} mid {INLINE_ICON_HEAD}unclosed");
        let unresolved_out = rewrite_ss14_inline_icons(
            &mut server,
            &rsc_ctx,
            &mut missing,
            &mut dyn_cache,
            &unresolved,
        );
        assert_eq!(unresolved_out.as_ref(), unresolved);

        // 4. End-to-end convert_appearance_json rewrites app.maptext inline icons.
        let catalog = WorldVerbCatalog::default();
        let mut held = Vec::new();
        let app_json = json!({
            "mt": with_icons,
            "mw": 480,
            "mh": 480,
            "mx": 0,
            "my": -1,
        });
        let app = convert_appearance_json(
            &mut server,
            &rsc_ctx,
            &catalog,
            &mut missing,
            &mut dyn_cache,
            &mut held,
            None,
            "screentip",
            &app_json,
            0.0,
            (32, 32),
            true,
            false,
            None,
            0,
        );
        assert_eq!(
            app.maptext.as_deref(),
            Some(
                format!(
                    "<span class='subcontext'><img rsc=\"{lmb_id}\"> 打开 | <img rsc=\"{rmb_id}\"> 关闭 | <img rsc=\"{lmb_id}\"> 再次<br></span>"
                )
                .as_str()
            )
        );

        server.shutdown();
    }
}
