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
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use dmrun_ss14::http::{AuthMode, Ss14StatusSnapshot};
use dmrun_ss14::hub::DEFAULT_AUTH_URL;
use dmrun_ss14::lidgren::PeerId;
use dmrun_ss14::netser::NetSerWriter;
use dmrun_ss14::opendream::{
    dream_value_type, sight_flags, ClickParams, ClientObjectRefType, ClientObjectReference,
    DreamAppearance, DreamMobSightComponentState, FlickEvent, HorizontalAnchor, MsgAlert,
    MsgBrowse, MsgOutput, MsgPrompt, MsgPromptList, MsgSound, MsgUpdateClientInfo,
    MsgUpdateStatPanels, PromptValue, SceneAtom, SceneScreenObject, ScreenLocation, SoundFormat,
    StatPanelLine, VerbAccessibility, VerbArg, VerbArgValue, VerbInfo, VerticalAnchor,
    FIRST_DYNAMIC_NET_ENTITY, IDENTITY_COLOR_MATRIX, IDENTITY_TRANSFORM, MAX_VIEW_DIMENSION,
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
use crate::net::{CachedFile, Login, NetEvent, WsOut, WsPayload, CLOSE};

/// Maximum single file size preloaded into the static HTTP ACZ manifest (16 MiB).
const MAX_STATIC_RSC_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum aggregate byte budget for static HTTP ACZ preloading (512 MiB).
const MAX_STATIC_RSC_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum on-demand dynamic resource size served over `MsgResource` (16 MiB).
const MAX_DYNAMIC_RSC_BYTES: u64 = 16 * 1024 * 1024;
/// Interval between background appearance refcount GC sweeps.
const APPEARANCE_GC_INTERVAL: Duration = Duration::from_secs(5);
/// Idle poll sleep inside the SS14 I/O thread.
const LOOP_IDLE_SLEEP: Duration = Duration::from_millis(5);
/// Default open-browser window dimensions when `browse()` omits `size=WxH`.
const DEFAULT_BROWSE_SIZE: (u16, u16) = (640, 480);

// ============================================================================
// Configuration & CLI Helpers
// ============================================================================

/// Parsed CLI/env configuration for the opt-in `--ss14` listener.
#[derive(Clone, Debug)]
pub(crate) struct Ss14CliConfig {
    pub port: u16,
    pub client_pack: PathBuf,
    pub auth_mode: AuthMode,
    pub auth_server_url: String,
    pub hub_urls: Vec<String>,
    pub public_address: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub preload_rsc: bool,
    pub tags: Vec<String>,
    pub desc: String,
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
    pub rsc_cache: Arc<Mutex<crate::fast::HashMap<String, crate::fast::HashMap<String, CachedFile>>>>,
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
                .entry(display_key)
                .and_modify(|existing| {
                    if existing.arguments.is_empty() && !info.arguments.is_empty() {
                        *existing = info.clone();
                    }
                })
                .or_insert_with(|| info.clone());
        }
        if !proc_key.is_empty() {
            catalog
                .by_key
                .entry(proc_key)
                .and_modify(|existing| {
                    if existing.arguments.is_empty() && !info.arguments.is_empty() {
                        *existing = info.clone();
                    }
                })
                .or_insert_with(|| info.clone());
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

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PersistedAccountEntry {
    ckey: String,
    key: String,
    computer_id: String,
    last_username: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedAccountFile {
    version: u32,
    accounts: BTreeMap<String, PersistedAccountEntry>,
}

/// Persistent mapping from SS14 account UUIDs to stable BYOND `ckey`s and
/// 10-digit `computer_id`s, written atomically via temp file + rename.
struct Ss14AccountStore {
    path: PathBuf,
    entries: BTreeMap<String, PersistedAccountEntry>,
    ckey_owners: HashMap<String, String>,
    save_seq: u64,
}

impl Ss14AccountStore {
    fn open(data_dir: &Path) -> Result<Self> {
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
                    ckey_owners.insert(entry.ckey.clone(), uid.clone());
                    entries.insert(uid, entry);
                }
            }
        }
        Ok(Self {
            path,
            entries,
            ckey_owners,
            save_seq: 0,
        })
    }

    /// Resolve `(display_key, ckey, computer_id)` for a joining SS14 session.
    /// Authenticated accounts are persisted atomically; guest sessions receive
    /// deterministic ephemeral identities without polluting the store.
    fn resolve_identity(
        &mut self,
        user_id: Uuid,
        username: &str,
        auth_verified: bool,
    ) -> (String, String, String) {
        let cid = deterministic_computer_id(user_id);
        let uid_str = user_id.to_string();

        if !auth_verified {
            let base = sanitize_ckey(username);
            let ckey = if base.is_empty() {
                format!("guest{}", &user_id.simple().to_string()[..8])
            } else {
                base
            };
            let display_key = sanitize_display_key(username, &ckey);
            return (display_key, ckey, cid);
        }

        if let Some(existing) = self.entries.get_mut(&uid_str) {
            let mut dirty = false;
            if existing.last_username != username {
                existing.last_username = username.to_string();
                dirty = true;
            }
            let out = (
                existing.key.clone(),
                existing.ckey.clone(),
                existing.computer_id.clone(),
            );
            if dirty {
                let _ = self.save_atomic();
            }
            return out;
        }

        let base = sanitize_ckey(username);
        let base_ckey = if base.is_empty() {
            format!("ss14{}", &user_id.simple().to_string()[..8])
        } else {
            base
        };

        let mut ckey = base_ckey.clone();
        let mut suffix = 2u32;
        while self.ckey_owners.contains_key(&ckey) {
            ckey = format!("{base_ckey}{suffix}");
            suffix = suffix.saturating_add(1);
        }

        let display_key = if ckey == base_ckey {
            sanitize_display_key(username, &ckey)
        } else {
            ckey.clone()
        };

        let entry = PersistedAccountEntry {
            ckey: ckey.clone(),
            key: display_key.clone(),
            computer_id: cid.clone(),
            last_username: username.to_string(),
        };
        self.ckey_owners.insert(ckey.clone(), uid_str.clone());
        self.entries.insert(uid_str, entry);
        if let Err(e) = self.save_atomic() {
            eprintln!("[ss14] warning: failed to save account store {}: {e:#}", self.path.display());
        }
        (display_key, ckey, cid)
    }

    fn save_atomic(&mut self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create SS14 data dir {}", parent.display()))?;
        }
        self.save_seq = self.save_seq.wrapping_add(1);
        let tmp_name = format!(
            ".ss14_accounts.json.tmp.{}.{}",
            std::process::id(),
            self.save_seq
        );
        let tmp_path = self
            .path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(tmp_name);
        let doc = PersistedAccountFile {
            version: 1,
            accounts: self.entries.clone(),
        };
        let payload = serde_json::to_vec_pretty(&doc)?;
        std::fs::write(&tmp_path, payload)
            .with_context(|| format!("write temporary account store {}", tmp_path.display()))?;
        std::fs::rename(&tmp_path, &self.path).with_context(|| {
            format!(
                "atomically rename {} -> {}",
                tmp_path.display(),
                self.path.display()
            )
        })?;
        Ok(())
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

/// Scan declared DM resources (or bounded fallback walk of `rsc_root`) for static
/// `.dmi`, `.ogg`, `.wav`, and `.png` files and assign deterministic `1..=N` IDs
/// for zero-UDP HTTP Zstd ACZ preloading under `Rsc/<id>`.
fn scan_static_resources(
    rsc_root: &Path,
    declared_resources: &[String],
) -> Vec<(u32, String, Vec<u8>)> {
    // Map lowercase lookup key -> original disk-case relative path so case-sensitive
    // Linux filesystems resolve mixed-case DM resources cleanly.
    let mut candidates: BTreeMap<String, String> = BTreeMap::new();
    for raw in declared_resources {
        let rel = sanitize_dm_asset_rel_path(raw);
        let norm = rel.to_ascii_lowercase();
        if !norm.is_empty() && is_preloadable_static_ext(&norm) {
            candidates.entry(norm).or_insert(rel);
        }
    }
    if candidates.is_empty() {
        walk_static_rsc_dir(rsc_root, rsc_root, 0, &mut candidates);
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
    if depth > 6 || out.len() >= 16_384 {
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
                    out.entry(norm).or_insert(raw_rel);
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

fn read_rsc_bytes(rsc_root: &Path, rel: &str) -> Option<Vec<u8>> {
    let path = crate::net::safe_join(rsc_root, rel, true)
        .or_else(|| {
            let joined = rsc_root.join(rel);
            (joined.is_file() && joined.starts_with(rsc_root)).then_some(joined)
        })
        .or_else(|| {
            // Runtime-generated `/icon` DMI files are written under `data/dmrun-rsc/`
            // relative to the process working directory.
            if rel.starts_with("data/dmrun-rsc/") && !rel.contains("..") {
                let p = PathBuf::from(rel);
                p.is_file().then_some(p)
            } else {
                None
            }
        })?;
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_DYNAMIC_RSC_BYTES {
        return None;
    }
    std::fs::read(&path).ok()
}

fn read_rsc_bytes_preserving_case(rsc_root: &Path, raw_rel: &str, norm: &str) -> Option<Vec<u8>> {
    read_rsc_bytes(rsc_root, raw_rel)
        .or_else(|| (raw_rel != norm).then(|| read_rsc_bytes(rsc_root, norm)).flatten())
}

fn resolve_icon_resource(
    server: &mut Ss14Server,
    rsc_root: &Path,
    missing: &mut HashSet<String>,
    raw_path: &str,
) -> Option<i32> {
    let raw_rel = sanitize_dm_asset_rel_path(raw_path);
    let norm = normalize_dm_asset_path(raw_path);
    if norm.is_empty() {
        return None;
    }
    if let Some(id) = server.resources().lookup_path(&norm) {
        return Some(id as i32);
    }
    if missing.contains(&norm) {
        return None;
    }
    if let Some(bytes) = read_rsc_bytes_preserving_case(rsc_root, &raw_rel, &norm) {
        let id = server.register_dynamic_resource(Some(&norm), bytes);
        return Some(id as i32);
    }
    missing.insert(norm);
    None
}

fn resolve_sound_resource(
    server: &mut Ss14Server,
    rsc_root: &Path,
    missing: &mut HashSet<String>,
    raw_path: &str,
) -> Option<(i32, SoundFormat)> {
    let raw_rel = sanitize_dm_asset_rel_path(raw_path);
    let norm = normalize_dm_asset_path(raw_path);
    if norm.is_empty() {
        return None;
    }
    let ext = norm
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "ogg" => {
            if let Some(id) = server.resources().lookup_path(&norm) {
                return Some((id as i32, SoundFormat::Ogg));
            }
            if missing.contains(&norm) {
                return None;
            }
            let Some(bytes) = read_rsc_bytes_preserving_case(rsc_root, &raw_rel, &norm) else {
                missing.insert(norm);
                return None;
            };
            let id = server.register_dynamic_resource(Some(&norm), bytes);
            Some((id as i32, SoundFormat::Ogg))
        }
        "wav" => {
            if let Some(id) = server.resources().lookup_path(&norm) {
                return Some((id as i32, SoundFormat::Wav));
            }
            if missing.contains(&norm) {
                return None;
            }
            let Some(bytes) = read_rsc_bytes_preserving_case(rsc_root, &raw_rel, &norm) else {
                missing.insert(norm);
                return None;
            };
            let id = server.register_dynamic_resource(Some(&norm), bytes);
            Some((id as i32, SoundFormat::Wav))
        }
        _ => {
            // Transcode MP3 / FLAC / other Symphonia-supported audio once to PCM WAV.
            let cache_key = format!("__wav__/{norm}");
            if let Some(id) = server.resources().lookup_path(&cache_key) {
                return Some((id as i32, SoundFormat::Wav));
            }
            if missing.contains(&cache_key) {
                return None;
            }
            let Some(raw_bytes) = read_rsc_bytes_preserving_case(rsc_root, &raw_rel, &norm) else {
                missing.insert(cache_key);
                return None;
            };
            let hint = (!ext.is_empty()).then_some(ext.as_str());
            match crate::rustg_sound::decode_to_pcm_wav(&raw_bytes, hint) {
                Ok(wav) => {
                    let id = server.register_dynamic_resource(Some(&cache_key), wav);
                    Some((id as i32, SoundFormat::Wav))
                }
                Err(e) => {
                    eprintln!("[ss14] sound transcode failed for '{norm}': {e}");
                    missing.insert(cache_key);
                    None
                }
            }
        }
    }
}

// ============================================================================
// BYOND screen_loc Parser -> OpenDream ScreenLocation
// ============================================================================

/// Parse a BYOND `screen_loc` string (e.g. `"WEST+1:4,SOUTH+2:-3"`, `"CENTER"`,
/// `"SOUTH,WEST"`, `"WEST+0.5,SOUTH+0.5"`, `"1,1 to 15,15"`, `"map:CENTER"`)
/// into an OpenDream [`ScreenLocation`].
pub(crate) fn parse_screen_loc(raw: &str) -> Option<ScreenLocation> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (map_control, body) = split_screen_map_prefix(trimmed);
    let (start_str, end_str) = split_screen_to(body);
    let mut loc = parse_screen_point(start_str)?;
    loc.map_control = map_control.map(ToOwned::to_owned);
    if let Some(end) = end_str {
        if let Some(mut end_loc) = parse_screen_point(end) {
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

fn parse_screen_point(s: &str) -> Option<ScreenLocation> {
    if let Some((raw_first, raw_second)) = s.split_once(',') {
        if raw_second.contains(',') {
            return None;
        }
        let mut loc = ScreenLocation::default();
        let swapped_axis = parse_screen_loc_coordinate(&mut loc, raw_first, true)?;
        parse_screen_loc_coordinate(&mut loc, raw_second, swapped_axis)?;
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
/// - Fractional tile offsets are split into floor tile + `((total - floor) * 32.0) as i32` pixels.
///
/// Returns `Some(true)` if the coordinate wrote to the opposite axis from `is_horizontal`.
fn parse_screen_loc_coordinate(
    loc: &mut ScreenLocation,
    coordinate: &str,
    is_horizontal: bool,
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
    let extra_px = ((coordinate_result - coordinate_result.floor()) * 32.0) as i32;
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

            let (min_x, max_x) = if x1 <= x2 { (x1, x2) } else { (x2, x1) };
            let (min_y, max_y) = if y1 <= y2 { (y1, y2) } else { (y2, y1) };

            loc.horizontal_anchor = HorizontalAnchor::West;
            loc.vertical_anchor = VerticalAnchor::South;
            loc.x = min_x;
            loc.y = min_y;

            end.horizontal_anchor = HorizontalAnchor::West;
            end.vertical_anchor = VerticalAnchor::South;
            end.x = max_x;
            end.y = max_y;
        }
    }
    loc
}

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
    rsc_root: &Path,
    missing: &mut HashSet<String>,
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
        .and_then(|p| resolve_icon_resource(server, rsc_root, missing, p))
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
                    let tf = |i: usize| json_num_f32(a.get(i)).unwrap_or(0.0);
                    [tf(0), -tf(1), -tf(3), tf(4), tf(2), tf(5)]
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

/// Recursively convert a DMRun JSON appearance object into an OpenDream [`DreamAppearance`],
/// interning nested overlays and underlays first and recording all interned IDs in `held`.
#[allow(clippy::too_many_arguments)]
fn convert_appearance_json(
    server: &mut Ss14Server,
    rsc_root: &Path,
    missing: &mut HashSet<String>,
    held: &mut Vec<u32>,
    name: &str,
    obj: &Json,
    glide_20hz: f32,
    depth: u8,
) -> DreamAppearance {
    let mut app = DreamAppearance {
        name: name.to_string(),
        glide_size: if glide_20hz > 0.0 { glide_20hz } else { 0.0 },
        // `appearance.rs` omits `"p"` when `plane == 0.0` at `depth == 0`, while at
        // `depth > 0` it emits `"p": 0` explicitly and omits `"p"` for `FLOAT_PLANE`.
        plane: if depth == 0 { 0 } else { -32767 },
        ..DreamAppearance::default()
    };
    let Some(map) = obj.as_object() else {
        return app;
    };

    if let Some(icon_path) = map.get("i").and_then(Json::as_str) {
        app.icon = resolve_icon_resource(server, rsc_root, missing, icon_path);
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
    }
    if let Some(dp) = json_num_i32(map.get("dp")) {
        app.mouse_drag_pointer = dp;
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
            app.maptext = Some(mt.to_string());
        }
    }
    let mw = json_num_i32(map.get("mw")).unwrap_or(32);
    let mh = json_num_i32(map.get("mh")).unwrap_or(32);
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

    if let Some(filters) = map
        .get("filters")
        .or_else(|| map.get("flt"))
        .and_then(Json::as_array)
    {
        app.filters.reserve(filters.len());
        for flt in filters {
            if let Some(blob) = encode_dream_filter_json(server, rsc_root, missing, flt) {
                app.filters.push(blob);
            }
        }
    }

    if depth < 4 {
        if let Some(overlays) = map.get("o").and_then(Json::as_array) {
            app.overlays.reserve(overlays.len());
            for child in overlays {
                let child_app = convert_appearance_json(
                    server,
                    rsc_root,
                    missing,
                    held,
                    "",
                    child,
                    0.0,
                    depth + 1,
                );
                let id = server.intern_appearance(child_app);
                held.push(id);
                app.overlays.push(id);
            }
        }
        if let Some(underlays) = map.get("u").and_then(Json::as_array) {
            app.underlays.reserve(underlays.len());
            for child in underlays {
                let child_app = convert_appearance_json(
                    server,
                    rsc_root,
                    missing,
                    held,
                    "",
                    child,
                    0.0,
                    depth + 1,
                );
                let id = server.intern_appearance(child_app);
                held.push(id);
                app.underlays.push(id);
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
                        rsc_root,
                        missing,
                        held,
                        "",
                        item,
                        0.0,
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

// ============================================================================
// Per-Client View & Session State
// ============================================================================

#[derive(Clone, Debug)]
struct RawAtomRow {
    id: u32,
    x: i32,
    y: i32,
    rank: u8,
    name: String,
    app: Json,
    glide: f32,
    is_image: bool,
}

#[derive(Clone, Debug)]
struct RawScreenRow {
    id: u32,
    screen_loc: String,
    name: String,
    app: Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SceneEntityKey {
    Atom(u32),
    Screen(u32),
}

#[derive(Clone, Debug)]
enum PendingPromptKind {
    Prompt {
        dm_id: u64,
        kind: String,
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
    atom_order: Vec<u32>,
    screen: HashMap<u32, RawScreenRow>,
    screen_order: Vec<u32>,

    turf_coords_to_obj: HashMap<(i32, i32, i32), u32>,
    active_turf_coords: HashSet<(i32, i32)>,

    entity_key_to_net: HashMap<SceneEntityKey, i32>,
    net_entity_to_obj: HashMap<i32, u32>,
    next_net_entity: i32,

    held_appearances: Vec<u32>,
    last_cz: i32,
    last_eye_dm_id: u32,
    icon_size: (i32, i32),
    last_view: (i32, i32),
    show_popup_menus: bool,

    pending_prompts: HashMap<i32, PendingPromptKind>,
    next_prompt_id: i32,

    repeating_verbs: HashMap<i32, String>,
    repeating_commands: HashSet<String>,
    skipped_winset_controls: HashSet<String>,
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
            atom_order: Vec::new(),
            screen: HashMap::new(),
            screen_order: Vec::new(),
            turf_coords_to_obj: HashMap::new(),
            active_turf_coords: HashSet::new(),
            entity_key_to_net: HashMap::new(),
            net_entity_to_obj: HashMap::new(),
            next_net_entity: FIRST_DYNAMIC_NET_ENTITY, // 1..9999 reserved for Map/Grid/Eye infra entities
            held_appearances: Vec::new(),
            last_cz: 1,
            last_eye_dm_id: 0,
            icon_size,
            last_view: default_view,
            show_popup_menus: true,
            pending_prompts: HashMap::new(),
            next_prompt_id: 1,
            repeating_verbs: HashMap::new(),
            repeating_commands: HashSet::new(),
            skipped_winset_controls: HashSet::new(),
        }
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
                if r.entity == 3 && self.last_eye_dm_id != 0 {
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
}

fn parse_atom_row(val: &Json) -> Option<RawAtomRow> {
    let arr = val.as_array()?;
    if arr.len() < 6 {
        return None;
    }
    let id = u32::try_from(arr[0].as_u64()?).ok()?;
    let x = arr[1].as_i64()? as i32;
    let y = arr[2].as_i64()? as i32;
    let rank = arr[3].as_u64().unwrap_or(1) as u8;
    let name = arr[4].as_str().unwrap_or("").to_string();
    let app = arr[5].clone();
    let glide = arr.get(6).and_then(Json::as_f64).unwrap_or(0.0) as f32;
    let is_image = arr.len() >= 8;
    Some(RawAtomRow {
        id,
        x,
        y,
        rank,
        name,
        app,
        glide,
        is_image,
    })
}

fn parse_screen_row(val: &Json) -> Option<RawScreenRow> {
    let arr = val.as_array()?;
    if arr.len() < 4 {
        return None;
    }
    let id = u32::try_from(arr[0].as_u64()?).ok()?;
    let screen_loc = arr[1].as_str().unwrap_or("").to_string();
    let name = arr[2].as_str().unwrap_or("").to_string();
    let app = arr[3].clone();
    Some(RawScreenRow {
        id,
        screen_loc,
        name,
        app,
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
    let account_store = Ss14AccountStore::open(&data_dir)?;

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
    let rsc_cache = cfg.rsc_cache;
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
                rsc_cache,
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

#[allow(clippy::too_many_arguments)]
fn run_bridge_loop(
    mut server: Ss14Server,
    mut account_store: Ss14AccountStore,
    rsc_root: PathBuf,
    rsc_cache: Arc<Mutex<crate::fast::HashMap<String, crate::fast::HashMap<String, CachedFile>>>>,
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
    let mut last_tick = Instant::now();
    let mut last_gc = Instant::now();

    while !stop.load(Ordering::Acquire) {
        let mut did_work = false;

        // 1. Poll Lidgren UDP packets & completed auth verifications
        let events = server.poll();
        if !events.is_empty() {
            did_work = true;
            for ev in events {
                handle_ss14_client_event(
                    ev,
                    &mut server,
                    &mut account_store,
                    &mut sessions,
                    &net_tx,
                    &next_conn,
                    icon_size,
                    default_view,
                );
            }
        }

        // 2. Drain outbound DMRun payloads for every active SS14 client
        let peer_ids: Vec<PeerId> = sessions.keys().copied().collect();
        let mut disconnected_peers: Vec<(PeerId, &'static str)> = Vec::new();
        for peer_id in peer_ids {
            let mut batch: Vec<WsPayload> = Vec::new();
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
                for payload in batch {
                    let should_close = handle_dmrun_outbound_payload(
                        peer_id,
                        payload,
                        &mut server,
                        &mut sessions,
                        &rsc_root,
                        &rsc_cache,
                        &verb_catalog,
                        &net_tx,
                        &mut missing_resources,
                    );
                    if should_close {
                        closed = true;
                        break;
                    }
                }
            }
            if closed {
                disconnected_peers.push((peer_id, "Disconnected by server"));
            }
        }

        for (peer_id, reason) in disconnected_peers {
            cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, false);
            server.disconnect_peer(peer_id, reason);
        }

        // 3. Emit repeating held commands & flush ECS MsgState diffs at tick cadence
        let now = Instant::now();
        if now.saturating_duration_since(last_tick) >= tick_interval {
            last_tick = now;
            for session in sessions.values() {
                for name in session.repeating_verbs.values() {
                    emit_verb_to_dmrun(session.conn, name, &[], &net_tx);
                }
                for cmd in &session.repeating_commands {
                    emit_command_text_to_dmrun(session.conn, cmd, &net_tx);
                }
            }
            match server.flush_all_states() {
                Ok(n) if n > 0 => did_work = true,
                Ok(_) => {}
                Err(e) => eprintln!("[ss14] flush_all_states error: {e:#}"),
            }
        }

        // 4. Periodic appearance refcount GC sweep
        if now.saturating_duration_since(last_gc) >= APPEARANCE_GC_INTERVAL {
            last_gc = now;
            if let Err(e) = server.sweep_unused_appearances() {
                eprintln!("[ss14] sweep_unused_appearances error: {e:#}");
            }
        }

        if !did_work {
            thread::sleep(LOOP_IDLE_SLEEP);
        }
    }

    // Graceful shutdown: notify DMRun world of any remaining peers before closing server.
    let remaining: Vec<PeerId> = sessions.keys().copied().collect();
    for peer_id in remaining {
        cleanup_session(peer_id, &mut server, &mut sessions, &net_tx, true);
    }
    server.shutdown();
}

fn cleanup_session(
    peer_id: PeerId,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    net_tx: &Sender<NetEvent>,
    send_disconnect_to_vm: bool,
) {
    if let Some(session) = sessions.remove(&peer_id) {
        for id in session.held_appearances {
            server.release_appearance(id);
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
            let out = WsOut::from_ss14(tx, true);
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
                PendingPromptKind::Prompt { dm_id, kind } => {
                    let json_val = prompt_value_to_dmrun_json(&value, &kind);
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
            let Some(session) = sessions.get(&peer_id) else {
                return;
            };
            let Some(dm_id) = session.resolve_client_ref(&event.clicked_atom) else {
                return;
            };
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
            // DMRun's `mouse_drop` requires an established `mouse_down` record on the client.
            let down = build_mouse_json("mouse_down", src_id, params).to_string();
            let drop_msg = build_mouse_json("mouse_drop", over_id, params).to_string();
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text: down,
            });
            let _ = net_tx.send(NetEvent::Input {
                conn: session.conn,
                text: drop_msg,
            });
        }
        Ss14ClientEvent::StatClicked { peer_id, event } => {
            let Some(session) = sessions.get(&peer_id) else {
                return;
            };
            if let Some(dm_id) = parse_atom_ref_id(&event.atom_ref) {
                let text = json!({ "t": "stat_click", "id": dm_id }).to_string();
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
                emit_verb_to_dmrun(session.conn, &name, &event.arguments, net_tx);
            }
        }
        Ss14ClientEvent::RegisterRepeatVerb {
            peer_id,
            event,
            verb_name,
        } => {
            if let (Some(session), Some(name)) = (sessions.get_mut(&peer_id), verb_name) {
                emit_verb_to_dmrun(session.conn, &name, &[], net_tx);
                session.repeating_verbs.insert(event.verb_id, name);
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
        obj["sl"] = Json::String(format_screen_loc(sl));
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

fn emit_verb_to_dmrun(
    conn: u64,
    verb_name: &str,
    args: &[VerbArgValue],
    net_tx: &Sender<NetEvent>,
) {
    let cmd_name = verb_name.trim().replace(' ', "-");
    if args.is_empty() {
        if let Some(dir) = direction_for_verb(&cmd_name) {
            let text = json!({ "t": "move", "dir": dir }).to_string();
            let _ = net_tx.send(NetEvent::Input { conn, text });
            return;
        }
    }
    let mut line = cmd_name;
    for arg in args {
        let formatted = format_verb_arg(arg);
        line.push(' ');
        line.push_str(&formatted);
    }
    emit_command_text_to_dmrun(conn, &line, net_tx);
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

fn format_verb_arg(arg: &VerbArgValue) -> String {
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
        VerbArgValue::ObjectRef(r) => format!("[0x{:x}]", r.entity as u32),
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
    if controls.len() == 1 && props.len() == 1 && !raw.contains('=') {
        map.insert(
            format!("{}.{}", controls[0], props[0]),
            Json::String(raw.to_string()),
        );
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

/// Returns `true` if this peer should be disconnected.
#[allow(clippy::too_many_arguments)]
fn handle_dmrun_outbound_payload(
    peer_id: PeerId,
    payload: WsPayload,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_root: &Path,
    rsc_cache: &Arc<Mutex<crate::fast::HashMap<String, crate::fast::HashMap<String, CachedFile>>>>,
    verb_catalog: &WorldVerbCatalog,
    net_tx: &Sender<NetEvent>,
    missing_resources: &mut HashSet<String>,
) -> bool {
    match payload {
        WsPayload::Ss14BrowseResource { filename, data } => {
            if let Err(e) = server.send_browse_resource(peer_id, filename, data) {
                eprintln!("[ss14] send_browse_resource error: {e:#}");
            }
            false
        }
        WsPayload::Json(raw) => {
            if raw == CLOSE {
                return true;
            }
            let Ok(msg) = serde_json::from_str::<Json>(&raw) else {
                return false;
            };
            handle_dmrun_json(
                peer_id,
                &msg,
                server,
                sessions,
                rsc_root,
                rsc_cache,
                verb_catalog,
                net_tx,
                missing_resources,
            )
        }
        WsPayload::Native(_, _)
        | WsPayload::NativeShared(_, _)
        | WsPayload::NativeBatch(_)
        | WsPayload::BrowserResource(_) => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_dmrun_json(
    peer_id: PeerId,
    msg: &Json,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_root: &Path,
    rsc_cache: &Arc<Mutex<crate::fast::HashMap<String, crate::fast::HashMap<String, CachedFile>>>>,
    verb_catalog: &WorldVerbCatalog,
    net_tx: &Sender<NetEvent>,
    missing_resources: &mut HashSet<String>,
) -> bool {
    let Some(kind) = msg.get("t").and_then(Json::as_str) else {
        return false;
    };
    match kind {
        "view" => {
            apply_view_message(peer_id, msg, false, server, sessions, rsc_root, missing_resources);
        }
        "view_delta" | "vdelta" => {
            apply_view_message(peer_id, msg, true, server, sessions, rsc_root, missing_resources);
        }
        "msg" => {
            let text = msg.get("text").and_then(Json::as_str).unwrap_or("");
            let _ = server.send_output(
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
            let _ = server.send_output(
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
                    if let Err(e) = server.send_browse_resource(peer_id, filename, bytes) {
                        eprintln!("[ss14] send_browse_resource (browse display=0) error: {e:#}");
                    }
                }
                return false;
            }
            let html_source = html.filter(|s| !s.is_empty()).map(ToOwned::to_owned);
            let _ = server.send_browse(
                peer_id,
                &MsgBrowse {
                    window: parsed.window,
                    html_source,
                    size: parsed.size,
                },
            );
        }
        "sound" => {
            let file = msg.get("file").and_then(Json::as_str).unwrap_or("");
            let channel = msg
                .get("channel")
                .and_then(Json::as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, f64::from(u16::MAX)) as u16;
            if file.is_empty() {
                let _ = server.send_sound(peer_id, &MsgSound::stop_channel(channel));
            } else if let Some((res_id, fmt)) =
                resolve_sound_resource(server, rsc_root, missing_resources, file)
            {
                let volume = msg.get("volume").and_then(Json::as_f64).unwrap_or(100.0) as f32;
                let offset = msg.get("offset").and_then(Json::as_f64).unwrap_or(0.0) as f32;
                let repeat = if msg.get("repeat").and_then(Json::as_f64).unwrap_or(0.0) != 0.0 {
                    1
                } else {
                    0
                };
                let sound = MsgSound::play_byond(
                    channel,
                    volume,
                    offset,
                    0.0,
                    repeat,
                    file.to_string(),
                    res_id,
                    fmt,
                );
                let _ = server.send_sound(peer_id, &sound);
            }
        }
        "winset" => {
            let control_id = msg.get("control").and_then(Json::as_str).unwrap_or("");
            let params = msg.get("params").and_then(Json::as_str).unwrap_or("");
            let mut skipped_ref = sessions
                .get_mut(&peer_id)
                .map(|s| &mut s.skipped_winset_controls);
            if let Some((clean_ctrl, clean_params)) =
                sanitize_winset(control_id, params, skipped_ref.as_deref_mut())
            {
                let _ = server.send_winset(peer_id, clean_ctrl, clean_params);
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
            let _ = server.send_winclone(peer_id, control_id, clone_id);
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
            if controls.iter().all(|c| c.trim().is_empty())
                && props.len() == 1
                && props[0].trim().eq_ignore_ascii_case("focus")
            {
                let text = json!({
                    "t": "winget_reply",
                    "id": dm_id,
                    "values": { "focus": "mapwindow.map" },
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
        "sound_query" => {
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
            let prompt_id = session.alloc_prompt_id();
            session.pending_prompts.insert(
                prompt_id,
                PendingPromptKind::Prompt {
                    dm_id,
                    kind: prompt_kind.to_string(),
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
            let _ = server.send_stat_panels(peer_id, &MsgUpdateStatPanels { panels });
            if let Some(active) = msg.get("active").and_then(Json::as_str) {
                if !active.is_empty() {
                    let _ = server.send_select_stat_panel(peer_id, active.to_string());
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
            let Some(icon_id) =
                resolve_icon_resource(server, rsc_root, missing_resources, icon_path)
            else {
                return false;
            };
            let client_ref = sessions.get(&peer_id).and_then(|s| {
                if dm_id == s.last_eye_dm_id && dm_id != 0 {
                    return Some(ClientObjectReference::entity(3));
                }
                if let Some(&net_id) = s.entity_key_to_net.get(&SceneEntityKey::Atom(dm_id)) {
                    return Some(ClientObjectReference::entity(net_id));
                }
                if let Some(&net_id) = s.entity_key_to_net.get(&SceneEntityKey::Screen(dm_id)) {
                    return Some(ClientObjectReference::entity(net_id));
                }
                s.turf_coords_to_obj
                    .iter()
                    .find_map(|(&(x, y, z), &tid)| {
                        (tid == dm_id).then_some(ClientObjectReference::turf(x, y, z))
                    })
            });
            if let Some(client_ref) = client_ref {
                let icon_state = if flick_kind == "state" {
                    Some(value.to_string())
                } else {
                    None
                };
                let _ = server.send_flick(
                    peer_id,
                    &FlickEvent {
                        client_ref,
                        icon_id,
                        icon_state,
                    },
                );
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
                if let Some(bytes) = load_cached_ftp_bytes(url, rsc_cache) {
                    let res_id = server.register_dynamic_resource(None, bytes);
                    let _ = server.send_ftp(peer_id, res_id as i32, suggested_name);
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
                            cursor_resource: 0,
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
}

fn parse_browse_options(options: &str) -> ParsedBrowseOptions {
    let mut window = None;
    let mut size = DEFAULT_BROWSE_SIZE;
    let mut file = None;
    let mut display_zero = false;
    for part in options.split([';', '&', ',']) {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if key == "window" && !val.is_empty() {
            window = Some(val.to_string());
        } else if key == "size" {
            if let Some((w_str, h_str)) = val.split_once(['x', 'X']) {
                if let (Ok(w), Ok(h)) = (w_str.trim().parse::<u16>(), h_str.trim().parse::<u16>()) {
                    size = (w.max(1), h.max(1));
                }
            }
        } else if key == "file" && !val.is_empty() {
            file = Some(val.to_string());
        } else if key == "display" && val == "0" {
            display_zero = true;
        }
    }
    ParsedBrowseOptions {
        window,
        size,
        file,
        display_zero,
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
///
/// Returns `None` if nothing remains to send.
fn sanitize_winset(
    control_id: &str,
    params: &str,
    mut skipped_controls: Option<&mut HashSet<String>>,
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
    }

    let mut kept: Vec<(String, Option<char>)> = Vec::with_capacity(segments.len());
    for (raw_seg, sep) in segments {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        if let Some((k, _v)) = seg.split_once('=') {
            let key = k.trim();
            if key.is_empty() {
                continue;
            }
            if ctrl.is_empty() {
                if key.eq_ignore_ascii_case("browser-options") {
                    continue;
                }
                if let Some((elem_raw, _attr)) = key.rsplit_once('.') {
                    let elem_lower = elem_raw.trim().to_ascii_lowercase();
                    if elem_lower.is_empty() || is_ime_release_element(&elem_lower) {
                        continue;
                    }
                    if let Some(skipped) = skipped_controls.as_deref() {
                        if matches_skipped_control(&elem_lower, skipped) {
                            continue;
                        }
                    }
                }
            }
            let attr = key.rsplit('.').next().unwrap_or(key).trim();
            if attr.eq_ignore_ascii_case("inner-background-color") {
                continue;
            }
        }
        kept.push((rewrite_info_child_tokens(seg), sep));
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

fn apply_view_message(
    peer_id: PeerId,
    msg: &Json,
    is_delta: bool,
    server: &mut Ss14Server,
    sessions: &mut HashMap<PeerId, ClientSession>,
    rsc_root: &Path,
    missing_resources: &mut HashSet<String>,
) {
    let cx = msg.get("cx").and_then(Json::as_i64).unwrap_or(1) as i32;
    let cy = msg.get("cy").and_then(Json::as_i64).unwrap_or(1) as i32;
    let cz = msg.get("cz").and_then(Json::as_i64).unwrap_or(1).max(1) as i32;
    let rx = msg.get("rx").and_then(Json::as_i64).unwrap_or(7) as i32;
    let ry = msg.get("ry").and_then(Json::as_i64).unwrap_or(7) as i32;
    let tick_lag = msg.get("tl").and_then(Json::as_f64).unwrap_or(0.5) as f32;
    let eye_id = msg.get("eyeId").and_then(Json::as_u64).unwrap_or(0) as u32;
    let sight_flags = json_num_i32(msg.get("sightFlags")).unwrap_or(0);

    let (eye_step_x, eye_step_y) = msg
        .get("eyeStep")
        .and_then(Json::as_array)
        .map(|a| {
            (
                a.first().and_then(Json::as_f64).unwrap_or(0.0) as f32,
                a.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32,
            )
        })
        .unwrap_or((0.0, 0.0));
    let (eye_px, eye_py) = msg
        .get("eyePixel")
        .and_then(Json::as_array)
        .map(|a| {
            (
                a.first().and_then(Json::as_f64).unwrap_or(0.0) as f32,
                a.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32,
            )
        })
        .unwrap_or((0.0, 0.0));

    let view_dims = (
        (rx.saturating_mul(2).saturating_add(1)).clamp(1, MAX_VIEW_DIMENSION),
        (ry.saturating_mul(2).saturating_add(1)).clamp(1, MAX_VIEW_DIMENSION),
    );
    let glide_scale_20hz = if tick_lag > 0.01 { 0.5 / tick_lag } else { 1.0 };

    // 1. Update ClientSession raw row state (full replace or delta merge)
    let (icon_size, old_held, need_client_info_update, popup_menus, z_changed, old_turfs) = {
        let Some(session) = sessions.get_mut(&peer_id) else {
            return;
        };
        if !is_delta {
            session.atoms.clear();
            session.atom_order.clear();
            session.screen.clear();
            session.screen_order.clear();
        }
        if let Some(arr) = msg.get("atoms").and_then(Json::as_array) {
            for row_val in arr {
                if let Some(row) = parse_atom_row(row_val) {
                    if !is_delta {
                        session.atom_order.push(row.id);
                    }
                    session.atoms.insert(row.id, row);
                }
            }
        }
        if is_delta {
            if let Some(order_arr) = msg.get("atom_order").and_then(Json::as_array) {
                let mut order = Vec::with_capacity(order_arr.len());
                let mut keep: HashSet<u32> = HashSet::with_capacity(order_arr.len());
                for v in order_arr {
                    if let Some(id) = v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                        order.push(id);
                        keep.insert(id);
                    }
                }
                session.atom_order = order;
                session.atoms.retain(|id, _| keep.contains(id));
            }
        }
        if let Some(arr) = msg.get("screen").and_then(Json::as_array) {
            for row_val in arr {
                if let Some(row) = parse_screen_row(row_val) {
                    if !is_delta {
                        session.screen_order.push(row.id);
                    }
                    session.screen.insert(row.id, row);
                }
            }
        }
        if is_delta {
            if let Some(order_arr) = msg.get("screen_order").and_then(Json::as_array) {
                let mut order = Vec::with_capacity(order_arr.len());
                let mut keep: HashSet<u32> = HashSet::with_capacity(order_arr.len());
                for v in order_arr {
                    if let Some(id) = v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                        order.push(id);
                        keep.insert(id);
                    }
                }
                session.screen_order = order;
                session.screen.retain(|id, _| keep.contains(id));
            }
        }

        let need_info = session.last_view != view_dims;
        session.last_view = view_dims;
        let z_changed = session.last_cz != cz;
        session.last_cz = cz;
        session.last_eye_dm_id = eye_id;

        let old_held = std::mem::take(&mut session.held_appearances);
        let old_turfs = std::mem::take(&mut session.active_turf_coords);
        (
            session.icon_size,
            old_held,
            need_info,
            session.show_popup_menus,
            z_changed,
            old_turfs,
        )
    };

    if need_client_info_update {
        let info = MsgUpdateClientInfo {
            icon_size: icon_size.0,
            view_x: view_dims.0,
            view_y: view_dims.1,
            show_popup_menus: popup_menus,
            cursor_resource: 0,
        };
        let _ = server.update_client_info(peer_id, info);
    }

    let icon_w = (icon_size.0.max(1)) as f32;
    let icon_h = (icon_size.1.max(1)) as f32;

    // 2. Snapshot rows to intern appearances & build scene mutations cleanly without borrow conflict
    let (atom_rows, screen_rows): (Vec<RawAtomRow>, Vec<RawScreenRow>) = {
        let Some(session) = sessions.get(&peer_id) else {
            return;
        };
        let atoms = session
            .atom_order
            .iter()
            .filter_map(|id| session.atoms.get(id).cloned())
            .collect();
        let screen = session
            .screen_order
            .iter()
            .filter_map(|id| session.screen.get(id).cloned())
            .collect();
        (atoms, screen)
    };

    let mut new_held: Vec<u32> = Vec::with_capacity(atom_rows.len() + screen_rows.len());
    let mut new_turfs: Vec<(i32, i32, u32, u32)> = Vec::new(); // (x, y, dm_id, app_id)
    let mut new_movables: Vec<(u32, String, [f32; 2], u32)> = Vec::new();
    let mut eye_override: Option<(String, [f32; 2], u32)> = None;

    for row in atom_rows {
        let glide_20hz = (row.glide * glide_scale_20hz).max(0.0);
        let appearance = convert_appearance_json(
            server,
            rsc_root,
            missing_resources,
            &mut new_held,
            &row.name,
            &row.app,
            glide_20hz,
            0,
        );
        let app_id = server.intern_appearance(appearance);
        new_held.push(app_id);

        if row.rank == 0 && !row.is_image {
            new_turfs.push((row.x, row.y, row.id, app_id));
        } else {
            let (step_x, step_y) = extract_step_xy(&row.app);
            let pos = [row.x as f32 + step_x / icon_w, row.y as f32 + step_y / icon_h];
            if row.id == eye_id && eye_id != 0 && !row.is_image {
                eye_override = Some((row.name, pos, app_id));
            } else {
                new_movables.push((row.id, row.name, pos, app_id));
            }
        }
    }

    let mut new_screen_items: Vec<(u32, String, ScreenLocation, u32)> = Vec::new();
    for row in screen_rows {
        let Some(sl) = parse_screen_loc(&row.screen_loc) else {
            continue;
        };
        let sl = resolve_screen_loc_for_view(sl, view_dims);
        let appearance = convert_appearance_json(
            server,
            rsc_root,
            missing_resources,
            &mut new_held,
            &row.name,
            &row.app,
            0.0,
            0,
        );
        let app_id = server.intern_appearance(appearance);
        new_held.push(app_id);
        new_screen_items.push((row.id, row.name, sl, app_id));
    }

    // Empty-Grid Guard: `OpenDreamClient`'s `DreamViewOverlay.DrawAll` calls
    // `_mapSystem.TryFindGridAt(eyeCoords)` and returns immediately (rendering
    // NOTHING, not even `client.screen` HUD!) if the grid has no non-empty tile
    // covering `(eye_tile_x, eye_tile_y)` (e.g. lobby, empty space, 0-turf worlds).
    let fallback_eye_pos = [
        cx as f32 + (eye_step_x + eye_px) / icon_w,
        cy as f32 + (eye_step_y + eye_py) / icon_h,
    ];
    let eye_pos = match &eye_override {
        Some((_, pos, _)) => *pos,
        None => fallback_eye_pos,
    };
    let eye_tile_x = eye_pos[0].floor() as i32;
    let eye_tile_y = eye_pos[1].floor() as i32;
    let has_eye_turf = new_turfs
        .iter()
        .any(|&(tx, ty, _, app_id)| tx == eye_tile_x && ty == eye_tile_y && app_id != 0);
    let placeholder_tile = if !has_eye_turf {
        let placeholder_id = server.intern_appearance(empty_grid_placeholder_appearance());
        debug_assert_ne!(placeholder_id, 0);
        new_held.push(placeholder_id);
        Some((eye_tile_x, eye_tile_y, placeholder_id))
    } else {
        None
    };

    // 3. Apply reconciled tiles, eye, movables, and HUD screen objects to Ss14PlayerScene
    let mut active_atom_net_ids: HashSet<i32> = HashSet::with_capacity(new_movables.len());
    let mut active_screen_net_ids: HashSet<i32> = HashSet::with_capacity(new_screen_items.len());
    let mut cur_turf_coords: HashSet<(i32, i32)> =
        HashSet::with_capacity(new_turfs.len() + usize::from(placeholder_tile.is_some()));

    if let Some(session) = sessions.get_mut(&peer_id) {
        if z_changed {
            session.turf_coords_to_obj.clear();
        }

        let mut atom_upserts: Vec<(i32, SceneAtom)> = Vec::with_capacity(new_movables.len());
        for (dm_id, name, position, appearance_id) in new_movables {
            let net_id = session.alloc_net_entity(SceneEntityKey::Atom(dm_id), dm_id);
            active_atom_net_ids.insert(net_id);
            atom_upserts.push((
                net_id,
                SceneAtom {
                    name,
                    position,
                    appearance_id,
                },
            ));
        }

        let mut screen_upserts: Vec<(i32, SceneScreenObject)> =
            Vec::with_capacity(new_screen_items.len());
        for (dm_id, name, screen_location, appearance_id) in new_screen_items {
            let net_id = session.alloc_net_entity(SceneEntityKey::Screen(dm_id), dm_id);
            active_screen_net_ids.insert(net_id);
            screen_upserts.push((
                net_id,
                SceneScreenObject {
                    name,
                    appearance_id,
                    screen_location,
                },
            ));
        }

        for &(tx, ty, dm_id, _) in &new_turfs {
            cur_turf_coords.insert((tx, ty));
            session.turf_coords_to_obj.insert((tx, ty, cz), dm_id);
        }
        if let Some((px, py, _)) = placeholder_tile {
            cur_turf_coords.insert((px, py));
            session.turf_coords_to_obj.remove(&(px, py, cz));
        }

        // Prune stale entity-ID mappings no longer visible in this client's scene
        session.entity_key_to_net.retain(|k, net_id| match k {
            SceneEntityKey::Atom(_) => active_atom_net_ids.contains(net_id),
            SceneEntityKey::Screen(_) => active_screen_net_ids.contains(net_id),
        });
        session
            .net_entity_to_obj
            .retain(|net_id, _| active_atom_net_ids.contains(net_id) || active_screen_net_ids.contains(net_id));
        if eye_id != 0 {
            session.net_entity_to_obj.insert(3, eye_id);
        }

        session.active_turf_coords = cur_turf_coords.clone();
        session.held_appearances = new_held;

        if let Some(scene) = server.scene_mut(peer_id) {
            if z_changed {
                scene.set_map_id(cz);
            } else {
                for (ox, oy) in old_turfs {
                    if !cur_turf_coords.contains(&(ox, oy)) {
                        scene.set_tile(ox, oy, Tile::EMPTY);
                    }
                }
            }
            for (tx, ty, _, app_id) in new_turfs {
                scene.set_tile(tx, ty, Tile::from_appearance_id(app_id));
            }
            if let Some((px, py, placeholder_id)) = placeholder_tile {
                scene.set_tile(px, py, Tile::from_appearance_id(placeholder_id));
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
                    scene.update_eye(fallback_eye_pos, 0, sight);
                }
            }
            for (net_id, atom) in atom_upserts {
                scene.upsert_atom(net_id, atom);
            }
            scene.retain_atoms(|id| active_atom_net_ids.contains(&id));

            for (net_id, scr) in screen_upserts {
                scene.upsert_screen_object(net_id, scr);
            }
            scene.retain_screen_objects(|id| active_screen_net_ids.contains(&id));
        }
    }

    // 4. Release old held appearance refcounts AFTER inserting new ones so unchanged IDs stay pinned
    for id in old_held {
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
        AllVerbsEvent, AtomClickedEvent, ExecuteVerbEvent, MsgAckLoadInterface,
        MsgAllAppearances, MsgBrowse, MsgBrowseResource, MsgLoadInterface, MsgOutput,
        MsgUpdateClientInfo, UpdateClientVerbsEvent,
    };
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
            assert_eq!(id1.1, "alicetest");
            assert_eq!(id2.1, "alicetest2");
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

        // Reversed cross-anchor range & map_control preservation
        let rev = parse_screen_loc("hud_map:EAST-1:2,NORTH-2:4 to WEST+1:6,SOUTH+2:8").unwrap();
        let resolved_rev = resolve_screen_loc_for_view(rev, (15, 15));
        assert_eq!(resolved_rev.map_control.as_deref(), Some("hud_map"));
        assert_eq!((resolved_rev.x, resolved_rev.y), (1, 2));
        assert_eq!((resolved_rev.pixel_offset_x, resolved_rev.pixel_offset_y), (2, 4));
        let resolved_rev_end = resolved_rev.range.as_ref().unwrap();
        assert_eq!(resolved_rev_end.map_control.as_deref(), Some("hud_map"));
        assert_eq!((resolved_rev_end.x, resolved_rev_end.y), (13, 12));
        assert_eq!((resolved_rev_end.pixel_offset_x, resolved_rev_end.pixel_offset_y), (6, 8));
    }

    #[test]
    fn convert_appearance_json_omitted_plane_defaults_by_depth_and_wires_glide() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Content.Client.zip");
        write_synthetic_client_pack(&pack);
        let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let mut missing = HashSet::new();
        let mut held = Vec::new();

        // depth == 0 with omitted `"p"` (DMRun omits plane == 0 at depth == 0) -> plane == 0
        let root_default_plane = convert_appearance_json(
            &mut server,
            dir.path(),
            &mut missing,
            &mut held,
            "Floor",
            &json!({ "s": "floor", "l": 2.0 }),
            6.5,
            0,
        );
        assert_eq!(root_default_plane.plane, 0);
        assert_eq!(root_default_plane.layer, 2.0);
        assert_eq!(root_default_plane.glide_size, 6.5);

        // depth == 0 with explicit FLOAT_PLANE stays -32767
        let root_explicit_float = convert_appearance_json(
            &mut server,
            dir.path(),
            &mut missing,
            &mut held,
            "FloatRoot",
            &json!({ "s": "bg", "p": -32767.0 }),
            0.0,
            0,
        );
        assert_eq!(root_explicit_float.plane, -32767);

        // depth == 1 with omitted `"p"` stays FLOAT_PLANE (-32767) to inherit parent plane
        let child_default_plane = convert_appearance_json(
            &mut server,
            dir.path(),
            &mut missing,
            &mut held,
            "",
            &json!({ "s": "overlay" }),
            0.0,
            1,
        );
        assert_eq!(child_default_plane.plane, -32767);

        // depth == 1 with explicit `"p": 0.0` sets plane == 0
        let child_explicit_zero = convert_appearance_json(
            &mut server,
            dir.path(),
            &mut missing,
            &mut held,
            "",
            &json!({ "s": "overlay_plane0", "p": 0.0 }),
            0.0,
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

        let app = convert_appearance_json(
            &mut server,
            dir.path(),
            &mut missing,
            &mut held,
            "Runner",
            &app_json,
            8.0,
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
            dir.path(),
            &mut missing,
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
            dir.path(),
            &mut missing,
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
        let mut held = Vec::new();

        // Helper reproducing OpenDreamClient's `DreamViewOverlay.ProcessIconComponents`:
        // Matrix3x2(Transform[0], -Transform[2], -Transform[1], Transform[3], Transform[4], Transform[5])
        let to_overlay_mat = |t: [f32; 6]| -> [f32; 6] { [t[0], -t[2], -t[1], t[3], t[4], t[5]] };

        // 1. 90-degree clockwise BYOND `matrix().Turn(90)` = [0, 1, 0, -1, 0, 0]
        let rot90 = crate::natives::matrix::mat_turn(90.0);
        let rot_json = json!({ "tr": [rot90[0], rot90[1], rot90[2], rot90[3], rot90[4], rot90[5]] });
        let rot_app = convert_appearance_json(&mut server, dir.path(), &mut missing, &mut held, "", &rot_json, 0.0, 0);
        // OpenDream [a, d, b, e, c, f] = [0, -1, 1, 0, 0, 0]
        assert_eq!(rot_app.transform, [0.0, -1.0, 1.0, 0.0, 0.0, 0.0]);
        assert_eq!(to_overlay_mat(rot_app.transform), [0.0, -1.0, 1.0, 0.0, 0.0, 0.0]);

        // 2. Scale(2, 3) = [2, 0, 0, 0, 3, 0]
        let scale_json = json!({ "tr": [2.0, 0.0, 0.0, 0.0, 3.0, 0.0] });
        let scale_app = convert_appearance_json(&mut server, dir.path(), &mut missing, &mut held, "", &scale_json, 0.0, 0);
        assert_eq!(scale_app.transform, [2.0, 0.0, 0.0, 3.0, 0.0, 0.0]);
        assert_eq!(to_overlay_mat(scale_app.transform), [2.0, 0.0, 0.0, 3.0, 0.0, 0.0]);

        // 3. Translate(4, -5) = [1, 0, 4, 0, 1, -5]
        let trans_json = json!({ "tr": [1.0, 0.0, 4.0, 0.0, 1.0, -5.0] });
        let trans_app = convert_appearance_json(&mut server, dir.path(), &mut missing, &mut held, "", &trans_json, 0.0, 0);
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

        let app = convert_appearance_json(
            &mut server,
            dir.path(),
            &mut missing,
            &mut held,
            "LightingMaster",
            &pm_json,
            0.0,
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

        // Simulate DMRun sending dynamic `"verbs"` list (which only includes non-hidden proc names!).
        handle_dmrun_json(
            peer_id,
            &json!({ "t": "verbs", "list": ["say"] }),
            &mut server,
            &mut sessions,
            dir.path(),
            &vm.ext.rsc_cache,
            &catalog,
            &net_tx,
            &mut missing,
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

        emit_verb_to_dmrun(
            7,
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
        emit_verb_to_dmrun(7, "Reset Held Keys", &[], &net_tx);
        emit_verb_to_dmrun(
            7,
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
        let catalog = WorldVerbCatalog::default();
        let mut missing = HashSet::new();

        // 1. `winget(src, "", "focus")` -> immediate server-side reply on `net_rx`, no MsgWinGet
        handle_dmrun_json(
            peer_id,
            &json!({ "t": "winget", "id": 901, "controls": [], "props": ["focus"] }),
            &mut server,
            &mut sessions,
            dir.path(),
            &rsc_cache,
            &catalog,
            &net_tx,
            &mut missing,
        );
        let NetEvent::Input { conn, text } = net_rx.try_recv().expect("immediate winget_reply") else {
            panic!("expected NetEvent::Input");
        };
        assert_eq!(conn, 42);
        let reply: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(reply["t"], "winget_reply");
        assert_eq!(reply["id"], 901);
        assert_eq!(reply["values"]["focus"], "mapwindow.map");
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
            dir.path(),
            &rsc_cache,
            &catalog,
            &net_tx,
            &mut missing,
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
        std::fs::write(dir.path().join("human.dmi"), b"PNG-HUMAN-DMI").unwrap();
        std::fs::create_dir_all(dir.path().join("Icons")).unwrap();
        std::fs::write(dir.path().join("Icons/MixedCase.dmi"), b"PNG-MIXED-DMI").unwrap();

        let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &pack);
        // Preload floors.dmi via static scan, leave human.dmi & Icons/MixedCase.dmi for dynamic resolve
        cfg.static_resources = scan_static_resources(dir.path(), &["floors.dmi".into()]);
        assert_eq!(cfg.static_resources.len(), 1);
        assert_eq!(cfg.static_resources[0].0, 1);

        let mut server = Ss14Server::start(cfg).unwrap();
        let schema = ProtocolSchema::opendream_299_2_2();
        let (peer_id, mut client, dict) = connect_test_peer(&mut server, "DiagTester", schema);

        let mut missing = HashSet::new();
        let floors_id = resolve_icon_resource(&mut server, dir.path(), &mut missing, "floors.dmi")
            .expect("floors.dmi resolves");
        assert_eq!(floors_id, 1);
        assert_eq!(
            resolve_icon_resource(&mut server, dir.path(), &mut missing, "/floors.dmi"),
            Some(floors_id)
        );
        assert_eq!(
            resolve_icon_resource(&mut server, dir.path(), &mut missing, "./floors.dmi"),
            Some(floors_id)
        );
        assert_eq!(
            resolve_icon_resource(&mut server, dir.path(), &mut missing, "/rsc/./floors.dmi?v=1"),
            Some(floors_id)
        );

        let human_id = resolve_icon_resource(&mut server, dir.path(), &mut missing, "./human.dmi")
            .expect("human.dmi resolves dynamically");
        assert!(human_id > 0 && human_id != floors_id);
        assert_eq!(
            resolve_icon_resource(&mut server, dir.path(), &mut missing, "human.dmi"),
            Some(human_id)
        );

        let mixed_id =
            resolve_icon_resource(&mut server, dir.path(), &mut missing, "/Icons/MixedCase.dmi")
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
            dir.path(),
            &mut missing,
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
        assert_eq!(login_ok.user_name, "MoveTester");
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
            dir.path(),
            &mut missing,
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
                assert_eq!(login.key, "EncryptedCaptain");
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
}
