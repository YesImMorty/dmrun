//! Pure-Rust SS14 / OpenDream session orchestrator (`Ss14Server`).
//!
//! Combines the ACZ HTTP discovery/download server ([`Ss14HttpServer`]), optional
//! SS14 Hub heartbeat advertiser ([`HubAdvertiser`]), non-blocking Lidgren UDP
//! transport ([`LidgrenServer`]), X25519 + XChaCha20-Poly1305 authentication &
//! encryption, `RobustToolbox 299.2.2` bootstrap handshake, content-addressed
//! appearance interning/GC, per-peer ECS diffing, and all `OpenDreamShared`
//! bidirectional game messages into one clean-room MIT server engine.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};
use uuid::Uuid;

use crate::crypto::{
    auth_hash_b64url, random_verify_token, NetEncryption, ServerKeyPair, SHARED_SECRET_LEN,
    VERIFY_TOKEN_LEN,
};
use crate::http::{
    AuthMode, ManifestStore, Ss14HttpConfig, Ss14HttpServer, Ss14StatusSnapshot,
};
use crate::hub::{AuthClient, HubAdvertiser, HubConfig, VerifiedSs14User, DEFAULT_AUTH_URL};
use crate::lidgren::{LidgrenConfig, LidgrenEvent, LidgrenServer, NetDeliveryMethod, PeerId};
use crate::netser::MappedStrings;
use crate::opendream::{
    AllVerbsEvent, AnimationEvent, AppearanceInterner, AtomClickedEvent, AtomDraggedEvent,
    ClientEntityEvent, DreamAppearance, ExecuteVerbEvent, FlickEvent, MouseAtomEvent,
    MsgAckLoadInterface, MsgAlert, MsgBrowse, MsgBrowseResource, MsgBrowseResourceRequest,
    MsgBrowseResourceResponse, MsgCommandRepeat, MsgFtp, MsgLink, MsgLoadInterface,
    MsgLookupResource, MsgLookupResourceResponse, MsgNotifyResourceUpdate, MsgOutput, MsgPrompt,
    MsgPromptList, MsgPromptResponse, MsgRequestResource, MsgResource, MsgSelectStatPanel,
    MsgSound, MsgSoundQuery, MsgSoundQueryResponse, MsgUpdateClientInfo, MsgUpdateStatPanels,
    MsgWinClone, MsgWinExists, MsgWinGet, MsgWinSet, PromptValue, RegisterVerbEvent,
    RemoveAppearancesEvent, RepeatVerbEvent, SoundData, Ss14PlayerScene, StatClickedEvent,
    UpdateClientVerbsEvent, VerbInfo, STANDARD_MOVEMENT_VERBS,
};
use crate::robust::{
    CvarValue, LoginType, MsgConVars, MsgEncryptionRequest, MsgEncryptionResponse, MsgEntity,
    MsgLoginStart, MsgLoginSuccess, MsgMapStrClientHandshake, MsgMapStrServerHandshake,
    MsgMapStrStrings, MsgPlayerList, MsgPlayerListReq, MsgState, MsgStateAck,
    MsgStateRequestFull, MsgStringTableEntries, MsgSyncTimeBase, MsgTransferAckInit,
    MsgTransferInit, PlayerListEntry, SessionStatus,
};
use crate::schema::ProtocolSchema;

type Blake2b256 = Blake2b<U32>;

/// Compute raw 32-byte BLAKE2b-256 digest (used for `MsgBrowseResource.data_hash`).
pub fn blake2b_256_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = Blake2b256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Normalize a DM resource path for lookup (`/` separators, trimmed leading `/` and `./`, lowercase).
pub fn normalize_resource_lookup_key(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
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
    s.to_ascii_lowercase()
}

/// Normalize a BYOND verb command name for deduplication (lowercase, spaces/underscores -> hyphens).
fn normalize_verb_key(name: &str) -> String {
    name.trim().replace([' ', '_'], "-").to_ascii_lowercase()
}

/// Static + dynamic DM resource registry serving `MsgLookupResource` and `MsgRequestResource`.
#[derive(Debug, Default)]
pub struct ResourceRegistry {
    by_id: HashMap<u32, Arc<[u8]>>,
    path_to_id: HashMap<String, u32>,
    next_dynamic_id: u32,
}

impl ResourceRegistry {
    pub fn new() -> Self {
        Self {
            by_id: HashMap::new(),
            path_to_id: HashMap::new(),
            next_dynamic_id: 1,
        }
    }

    /// Insert a resource with an explicit non-zero ID (used for static manifest `Rsc/<id>` entries).
    pub fn insert_static(&mut self, id: u32, path: &str, bytes: Arc<[u8]>) {
        if id == 0 {
            return;
        }
        self.by_id.insert(id, bytes);
        let key = normalize_resource_lookup_key(path);
        if !key.is_empty() {
            self.path_to_id.insert(key, id);
        }
        if id >= self.next_dynamic_id {
            self.next_dynamic_id = id.saturating_add(1);
        }
    }

    /// Register a dynamic resource (e.g. runtime-generated `/icon` or transcoded WAV),
    /// deduplicating by normalized `path` if already present.
    pub fn register_dynamic(&mut self, path: Option<&str>, bytes: Vec<u8>) -> u32 {
        let key = path.map(normalize_resource_lookup_key).filter(|k| !k.is_empty());
        if let Some(ref k) = key {
            if let Some(&existing) = self.path_to_id.get(k) {
                self.by_id.insert(existing, Arc::from(bytes));
                return existing;
            }
        }
        let id = self.next_dynamic_id.max(1);
        self.next_dynamic_id = id.checked_add(1).expect("SS14 resource ID space exhausted");
        self.by_id.insert(id, Arc::from(bytes));
        if let Some(k) = key {
            self.path_to_id.insert(k, id);
        }
        id
    }

    /// Replace bytes for an existing resource ID.
    pub fn update_bytes(&mut self, id: u32, bytes: Vec<u8>) -> bool {
        if id == 0 {
            return false;
        }
        self.by_id.insert(id, Arc::from(bytes)).is_some()
    }

    /// Look up resource ID by path.
    pub fn lookup_path(&self, path: &str) -> Option<u32> {
        let key = normalize_resource_lookup_key(path);
        self.path_to_id.get(&key).copied()
    }

    /// Retrieve raw resource bytes by ID.
    pub fn get_bytes(&self, id: u32) -> Option<Arc<[u8]>> {
        self.by_id.get(&id).cloned()
    }

    /// Number of registered resources.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// Configuration for starting [`Ss14Server`].
#[derive(Debug, Clone)]
pub struct Ss14ServerConfig {
    /// IP address to bind both TCP HTTP and UDP Lidgren sockets on.
    pub bind_ip: IpAddr,
    /// Shared TCP + UDP port (`0` selects an ephemeral port shared by both TCP and UDP).
    pub port: u16,
    /// Path to static MIT `OpenDreamClient` `.zip` archive or unpacked directory.
    pub client_pack: PathBuf,
    /// SS14 authentication mode (`Optional`, `Required`, or `Disabled`).
    pub auth_mode: AuthMode,
    /// Base URL for `GET /api/session/hasJoined` verification.
    pub auth_server_url: String,
    /// Optional SS14 Hub URLs to advertise to (requires `public_address`).
    pub hub_urls: Vec<String>,
    /// Public `ss14://host:port/` address advertised to hubs and passed as `serverUrl` to auth.
    pub public_address: Option<String>,
    /// Simulation tick rate advertised in `net.tickrate` (default `20` Hz).
    pub tick_rate: u16,
    /// Initial server status snapshot served on `/status` and `/info`.
    pub status: Ss14StatusSnapshot,
    /// Preloaded world DM resources `(resource_id, normalized_path, raw_bytes)` injected
    /// into `ManifestStore` as `Rsc/<resource_id>` and into [`ResourceRegistry`].
    pub static_resources: Vec<(u32, String, Vec<u8>)>,
    /// Optional BYOND `.dmf` skin sent via `MsgLoadInterface` (auto-adapted via `adapt_dmf_for_opendream`).
    pub dmf_source: Option<String>,
    /// Additional world verbs pre-registered after the 9 standard movement verbs (`.north`..`.center`).
    pub initial_verbs: Vec<VerbInfo>,
    /// Optional extra strings seeded into `MappedStrings`.
    pub extra_mapped_strings: Vec<String>,
    /// Default DM icon tile size in pixels (`world.icon_size`, default `32`).
    pub icon_size: i32,
    /// Default viewport dimensions in tiles (`(view_x, view_y)`, default `(15, 15)`).
    pub default_view: (i32, i32),
    /// Maximum simultaneous peers (`net.max_connections`, default `256`).
    pub max_peers: usize,
    /// Low-level Lidgren transport settings.
    pub lidgren: LidgrenConfig,
    /// Optional fixed 32-byte X25519 secret key (for deterministic tests; `None` generates ephemeral OS key).
    pub server_secret_key: Option<[u8; 32]>,
}

impl Ss14ServerConfig {
    /// Construct a default configuration targeting `bind_ip:port` and `client_pack`.
    pub fn new(bind_ip: IpAddr, port: u16, client_pack: impl Into<PathBuf>) -> Self {
        Self {
            bind_ip,
            port,
            client_pack: client_pack.into(),
            auth_mode: AuthMode::Optional,
            auth_server_url: DEFAULT_AUTH_URL.to_string(),
            hub_urls: Vec::new(),
            public_address: None,
            tick_rate: 20,
            status: Ss14StatusSnapshot::new("DMRun Server", ""),
            static_resources: Vec::new(),
            dmf_source: None,
            initial_verbs: Vec::new(),
            extra_mapped_strings: Vec::new(),
            icon_size: 32,
            default_view: (15, 15),
            max_peers: 256,
            lidgren: LidgrenConfig::default(),
            server_secret_key: None,
        }
    }
}

/// High-level client session & gameplay events emitted by [`Ss14Server::poll`].
#[derive(Debug, Clone, PartialEq)]
pub enum Ss14ClientEvent {
    /// Peer completed authentication, bootstrap, and `MsgAckLoadInterface` and is now `InGame`.
    Joined {
        peer_id: PeerId,
        username: String,
        user_id: Uuid,
        ip: IpAddr,
        auth_verified: bool,
        hwids: Vec<String>,
    },
    /// Previously joined peer disconnected.
    Disconnected {
        peer_id: PeerId,
        reason: String,
    },
    /// `MsgTopic` (`byond://` / TGUI topic query).
    Topic {
        peer_id: PeerId,
        query: String,
    },
    /// `MsgPromptResponse` (answer to `MsgAlert`, `MsgPrompt`, `MsgPromptList`, `MsgWinGet`, or `MsgWinExists`).
    PromptResponse {
        peer_id: PeerId,
        prompt_id: i32,
        value: PromptValue,
    },
    /// `MsgSelectStatPanel` (player switched stat tab).
    SelectStatPanel {
        peer_id: PeerId,
        stat_panel: String,
    },
    /// `MsgSoundQueryResponse`.
    SoundQueryResponse {
        peer_id: PeerId,
        prompt_id: i32,
        sounds: Vec<SoundData>,
    },
    /// `MsgCommandRepeatStart` (`start = true`) / `MsgCommandRepeatStop` (`start = false`).
    CommandRepeat {
        peer_id: PeerId,
        start: bool,
        command: String,
    },
    /// `AtomClickedEvent` inside `MsgEntity`.
    AtomClicked {
        peer_id: PeerId,
        event: AtomClickedEvent,
    },
    /// `AtomDraggedEvent` inside `MsgEntity`.
    AtomDragged {
        peer_id: PeerId,
        event: AtomDraggedEvent,
    },
    /// `StatClickedEvent` inside `MsgEntity`.
    StatClicked {
        peer_id: PeerId,
        event: StatClickedEvent,
    },
    /// `MouseEnteredEvent` inside `MsgEntity`.
    MouseEntered {
        peer_id: PeerId,
        event: MouseAtomEvent,
    },
    /// `MouseExitedEvent` inside `MsgEntity`.
    MouseExited {
        peer_id: PeerId,
        event: MouseAtomEvent,
    },
    /// `MouseMoveEvent` inside `MsgEntity`.
    MouseMove {
        peer_id: PeerId,
        event: MouseAtomEvent,
    },
    /// `ExecuteVerbEvent` inside `MsgEntity` (with resolved verb name when registered).
    ExecuteVerb {
        peer_id: PeerId,
        event: ExecuteVerbEvent,
        verb_name: Option<String>,
    },
    /// `RegisterRepeatVerbEvent` inside `MsgEntity`.
    RegisterRepeatVerb {
        peer_id: PeerId,
        event: RepeatVerbEvent,
        verb_name: Option<String>,
    },
    /// `UnregisterRepeatVerbEvent` inside `MsgEntity`.
    UnregisterRepeatVerb {
        peer_id: PeerId,
        event: RepeatVerbEvent,
        verb_name: Option<String>,
    },
}

#[derive(Debug)]
enum PeerLifecycle {
    AwaitingLoginStart,
    AwaitingEncryptionResponse {
        login: MsgLoginStart,
        verify_token: [u8; VERIFY_TOKEN_LEN],
    },
    AwaitingAuthVerify {
        login: MsgLoginStart,
        shared_secret: [u8; SHARED_SECRET_LEN],
        requested_user_id: Uuid,
    },
    Bootstrapping {
        mapstr_done: bool,
        transfer_done: bool,
        bootstrap_sent: bool,
        player_list_requested: bool,
    },
    AwaitingInterfaceAck,
    InGame,
}

/// Per-connection SS14 / OpenDream session state managed by [`Ss14Server`].
#[derive(Debug)]
pub struct Ss14Peer {
    peer_id: PeerId,
    addr: SocketAddr,
    lifecycle: PeerLifecycle,
    username: String,
    user_id: Uuid,
    patron_tier: Option<String>,
    auth_verified: bool,
    hwids: Vec<String>,
    joined_emitted: bool,
    scene: Ss14PlayerScene,
    last_acked_tick: u32,
    force_full_state: bool,
    entity_event_seq: u32,
    last_processed_input: u32,
    client_info: MsgUpdateClientInfo,
    browse_cache: HashMap<String, Arc<[u8]>>,
    verb_ids: Vec<i32>,
}

impl Ss14Peer {
    fn new(
        peer_id: PeerId,
        addr: SocketAddr,
        icon_size: i32,
        default_view: (i32, i32),
        initial_verb_count: usize,
    ) -> Self {
        let placeholder_uid = Uuid::nil();
        Self {
            peer_id,
            addr,
            lifecycle: PeerLifecycle::AwaitingLoginStart,
            username: String::new(),
            user_id: placeholder_uid,
            patron_tier: None,
            auth_verified: false,
            hwids: Vec::new(),
            joined_emitted: false,
            scene: Ss14PlayerScene::new(placeholder_uid, "", 1),
            last_acked_tick: 0,
            force_full_state: true,
            entity_event_seq: 1,
            last_processed_input: 0,
            client_info: MsgUpdateClientInfo::new(icon_size, default_view.0, default_view.1),
            browse_cache: HashMap::new(),
            verb_ids: (0..initial_verb_count as i32).collect(),
        }
    }

    #[inline]
    pub fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    #[inline]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    #[inline]
    pub fn username(&self) -> &str {
        &self.username
    }

    #[inline]
    pub fn user_id(&self) -> Uuid {
        self.user_id
    }

    #[inline]
    pub fn is_in_game(&self) -> bool {
        matches!(self.lifecycle, PeerLifecycle::InGame)
    }

    #[inline]
    pub fn auth_verified(&self) -> bool {
        self.auth_verified
    }

    #[inline]
    pub fn last_acked_tick(&self) -> u32 {
        self.last_acked_tick
    }

    #[inline]
    pub fn scene(&self) -> &Ss14PlayerScene {
        &self.scene
    }

    #[inline]
    pub fn scene_mut(&mut self) -> &mut Ss14PlayerScene {
        &mut self.scene
    }

    #[inline]
    pub fn client_info(&self) -> MsgUpdateClientInfo {
        self.client_info
    }

    /// Force a full state resync (`from_sequence = 0`, `force_send_reliably = true`) on next flush.
    #[inline]
    pub fn request_full_state(&mut self) {
        self.force_full_state = true;
    }

    /// Advance the client's `last_processed_input` sequence number echoed in `GameState`.
    #[inline]
    pub fn set_last_processed_input(&mut self, seq: u32) {
        self.last_processed_input = seq;
    }

    fn next_event_seq(&mut self) -> u32 {
        let seq = self.entity_event_seq;
        self.entity_event_seq = self.entity_event_seq.wrapping_add(1).max(1);
        seq
    }
}

struct AuthVerifyOutcome {
    peer_id: PeerId,
    result: Result<VerifiedSs14User, String>,
}

/// Complete pure-Rust SS14 / OpenDream session orchestrator.
pub struct Ss14Server {
    schema: &'static ProtocolSchema,
    keypair: ServerKeyPair,
    auth_mode: AuthMode,
    auth_client: AuthClient,
    public_address: Option<String>,
    tick_rate: u16,
    max_peers: usize,
    icon_size: i32,
    default_view: (i32, i32),
    dmf_source: Option<String>,

    start_time: Instant,
    current_tick: u32,
    mapped_strings: MappedStrings,
    manifest: Arc<ManifestStore>,
    status: Arc<RwLock<Ss14StatusSnapshot>>,
    http: Option<Ss14HttpServer>,
    hub: Option<HubAdvertiser>,
    lidgren: LidgrenServer,
    local_addr: SocketAddr,

    resources: ResourceRegistry,
    global_browse_cache: HashMap<String, Arc<[u8]>>,
    appearances: AppearanceInterner,
    verbs: Vec<VerbInfo>,
    verb_index: HashMap<String, i32>,
    base_hidden_verb_ids: Vec<i32>,
    peers: HashMap<PeerId, Ss14Peer>,

    auth_tx: Sender<AuthVerifyOutcome>,
    auth_rx: Receiver<AuthVerifyOutcome>,
}

impl Ss14Server {
    /// Load the static MIT `OpenDreamClient` pack + preloaded DM resources, bind TCP HTTP
    /// and UDP Lidgren on the shared port, optionally launch `HubAdvertiser`, and start serving.
    pub fn start(mut config: Ss14ServerConfig) -> Result<Self> {
        let schema = ProtocolSchema::opendream_299_2_2();
        let keypair = match config.server_secret_key {
            Some(secret) => ServerKeyPair::from_secret_bytes(secret),
            None => ServerKeyPair::generate(),
        };

        // 1. Load static MIT OpenDreamClient pack into ManifestStore
        let mut manifest_builder = ManifestStore::builder();
        load_client_pack_into_manifest(&config.client_pack, &mut manifest_builder)?;

        // 2. Inject preloaded static world DM resources under Rsc/<id> + ResourceRegistry
        let mut resources = ResourceRegistry::new();
        for (res_id, path, bytes) in config.static_resources.drain(..) {
            if res_id == 0 {
                continue;
            }
            let shared: Arc<[u8]> = Arc::from(bytes);
            manifest_builder
                .add_rsc(res_id, shared.to_vec())
                .with_context(|| format!("failed to add static resource Rsc/{res_id} ({path})"))?;
            resources.insert_static(res_id, &path, shared);
        }

        let manifest = Arc::new(
            manifest_builder
                .build()
                .context("failed to build SS14 ACZ ManifestStore")?,
        );

        // 3. Synchronize status snapshot with server public key and auth mode
        config.status.server_pub_key_b64 = keypair.public_key_b64();
        config.status.auth_mode = config.auth_mode;
        config.status.players = 0;
        let status = Arc::new(RwLock::new(config.status));

        // 4. Bind TCP HTTP + UDP Lidgren on the SAME port (retry if port == 0 collides on UDP)
        config.lidgren.max_peers = config.max_peers.max(1);
        let (http, lidgren, local_addr) = bind_shared_http_and_udp(
            config.bind_ip,
            config.port,
            Arc::clone(&status),
            Arc::clone(&manifest),
            config.lidgren,
        )?;

        // 5. Optionally launch HubAdvertiser if public_address and hub_urls are both set
        let hub = match (&config.public_address, config.hub_urls.is_empty()) {
            (Some(addr), false) if !addr.trim().is_empty() => {
                let mut hub_cfg = HubConfig::new(addr.trim());
                hub_cfg.hub_urls = config.hub_urls.clone();
                Some(HubAdvertiser::start(hub_cfg).context("failed to start SS14 HubAdvertiser")?)
            }
            _ => None,
        };

        // 6. Initialize global verb registry (standard 9 movement verbs + initial world verbs)
        let mut verbs = Vec::new();
        let mut verb_index = HashMap::new();
        let mut base_hidden_verb_ids = Vec::new();
        for &mv in &STANDARD_MOVEMENT_VERBS {
            let id = verbs.len() as i32;
            verb_index.insert(normalize_verb_key(mv), id);
            base_hidden_verb_ids.push(id);
            verbs.push(VerbInfo::hidden_client_verb(mv));
        }
        for info in config.initial_verbs {
            let Some(raw_name) = info.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let key = normalize_verb_key(raw_name);
            if verb_index.contains_key(&key) {
                continue;
            }
            let id = verbs.len() as i32;
            verb_index.insert(key, id);
            if info.hidden_attribute {
                base_hidden_verb_ids.push(id);
            }
            verbs.push(info);
        }

        // 7. Build deterministic MappedStrings dictionary
        let mut seed_strings: Vec<String> = vec![
            "Map 1".into(),
            "Grid 1".into(),
            "Eye".into(),
            "mapwindow.map".into(),
            "outputwindow.output".into(),
            "Status".into(),
            "IC".into(),
            "OOC".into(),
            "Commands".into(),
            "Object".into(),
        ];
        for &mv in &STANDARD_MOVEMENT_VERBS {
            seed_strings.push(mv.to_string());
        }
        for v in &verbs {
            if let Some(name) = &v.name {
                seed_strings.push(name.clone());
            }
            if let Some(cat) = &v.category {
                if !cat.is_empty() {
                    seed_strings.push(cat.clone());
                }
            }
        }
        seed_strings.extend(config.extra_mapped_strings);
        let mapped_strings = MappedStrings::from_strings(seed_strings);

        let (auth_tx, auth_rx) = mpsc::channel();
        let auth_client = AuthClient::new(config.auth_server_url);

        Ok(Self {
            schema,
            keypair,
            auth_mode: config.auth_mode,
            auth_client,
            public_address: config.public_address,
            tick_rate: config.tick_rate.max(1),
            max_peers: config.max_peers.max(1),
            icon_size: config.icon_size.max(1),
            default_view: config.default_view,
            dmf_source: config.dmf_source,
            start_time: Instant::now(),
            current_tick: 1,
            mapped_strings,
            manifest,
            status,
            http: Some(http),
            hub,
            lidgren,
            local_addr,
            resources,
            global_browse_cache: HashMap::new(),
            appearances: AppearanceInterner::new(),
            verbs,
            verb_index,
            base_hidden_verb_ids,
            peers: HashMap::new(),
            auth_tx,
            auth_rx,
        })
    }

    /// Bound shared TCP+UDP socket address.
    #[inline]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Protocol schema used by this server (`OpenDream 299.2.2`).
    #[inline]
    pub fn schema(&self) -> &'static ProtocolSchema {
        self.schema
    }

    /// Server X25519 keypair.
    #[inline]
    pub fn keypair(&self) -> &ServerKeyPair {
        &self.keypair
    }

    /// Immutable ACZ manifest store served over HTTP.
    #[inline]
    pub fn manifest(&self) -> &Arc<ManifestStore> {
        &self.manifest
    }

    /// Pre-shared `MappedStrings` dictionary.
    #[inline]
    pub fn mapped_strings(&self) -> &MappedStrings {
        &self.mapped_strings
    }

    /// Current simulation tick counter (`>= 1`).
    #[inline]
    pub fn current_tick(&self) -> u32 {
        self.current_tick
    }

    /// Shared status snapshot lock for live updates.
    #[inline]
    pub fn status(&self) -> &Arc<RwLock<Ss14StatusSnapshot>> {
        &self.status
    }

    /// Update the live status snapshot in-place (preserving `server_pub_key_b64` and `auth_mode`).
    pub fn update_status(&self, f: impl FnOnce(&mut Ss14StatusSnapshot)) {
        let mut guard = match self.status.write() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        f(&mut guard);
        guard.server_pub_key_b64 = self.keypair.public_key_b64();
        guard.auth_mode = self.auth_mode;
    }

    /// Immutable reference to the resource registry.
    #[inline]
    pub fn resources(&self) -> &ResourceRegistry {
        &self.resources
    }

    /// Mutable reference to the resource registry.
    #[inline]
    pub fn resources_mut(&mut self) -> &mut ResourceRegistry {
        &mut self.resources
    }

    /// Register a dynamic resource and return its non-zero `u32` ID.
    pub fn register_dynamic_resource(&mut self, path: Option<&str>, bytes: Vec<u8>) -> u32 {
        self.resources.register_dynamic(path, bytes)
    }

    /// Update an existing dynamic resource and notify all `InGame` peers via `MsgNotifyResourceUpdate`.
    pub fn notify_resource_update(&mut self, resource_id: u32, bytes: Vec<u8>) -> Result<()> {
        self.resources.update_bytes(resource_id, bytes);
        let wire = MsgNotifyResourceUpdate {
            resource_id: resource_id as i32,
        }
        .encode(self.schema)?;
        let targets: Vec<PeerId> = self
            .peers
            .values()
            .filter(|p| p.is_in_game())
            .map(|p| p.peer_id)
            .collect();
        for peer_id in targets {
            let _ = self.send_reliable(peer_id, &wire);
        }
        Ok(())
    }

    /// Intern an appearance in the server's content-addressed [`AppearanceInterner`].
    pub fn intern_appearance(&mut self, appearance: DreamAppearance) -> u32 {
        self.appearances.intern(appearance)
    }

    /// Acquire an additional refcount on an existing appearance ID.
    pub fn acquire_appearance(&mut self, id: u32) -> bool {
        self.appearances.acquire(id)
    }

    /// Release one refcount on an appearance ID (`id = 0` remains pinned).
    pub fn release_appearance(&mut self, id: u32) {
        self.appearances.release(id);
    }

    /// Immutable reference to the underlying [`AppearanceInterner`].
    #[inline]
    pub fn appearances(&self) -> &AppearanceInterner {
        &self.appearances
    }

    /// Sweep all unreferenced appearances (refcount == 0, never `id = 0`) and
    /// broadcast `RemoveAppearancesEvent` to all `InGame` peers.
    pub fn sweep_unused_appearances(&mut self) -> Result<usize> {
        let removed = self.appearances.sweep_unused();
        let count = removed.len();
        if count == 0 {
            return Ok(0);
        }
        let ev = RemoveAppearancesEvent {
            appearances: removed,
        };
        let tick = self.current_tick;
        let targets: Vec<PeerId> = self
            .peers
            .values()
            .filter(|p| p.is_in_game())
            .map(|p| p.peer_id)
            .collect();
        for peer_id in targets {
            if let Some(peer) = self.peers.get_mut(&peer_id) {
                let seq = peer.next_event_seq();
                let msg = ev.into_msg_entity(tick, seq, self.schema, &self.mapped_strings);
                let wire = msg.encode(self.schema)?;
                let _ = self.send_reliable(peer_id, &wire);
            }
        }
        Ok(count)
    }

    /// Number of currently `InGame` peers.
    pub fn in_game_peer_count(&self) -> usize {
        self.peers.values().filter(|p| p.is_in_game()).count()
    }

    /// Total connected peers (including handshaking).
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    /// Immutable reference to a peer by ID.
    #[inline]
    pub fn peer(&self, peer_id: PeerId) -> Option<&Ss14Peer> {
        self.peers.get(&peer_id)
    }

    /// Mutable reference to a peer by ID.
    #[inline]
    pub fn peer_mut(&mut self, peer_id: PeerId) -> Option<&mut Ss14Peer> {
        self.peers.get_mut(&peer_id)
    }

    /// Mutable reference to a peer's [`Ss14PlayerScene`].
    #[inline]
    pub fn scene_mut(&mut self, peer_id: PeerId) -> Option<&mut Ss14PlayerScene> {
        self.peers.get_mut(&peer_id).map(|p| &mut p.scene)
    }

    /// Look up a registered verb's name by its numeric `verb_id`.
    pub fn verb_name(&self, verb_id: i32) -> Option<&str> {
        self.verb_info(verb_id).and_then(|v| v.name.as_deref())
    }

    /// Look up a registered [`VerbInfo`] by its numeric `verb_id`.
    pub fn verb_info(&self, verb_id: i32) -> Option<&VerbInfo> {
        usize::try_from(verb_id)
            .ok()
            .and_then(|idx| self.verbs.get(idx))
    }

    /// All globally registered verbs indexed by `verb_id`.
    #[inline]
    pub fn verbs(&self) -> &[VerbInfo] {
        &self.verbs
    }

    /// Register a new global verb (or return existing ID if already registered),
    /// broadcasting `RegisterVerbEvent` to all `InGame` peers when newly added.
    pub fn register_verb(&mut self, info: VerbInfo) -> Result<i32> {
        let name = info
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("cannot register verb with empty name"))?;
        let key = normalize_verb_key(name);
        if let Some(&existing) = self.verb_index.get(&key) {
            return Ok(existing);
        }
        let verb_id = self.verbs.len() as i32;
        self.verb_index.insert(key, verb_id);
        if info.hidden_attribute {
            self.base_hidden_verb_ids.push(verb_id);
        }
        self.verbs.push(info.clone());

        let ev = RegisterVerbEvent {
            verb_id,
            verb_info: info,
        };
        let payload = ev.encode_payload(self.schema, &self.mapped_strings);
        let tick = self.current_tick;
        let targets: Vec<PeerId> = self
            .peers
            .values()
            .filter(|p| p.is_in_game())
            .map(|p| p.peer_id)
            .collect();
        for peer_id in targets {
            if let Some(peer) = self.peers.get_mut(&peer_id) {
                let seq = peer.next_event_seq();
                let wire = MsgEntity::system_message(tick, seq, payload.clone())
                    .encode(self.schema)?;
                let _ = self.send_reliable(peer_id, &wire);
            }
        }
        Ok(verb_id)
    }

    /// Update the active verb list granted to `peer_id` (always preserving the 9 standard
    /// hidden movement verbs and any pre-registered hidden client verbs like `KeyDown`/`KeyUp`).
    pub fn update_peer_verbs(&mut self, peer_id: PeerId, visible_verbs: &[VerbInfo]) -> Result<()> {
        let mut ids = self.base_hidden_verb_ids.clone();
        for verb in visible_verbs {
            let id = self.register_verb(verb.clone())?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if !peer.is_in_game() || peer.verb_ids == ids {
            return Ok(());
        }
        peer.verb_ids = ids.clone();
        let seq = peer.next_event_seq();
        let ev = UpdateClientVerbsEvent { verb_ids: ids };
        let wire = ev
            .into_msg_entity(self.current_tick, seq, self.schema, &self.mapped_strings)
            .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    /// Disconnect a peer with `reason` and remove its session state.
    pub fn disconnect_peer(&mut self, peer_id: PeerId, reason: &str) {
        let _ = self.lidgren.disconnect(peer_id, reason);
        self.appearances.remove_client(peer_id.0);
        self.peers.remove(&peer_id);
        self.sync_player_count();
    }

    /// Advance the server's network loop, process incoming UDP packets and completed
    /// background auth verifications, and return all resulting [`Ss14ClientEvent`]s.
    pub fn poll(&mut self) -> Vec<Ss14ClientEvent> {
        self.poll_at(Instant::now())
    }

    /// Deterministic-clock variant of [`Self::poll`].
    pub fn poll_at(&mut self, now: Instant) -> Vec<Ss14ClientEvent> {
        let mut events = Vec::new();

        // 1. Drain completed background auth server verifications without blocking UDP.
        while let Ok(outcome) = self.auth_rx.try_recv() {
            self.handle_auth_verify_outcome(outcome);
        }

        // 2. Poll Lidgren UDP transport (receives datagrams, sends ACKs/Pongs/retransmits, handles timeouts).
        let lidgren_events = self.lidgren.poll(now);
        for ev in lidgren_events {
            match ev {
                LidgrenEvent::Connected { peer_id, addr, .. } => {
                    let peer = Ss14Peer::new(
                        peer_id,
                        addr,
                        self.icon_size,
                        self.default_view,
                        self.verbs.len(),
                    );
                    self.peers.insert(peer_id, peer);
                }
                LidgrenEvent::Data {
                    peer_id, payload, ..
                } => {
                    self.handle_peer_data(peer_id, &payload, &mut events);
                }
                LidgrenEvent::Disconnected { peer_id, reason } => {
                    self.appearances.remove_client(peer_id.0);
                    if let Some(peer) = self.peers.remove(&peer_id) {
                        self.sync_player_count();
                        if peer.joined_emitted {
                            events.push(Ss14ClientEvent::Disconnected { peer_id, reason });
                        }
                    }
                }
            }
        }

        events
    }

    /// Flush `MsgState` (plus `NewAppearancesEvent` / screen overlay events when
    /// changed) for a single `InGame` peer on the current tick.
    ///
    /// Always emits a `MsgState` for every `InGame` peer — sending a minimal empty
    /// delta heartbeat when the scene has no pending changes so `Robust.Client`'s
    /// `ClientGameStateManager` fills its jitter buffer and continuously advances
    /// `CurTick` even on static maps. Returns `true` if a `MsgState` was transmitted.
    pub fn flush_peer_state(&mut self, peer_id: PeerId) -> Result<bool> {
        let Some(peer) = self.peers.get(&peer_id) else {
            return Ok(false);
        };
        if !peer.is_in_game() {
            return Ok(false);
        }
        let tick = self.current_tick;
        let force_full = peer.force_full_state || !peer.scene.has_sent_initial();
        if !force_full && !peer.scene.has_pending_changes() {
            let empty_state = {
                let peer = self.peers.get_mut(&peer_id).unwrap();
                peer.scene.build_empty_tick(tick, peer.last_processed_input)
            };
            let state_wire =
                MsgState::new(empty_state).encode(self.schema, &self.mapped_strings)?;
            self.send_reliable(peer_id, &state_wire)?;
            return Ok(true);
        }

        let required_ids = peer.scene.referenced_appearance_ids(force_full);

        // 1. Send NewAppearancesEvent strictly BEFORE MsgState referencing new appearance IDs!
        if let Some(new_apps) = self
            .appearances
            .drain_new_for_client(peer_id.0, required_ids)?
        {
            let seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let wire = new_apps
                .into_msg_entity(tick, seq, self.schema, &self.mapped_strings)
                .encode(self.schema)?;
            self.send_reliable(peer_id, &wire)?;
        }

        // 2. Build full or incremental GameState + screen overlay events
        let (diff, remove_wires, add_wires) = {
            let peer = self.peers.get_mut(&peer_id).unwrap();
            let diff = peer.scene.build_tick_diff(
                tick,
                peer.last_processed_input,
                force_full,
                self.schema,
            );
            peer.force_full_state = false;

            let mut rem_wires = Vec::with_capacity(diff.screen_removes.len());
            for rem in &diff.screen_removes {
                let seq = peer.next_event_seq();
                rem_wires.push(
                    rem.into_msg_entity(tick, seq, self.schema, &self.mapped_strings)
                        .encode(self.schema)?,
                );
            }

            let mut add_wires = Vec::with_capacity(diff.screen_adds.len());
            for add in &diff.screen_adds {
                let seq = peer.next_event_seq();
                add_wires.push(
                    add.into_msg_entity(tick, seq, self.schema, &self.mapped_strings)
                        .encode(self.schema)?,
                );
            }
            (diff, rem_wires, add_wires)
        };

        // 3. Emit screen removals BEFORE deleting their entities in MsgState
        for wire in remove_wires {
            self.send_reliable(peer_id, &wire)?;
        }

        // 4. Emit MsgState (ReliableOrdered ch 0 guarantees strict ordering after NewAppearancesEvent
        //    and prevents silent delta baseline gaps on UDP packet loss)
        let state_wire = MsgState::new(diff.game_state).encode(self.schema, &self.mapped_strings)?;
        self.send_reliable(peer_id, &state_wire)?;

        // 5. Emit screen additions AFTER spawning their entities in MsgState
        for wire in add_wires {
            self.send_reliable(peer_id, &wire)?;
        }

        Ok(true)
    }

    /// Advance the server tick counter and emit a `MsgState` (full, delta, or empty
    /// heartbeat) for every `InGame` peer. Returns the number of peers flushed.
    pub fn flush_all_states(&mut self) -> Result<usize> {
        let peer_ids: Vec<PeerId> = self
            .peers
            .values()
            .filter(|p| p.is_in_game())
            .map(|p| p.peer_id)
            .collect();
        if peer_ids.is_empty() {
            return Ok(0);
        }
        self.current_tick = self.current_tick.wrapping_add(1).max(1);
        let mut sent = 0usize;
        for peer_id in peer_ids {
            if self.flush_peer_state(peer_id)? {
                sent += 1;
            }
        }
        Ok(sent)
    }

    // ------------------------------------------------------------------------
    // Outbound OpenDream Gameplay / UI Message Senders
    // ------------------------------------------------------------------------

    pub fn send_output(&mut self, peer_id: PeerId, msg: &MsgOutput) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_browse(&mut self, peer_id: PeerId, msg: &MsgBrowse) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    /// Cache a `browse_rsc` file for `peer_id` and notify `OpenDreamClient` via `MsgBrowseResource`.
    pub fn send_browse_resource(
        &mut self,
        peer_id: PeerId,
        filename: String,
        data: Arc<[u8]>,
    ) -> Result<()> {
        let data_hash = blake2b_256_bytes(&data);
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.browse_cache.insert(filename.clone(), Arc::clone(&data));
        }
        let wire = MsgBrowseResource {
            filename,
            data_hash,
        }
        .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    /// Store a file in the server-wide fallback `browse_rsc` cache.
    pub fn register_global_browse_resource(&mut self, filename: String, data: Arc<[u8]>) {
        self.global_browse_cache.insert(filename, data);
    }

    pub fn send_sound(&mut self, peer_id: PeerId, msg: &MsgSound) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_sound_query(&mut self, peer_id: PeerId, prompt_id: i32) -> Result<()> {
        let wire = MsgSoundQuery { prompt_id }.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_stat_panels(&mut self, peer_id: PeerId, msg: &MsgUpdateStatPanels) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_select_stat_panel(&mut self, peer_id: PeerId, panel: String) -> Result<()> {
        let wire = MsgSelectStatPanel { stat_panel: panel }.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_winset(&mut self, peer_id: PeerId, control_id: String, params: String) -> Result<()> {
        let wire = MsgWinSet { control_id, params }.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_winget(
        &mut self,
        peer_id: PeerId,
        prompt_id: i32,
        control_id: String,
        query_value: String,
    ) -> Result<()> {
        let wire = MsgWinGet {
            prompt_id,
            control_id,
            query_value,
        }
        .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_winclone(
        &mut self,
        peer_id: PeerId,
        control_id: String,
        clone_id: String,
    ) -> Result<()> {
        let wire = MsgWinClone {
            control_id,
            clone_id,
        }
        .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_winexists(
        &mut self,
        peer_id: PeerId,
        prompt_id: i32,
        control_id: String,
    ) -> Result<()> {
        let wire = MsgWinExists {
            prompt_id,
            control_id,
        }
        .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_alert(&mut self, peer_id: PeerId, msg: &MsgAlert) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_prompt(&mut self, peer_id: PeerId, msg: &MsgPrompt) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_prompt_list(&mut self, peer_id: PeerId, msg: &MsgPromptList) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_link(&mut self, peer_id: PeerId, url: String) -> Result<()> {
        let wire = MsgLink { url }.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_ftp(
        &mut self,
        peer_id: PeerId,
        resource_id: i32,
        suggested_name: String,
    ) -> Result<()> {
        let wire = MsgFtp {
            resource_id,
            suggested_name,
        }
        .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_flick(&mut self, peer_id: PeerId, event: &FlickEvent) -> Result<()> {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if !peer.is_in_game() {
            return Ok(());
        }
        let seq = peer.next_event_seq();
        let payload = event.encode_payload(self.schema, &self.mapped_strings);
        let wire = MsgEntity::system_message(self.current_tick, seq, payload).encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_animation(&mut self, peer_id: PeerId, event: &AnimationEvent) -> Result<()> {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if !peer.is_in_game() {
            return Ok(());
        }
        let seq = peer.next_event_seq();
        let payload = event.encode_payload(self.schema, &self.mapped_strings);
        let wire = MsgEntity::system_message(self.current_tick, seq, payload).encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    /// Update a peer's `MsgUpdateClientInfo` (e.g. when `client.view` or `show_popup_menus` changes).
    pub fn update_client_info(
        &mut self,
        peer_id: PeerId,
        info: MsgUpdateClientInfo,
    ) -> Result<()> {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if peer.client_info == info {
            return Ok(());
        }
        peer.client_info = info;
        if peer.is_in_game() {
            let wire = info.encode(self.schema)?;
            self.send_reliable(peer_id, &wire)?;
        }
        Ok(())
    }

    /// Gracefully disconnect all peers and stop background HTTP and Hub threads.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        let peer_ids: Vec<PeerId> = self.peers.keys().copied().collect();
        for peer_id in peer_ids {
            let _ = self.lidgren.disconnect(peer_id, "Server shutting down");
        }
        self.peers.clear();
        if let Some(hub) = self.hub.take() {
            hub.stop();
        }
        if let Some(http) = self.http.take() {
            http.shutdown();
        }
    }

    // ------------------------------------------------------------------------
    // Internal Protocol Handshake & Dispatch
    // ------------------------------------------------------------------------

    fn send_reliable(&mut self, peer_id: PeerId, payload: &[u8]) -> Result<()> {
        self.lidgren
            .send_bytes(peer_id, NetDeliveryMethod::ReliableOrdered, 0, payload)
    }

    fn current_time_ticks_100ns(&self) -> i64 {
        let elapsed = self.start_time.elapsed();
        let secs = elapsed.as_secs() as i64;
        let sub_100ns = (elapsed.subsec_nanos() / 100) as i64;
        secs.saturating_mul(10_000_000).saturating_add(sub_100ns)
    }

    fn sync_player_count(&self) {
        let count = self.in_game_peer_count() as u32;
        if let Ok(mut guard) = self.status.write() {
            guard.players = count;
        }
    }

    fn handle_peer_data(
        &mut self,
        peer_id: PeerId,
        payload: &[u8],
        out_events: &mut Vec<Ss14ClientEvent>,
    ) {
        let state_tag = match self.peers.get(&peer_id).map(|p| &p.lifecycle) {
            Some(PeerLifecycle::AwaitingLoginStart) => 0,
            Some(PeerLifecycle::AwaitingEncryptionResponse { .. }) => 1,
            Some(PeerLifecycle::AwaitingAuthVerify { .. }) => 2,
            Some(PeerLifecycle::Bootstrapping { .. }) => 3,
            Some(PeerLifecycle::AwaitingInterfaceAck) => 4,
            Some(PeerLifecycle::InGame) => 5,
            None => return,
        };

        match state_tag {
            0 => self.handle_login_start(peer_id, payload),
            1 => self.handle_encryption_response(peer_id, payload),
            2 => {
                // Ignore spurious packets until background auth verification completes.
            }
            3..=5 => self.handle_post_login_message(peer_id, payload, out_events),
            _ => {}
        }
    }

    fn handle_login_start(&mut self, peer_id: PeerId, payload: &[u8]) {
        let login = match MsgLoginStart::decode(payload) {
            Ok(m) => m,
            Err(e) => {
                self.disconnect_peer(peer_id, &format!("Malformed MsgLoginStart: {e}"));
                return;
            }
        };

        if login.can_auth && self.auth_mode != AuthMode::Disabled {
            let verify_token = random_verify_token();
            let enc_req = MsgEncryptionRequest {
                verify_token: verify_token.to_vec(),
                public_key: if login.need_pub_key {
                    self.keypair.public_key_bytes().to_vec()
                } else {
                    Vec::new()
                },
                want_hwid: false,
            };
            let wire = enc_req.encode();
            if self.send_reliable(peer_id, &wire).is_err() {
                self.disconnect_peer(peer_id, "Failed to send MsgEncryptionRequest");
                return;
            }
            if let Some(peer) = self.peers.get_mut(&peer_id) {
                peer.lifecycle = PeerLifecycle::AwaitingEncryptionResponse {
                    login,
                    verify_token,
                };
            }
            return;
        }

        if self.auth_mode == AuthMode::Required {
            self.disconnect_peer(peer_id, "SS14 account authentication is required");
            return;
        }

        // Guest login path
        let raw_name = login.user_name.trim();
        let guest_name = if raw_name.is_empty() {
            format!("guest@{}", peer_id.0)
        } else {
            raw_name.to_string()
        };
        let guest_uid = Uuid::new_v4();

        let success = MsgLoginSuccess {
            is_guest_branch: true,
            user_name: guest_name.clone(),
            user_id: guest_uid,
            patron_tier: None,
            login_type: LoginType::Guest,
        };
        if self.send_reliable(peer_id, &success.encode()).is_err() {
            self.disconnect_peer(peer_id, "Failed to send MsgLoginSuccess");
            return;
        }

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.username = guest_name.clone();
            peer.user_id = guest_uid;
            peer.patron_tier = None;
            peer.auth_verified = false;
            peer.hwids.clear();
            peer.scene = Ss14PlayerScene::new(guest_uid, guest_name, 1);
        }

        self.send_post_login_bootstrap(peer_id);
    }

    fn handle_encryption_response(&mut self, peer_id: PeerId, payload: &[u8]) {
        let resp = match MsgEncryptionResponse::decode(payload) {
            Ok(r) => r,
            Err(e) => {
                self.disconnect_peer(peer_id, &format!("Malformed MsgEncryptionResponse: {e}"));
                return;
            }
        };

        let (login, verify_token) = match self.peers.get(&peer_id).map(|p| &p.lifecycle) {
            Some(PeerLifecycle::AwaitingEncryptionResponse {
                login,
                verify_token,
            }) => (login.clone(), *verify_token),
            _ => return,
        };

        let shared_secret = match self
            .keypair
            .unseal_encryption_response(&resp.sealed_data, &verify_token)
        {
            Ok(s) => s,
            Err(e) => {
                self.disconnect_peer(peer_id, &format!("Encryption handshake failed: {e}"));
                return;
            }
        };

        let auth_hash = auth_hash_b64url(&shared_secret, &self.keypair.public_key_bytes());
        let user_id = resp.user_id;

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.lifecycle = PeerLifecycle::AwaitingAuthVerify {
                login,
                shared_secret,
                requested_user_id: user_id,
            };
        }

        let auth_client = self.auth_client.clone();
        let server_url = self.public_address.clone();
        let tx = self.auth_tx.clone();
        let spawn_res = thread::Builder::new()
            .name(format!("ss14-auth-{}", peer_id.0))
            .spawn(move || {
                let result = auth_client
                    .verify_has_joined(user_id, &auth_hash, server_url.as_deref())
                    .map_err(|e| e.to_string());
                let _ = tx.send(AuthVerifyOutcome { peer_id, result });
            });
        if let Err(e) = spawn_res {
            self.disconnect_peer(peer_id, &format!("Failed to start auth verification: {e}"));
        }
    }

    fn handle_auth_verify_outcome(&mut self, outcome: AuthVerifyOutcome) {
        let peer_id = outcome.peer_id;
        let (login, shared_secret, requested_user_id) =
            match self.peers.get(&peer_id).map(|p| &p.lifecycle) {
                Some(PeerLifecycle::AwaitingAuthVerify {
                    login,
                    shared_secret,
                    requested_user_id,
                }) => (login.clone(), *shared_secret, *requested_user_id),
                _ => return,
            };

        let verified = match outcome.result {
            Ok(v) if v.user_id == requested_user_id => v,
            Ok(_) => {
                self.disconnect_peer(peer_id, "Authentication userId mismatch");
                return;
            }
            Err(err) => {
                self.disconnect_peer(peer_id, &format!("Authentication failed: {err}"));
                return;
            }
        };

        // Enable XChaCha20-Poly1305 AEAD transport BEFORE sending MsgLoginSuccess when requested!
        if login.encrypt {
            if let Err(e) = self
                .lidgren
                .enable_encryption(peer_id, NetEncryption::new_server(&shared_secret))
            {
                self.disconnect_peer(peer_id, &format!("Failed to enable transport encryption: {e}"));
                return;
            }
        }

        let success = MsgLoginSuccess {
            is_guest_branch: false,
            user_name: verified.user_name.clone(),
            user_id: verified.user_id,
            patron_tier: verified.patron_tier.clone(),
            login_type: LoginType::LoggedIn,
        };
        if self.send_reliable(peer_id, &success.encode()).is_err() {
            self.disconnect_peer(peer_id, "Failed to send MsgLoginSuccess");
            return;
        }

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.username = verified.user_name.clone();
            peer.user_id = verified.user_id;
            peer.patron_tier = verified.patron_tier;
            peer.auth_verified = true;
            peer.hwids = verified.hwids;
            peer.scene = Ss14PlayerScene::new(verified.user_id, verified.user_name, 1);
        }

        self.send_post_login_bootstrap(peer_id);
    }

    fn send_post_login_bootstrap(&mut self, peer_id: PeerId) {
        let st_wire = MsgStringTableEntries::from_schema(self.schema).encode();
        let mapstr_wire = match MsgMapStrServerHandshake::from_dict(&self.mapped_strings)
            .encode(self.schema)
        {
            Ok(w) => w,
            Err(e) => {
                self.disconnect_peer(peer_id, &format!("Encode MsgMapStrServerHandshake failed: {e}"));
                return;
            }
        };
        let transfer_wire = match MsgTransferInit::disabled().encode(self.schema) {
            Ok(w) => w,
            Err(e) => {
                self.disconnect_peer(peer_id, &format!("Encode MsgTransferInit failed: {e}"));
                return;
            }
        };

        if self.send_reliable(peer_id, &st_wire).is_err()
            || self.send_reliable(peer_id, &mapstr_wire).is_err()
            || self.send_reliable(peer_id, &transfer_wire).is_err()
        {
            self.disconnect_peer(peer_id, "Failed to send bootstrap messages");
            return;
        }

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.lifecycle = PeerLifecycle::Bootstrapping {
                mapstr_done: false,
                transfer_done: false,
                bootstrap_sent: false,
                player_list_requested: false,
            };
        }
    }

    fn maybe_finish_bootstrap(&mut self, peer_id: PeerId) {
        let (should_send_sync, should_send_player_list) =
            match self.peers.get_mut(&peer_id).map(|p| &mut p.lifecycle) {
                Some(PeerLifecycle::Bootstrapping {
                    mapstr_done,
                    transfer_done,
                    bootstrap_sent,
                    player_list_requested,
                }) => {
                    if *mapstr_done && *transfer_done && !*bootstrap_sent {
                        *bootstrap_sent = true;
                        (true, *player_list_requested)
                    } else {
                        (false, false)
                    }
                }
                _ => return,
            };

        if !should_send_sync {
            return;
        }

        let hostname = self
            .status
            .read()
            .map(|s| s.name.clone())
            .unwrap_or_else(|_| "DMRun Server".to_string());

        let sync = MsgSyncTimeBase {
            tick: self.current_tick,
            time_ticks_100ns: self.current_time_ticks_100ns(),
        };
        let convars = MsgConVars {
            tick: self.current_tick,
            vars: vec![
                ("net.tickrate".into(), CvarValue::Int(i32::from(self.tick_rate))),
                ("game.hostname".into(), CvarValue::String(hostname)),
                (
                    "net.max_connections".into(),
                    CvarValue::Int(self.max_peers as i32),
                ),
                ("game.time_scale".into(), CvarValue::Float(1.0)),
            ],
        };

        let sync_wire = match sync.encode(self.schema) {
            Ok(w) => w,
            Err(_) => return,
        };
        let cvar_wire = match convars.encode(self.schema) {
            Ok(w) => w,
            Err(_) => return,
        };
        if self.send_reliable(peer_id, &sync_wire).is_err()
            || self.send_reliable(peer_id, &cvar_wire).is_err()
        {
            self.disconnect_peer(peer_id, "Failed to send timebase/convars");
            return;
        }

        if should_send_player_list {
            self.send_player_list_and_interface(peer_id);
        }
    }

    fn send_player_list_and_interface(&mut self, peer_id: PeerId) {
        let players: Vec<PlayerListEntry> = self
            .peers
            .values()
            .filter(|p| {
                matches!(
                    p.lifecycle,
                    PeerLifecycle::Bootstrapping { .. }
                        | PeerLifecycle::AwaitingInterfaceAck
                        | PeerLifecycle::InGame
                )
            })
            .map(|p| PlayerListEntry {
                user_id: p.user_id,
                name: p.username.clone(),
                status: if p.is_in_game() {
                    SessionStatus::InGame
                } else {
                    SessionStatus::Connected
                },
            })
            .collect();

        let plist_wire = match (MsgPlayerList { players }).encode(self.schema) {
            Ok(w) => w,
            Err(_) => return,
        };
        let iface_wire = match MsgLoadInterface::from_dmf(self.dmf_source.as_deref())
            .encode(self.schema)
        {
            Ok(w) => w,
            Err(_) => return,
        };

        if self.send_reliable(peer_id, &plist_wire).is_err()
            || self.send_reliable(peer_id, &iface_wire).is_err()
        {
            self.disconnect_peer(peer_id, "Failed to send player list or interface");
            return;
        }

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.lifecycle = PeerLifecycle::AwaitingInterfaceAck;
        }
    }

    fn handle_ack_load_interface(
        &mut self,
        peer_id: PeerId,
        out_events: &mut Vec<Ss14ClientEvent>,
    ) {
        if !matches!(
            self.peers.get(&peer_id).map(|p| &p.lifecycle),
            Some(PeerLifecycle::AwaitingInterfaceAck)
        ) {
            return;
        }

        let all_apps = self.appearances.snapshot_for_client(peer_id.0);
        let apps_wire = match all_apps.encode(self.schema) {
            Ok(w) => w,
            Err(_) => return,
        };

        let (info_wire, verbs_wire, update_verbs_wire, joined_ev) = {
            let Some(peer) = self.peers.get_mut(&peer_id) else {
                return;
            };
            let info_wire = match peer.client_info.encode(self.schema) {
                Ok(w) => w,
                Err(_) => return,
            };

            let all_verbs = AllVerbsEvent {
                verbs: self.verbs.clone(),
            };
            let seq1 = peer.next_event_seq();
            let verbs_wire = match all_verbs
                .into_msg_entity(self.current_tick, seq1, self.schema, &self.mapped_strings)
                .encode(self.schema)
            {
                Ok(w) => w,
                Err(_) => return,
            };

            let verb_ids: Vec<i32> = (0..self.verbs.len() as i32).collect();
            peer.verb_ids = verb_ids.clone();
            let seq2 = peer.next_event_seq();
            let update_verbs_wire = match (UpdateClientVerbsEvent { verb_ids })
                .into_msg_entity(self.current_tick, seq2, self.schema, &self.mapped_strings)
                .encode(self.schema)
            {
                Ok(w) => w,
                Err(_) => return,
            };

            peer.lifecycle = PeerLifecycle::InGame;
            peer.joined_emitted = true;
            peer.force_full_state = true;

            let ev = Ss14ClientEvent::Joined {
                peer_id,
                username: peer.username.clone(),
                user_id: peer.user_id,
                ip: peer.addr.ip(),
                auth_verified: peer.auth_verified,
                hwids: peer.hwids.clone(),
            };
            (info_wire, verbs_wire, update_verbs_wire, ev)
        };

        if self.send_reliable(peer_id, &apps_wire).is_err()
            || self.send_reliable(peer_id, &info_wire).is_err()
            || self.send_reliable(peer_id, &verbs_wire).is_err()
            || self.send_reliable(peer_id, &update_verbs_wire).is_err()
        {
            self.disconnect_peer(peer_id, "Failed to send initial OpenDream game data");
            return;
        }

        self.sync_player_count();
        out_events.push(joined_ev);
    }

    fn handle_post_login_message(
        &mut self,
        peer_id: PeerId,
        payload: &[u8],
        out_events: &mut Vec<Ss14ClientEvent>,
    ) {
        let Some(&msg_id) = payload.first() else {
            return;
        };
        let Some(msg_name) = self.schema.msg_name(msg_id) else {
            return;
        };

        match msg_name {
            "MsgMapStrClientHandshake" => {
                let Ok(msg) = MsgMapStrClientHandshake::decode(payload, self.schema) else {
                    return;
                };
                if msg.needs_strings {
                    if let Ok(wire) =
                        MsgMapStrStrings::from_dict(&self.mapped_strings).encode(self.schema)
                    {
                        let _ = self.send_reliable(peer_id, &wire);
                    }
                }
                if let Some(peer) = self.peers.get_mut(&peer_id) {
                    if let PeerLifecycle::Bootstrapping { mapstr_done, .. } = &mut peer.lifecycle {
                        *mapstr_done = true;
                    }
                }
                self.maybe_finish_bootstrap(peer_id);
            }
            "MsgTransferAckInit" => {
                if MsgTransferAckInit::decode(payload, self.schema).is_err() {
                    return;
                }
                if let Some(peer) = self.peers.get_mut(&peer_id) {
                    if let PeerLifecycle::Bootstrapping { transfer_done, .. } = &mut peer.lifecycle
                    {
                        *transfer_done = true;
                    }
                }
                self.maybe_finish_bootstrap(peer_id);
            }
            "MsgPlayerListReq" => {
                if MsgPlayerListReq::decode(payload, self.schema).is_err() {
                    return;
                }
                let ready_now = match self.peers.get_mut(&peer_id).map(|p| &mut p.lifecycle) {
                    Some(PeerLifecycle::Bootstrapping {
                        bootstrap_sent,
                        player_list_requested,
                        ..
                    }) => {
                        *player_list_requested = true;
                        *bootstrap_sent
                    }
                    _ => false,
                };
                if ready_now {
                    self.send_player_list_and_interface(peer_id);
                }
            }
            "MsgAckLoadInterface" => {
                if MsgAckLoadInterface::decode(payload, self.schema).is_ok() {
                    self.handle_ack_load_interface(peer_id, out_events);
                }
            }
            "MsgStateAck" => {
                if let Ok(ack) = MsgStateAck::decode(payload, self.schema) {
                    if let Some(peer) = self.peers.get_mut(&peer_id) {
                        peer.last_acked_tick = peer.last_acked_tick.max(ack.tick);
                    }
                }
            }
            "MsgStateRequestFull" => {
                if MsgStateRequestFull::decode(payload, self.schema).is_ok() {
                    if let Some(peer) = self.peers.get_mut(&peer_id) {
                        peer.force_full_state = true;
                    }
                }
            }
            "MsgRequestResource" => {
                if let Ok(req) = MsgRequestResource::decode(payload, self.schema) {
                    if req.resource_id > 0 {
                        if let Some(bytes) = self.resources.get_bytes(req.resource_id as u32) {
                            let resp = MsgResource {
                                resource_id: req.resource_id,
                                resource_data: bytes.to_vec(),
                            };
                            if let Ok(wire) = resp.encode(self.schema) {
                                let _ = self.send_reliable(peer_id, &wire);
                            }
                        }
                    }
                }
            }
            "MsgLookupResource" => {
                if let Ok(req) = MsgLookupResource::decode(payload, self.schema) {
                    let found = self.resources.lookup_path(&req.resource_path_or_ref);
                    let resp = MsgLookupResourceResponse {
                        resource_id: found.unwrap_or(0) as i32,
                        resource_path_or_ref: req.resource_path_or_ref,
                        success: found.is_some(),
                    };
                    if let Ok(wire) = resp.encode(self.schema) {
                        let _ = self.send_reliable(peer_id, &wire);
                    }
                }
            }
            "MsgBrowseResourceRequest" => {
                if let Ok(req) = MsgBrowseResourceRequest::decode(payload, self.schema) {
                    let data = self
                        .peers
                        .get(&peer_id)
                        .and_then(|p| p.browse_cache.get(&req.filename).cloned())
                        .or_else(|| self.global_browse_cache.get(&req.filename).cloned())
                        .or_else(|| {
                            let base = req.filename.rsplit(['/', '\\']).next()?;
                            self.peers
                                .get(&peer_id)
                                .and_then(|p| p.browse_cache.get(base).cloned())
                                .or_else(|| self.global_browse_cache.get(base).cloned())
                        });
                    if let Some(bytes) = data {
                        let resp = MsgBrowseResourceResponse {
                            filename: req.filename,
                            data: bytes.to_vec(),
                        };
                        if let Ok(wire) = resp.encode(self.schema) {
                            let _ = self.send_reliable(peer_id, &wire);
                        }
                    }
                }
            }
            "MsgTopic" => {
                if let Ok(msg) = crate::opendream::MsgTopic::decode(payload, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::Topic {
                            peer_id,
                            query: msg.query,
                        });
                    }
                }
            }
            "MsgPromptResponse" => {
                if let Ok(msg) = MsgPromptResponse::decode(payload, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::PromptResponse {
                            peer_id,
                            prompt_id: msg.prompt_id,
                            value: msg.value,
                        });
                    }
                }
            }
            "MsgSelectStatPanel" => {
                if let Ok(msg) = MsgSelectStatPanel::decode(payload, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::SelectStatPanel {
                            peer_id,
                            stat_panel: msg.stat_panel,
                        });
                    }
                }
            }
            "MsgSoundQueryResponse" => {
                if let Ok(msg) = MsgSoundQueryResponse::decode(payload, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::SoundQueryResponse {
                            peer_id,
                            prompt_id: msg.prompt_id,
                            sounds: msg.sounds,
                        });
                    }
                }
            }
            "MsgCommandRepeatStart" => {
                if let Ok(msg) = MsgCommandRepeat::decode(payload, true, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::CommandRepeat {
                            peer_id,
                            start: true,
                            command: msg.command,
                        });
                    }
                }
            }
            "MsgCommandRepeatStop" => {
                if let Ok(msg) = MsgCommandRepeat::decode(payload, false, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::CommandRepeat {
                            peer_id,
                            start: false,
                            command: msg.command,
                        });
                    }
                }
            }
            "MsgEntity" => {
                let Ok(ent_msg) = MsgEntity::decode(payload, self.schema) else {
                    return;
                };
                if !self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                    return;
                }
                if ent_msg.payload.is_empty() {
                    return;
                }
                let Ok(ev) = ClientEntityEvent::decode_payload(
                    &ent_msg.payload,
                    self.schema,
                    &self.mapped_strings,
                ) else {
                    return;
                };
                match ev {
                    ClientEntityEvent::AtomClicked(event) => {
                        out_events.push(Ss14ClientEvent::AtomClicked { peer_id, event });
                    }
                    ClientEntityEvent::AtomDragged(event) => {
                        out_events.push(Ss14ClientEvent::AtomDragged { peer_id, event });
                    }
                    ClientEntityEvent::StatClicked(event) => {
                        out_events.push(Ss14ClientEvent::StatClicked { peer_id, event });
                    }
                    ClientEntityEvent::MouseEntered(event) => {
                        out_events.push(Ss14ClientEvent::MouseEntered { peer_id, event });
                    }
                    ClientEntityEvent::MouseExited(event) => {
                        out_events.push(Ss14ClientEvent::MouseExited { peer_id, event });
                    }
                    ClientEntityEvent::MouseMove(event) => {
                        out_events.push(Ss14ClientEvent::MouseMove { peer_id, event });
                    }
                    ClientEntityEvent::ExecuteVerb(event) => {
                        let verb_name = self.verb_name(event.verb_id).map(str::to_string);
                        out_events.push(Ss14ClientEvent::ExecuteVerb {
                            peer_id,
                            event,
                            verb_name,
                        });
                    }
                    ClientEntityEvent::RegisterRepeatVerb(event) => {
                        let verb_name = self.verb_name(event.verb_id).map(str::to_string);
                        out_events.push(Ss14ClientEvent::RegisterRepeatVerb {
                            peer_id,
                            event,
                            verb_name,
                        });
                    }
                    ClientEntityEvent::UnregisterRepeatVerb(event) => {
                        let verb_name = self.verb_name(event.verb_id).map(str::to_string);
                        out_events.push(Ss14ClientEvent::UnregisterRepeatVerb {
                            peer_id,
                            event,
                            verb_name,
                        });
                    }
                    ClientEntityEvent::Unknown { .. } => {}
                }
            }
            // Benign client messages that require no action on our pure-Rust server.
            "MsgConVars" | "MsgConCmd" | "MsgInputCmds" | "MsgConCompletion" => {}
            _ => {}
        }
    }
}

impl Drop for Ss14Server {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn missing_pack_hint(path: &Path) -> String {
    format!(
        "SS14 client pack '{}' is missing or empty.\n\
         Build the static MIT OpenDreamClient pack first with:\n  \
           ./tools/ss14-client-pack/build-client-pack.sh --out /tmp/ss14-client-pack-out\n\
         Then pass `--ss14-client-pack /tmp/ss14-client-pack-out/Content.Client.zip` (or the directory).",
        path.display()
    )
}

fn load_client_pack_into_manifest(
    path: &Path,
    builder: &mut crate::http::ManifestBuilder,
) -> Result<()> {
    if !path.exists() {
        bail!("{}", missing_pack_hint(path));
    }

    let before = builder.len();
    if path.is_file() {
        builder
            .add_zip_file(path)
            .with_context(|| format!("failed to load SS14 client pack zip '{}'", path.display()))?;
    } else if path.is_dir() {
        let nested_zip = path.join("Content.Client.zip");
        let use_nested_zip = nested_zip.is_file() && !path.join("Assemblies").is_dir();
        if use_nested_zip {
            builder.add_zip_file(&nested_zip).with_context(|| {
                format!(
                    "failed to load SS14 client pack zip '{}'",
                    nested_zip.display()
                )
            })?;
        } else {
            builder.add_directory(path).with_context(|| {
                format!(
                    "failed to load SS14 client pack directory '{}'",
                    path.display()
                )
            })?;
        }
    } else {
        bail!("{}", missing_pack_hint(path));
    }

    if builder.len() == before {
        bail!("{}", missing_pack_hint(path));
    }
    Ok(())
}

fn bind_shared_http_and_udp(
    bind_ip: IpAddr,
    port: u16,
    status: Arc<RwLock<Ss14StatusSnapshot>>,
    manifest: Arc<ManifestStore>,
    lidgren_cfg: LidgrenConfig,
) -> Result<(Ss14HttpServer, LidgrenServer, SocketAddr)> {
    let attempts = if port == 0 { 8 } else { 1 };
    let mut last_err: Option<anyhow::Error> = None;

    for _ in 0..attempts {
        let http_cfg = Ss14HttpConfig::new(
            SocketAddr::new(bind_ip, port),
            Arc::clone(&status),
            Arc::clone(&manifest),
        );
        let http = Ss14HttpServer::start(http_cfg)?;
        let bound_addr = http.local_addr();
        match LidgrenServer::bind(bound_addr, lidgren_cfg.clone()) {
            Ok(lidgren) => return Ok((http, lidgren, bound_addr)),
            Err(err) => {
                http.shutdown();
                last_err = Some(err);
                if port != 0 {
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow!("failed to bind shared SS14 TCP+UDP port {port}")))
}
