// NativeBridge v2: bidirectional JSON over WebSocket transport between the
// Rust native-client loopback server (ui_bridge.rs) and the Unified Native UI Shell
// (both Launcher and In-Game overlays + Settings/Telemetry Drawer + Frameless Chrome).

import type { ServerMsg } from './protocol.js';
import type { DrawOp } from './sprites.js';

/** Secondary map sprite batch produced by Rust's scene::flatten::extract_submap_batches. */
export interface SubmapBatch {
  ops: DrawOp[];
  width: number;
  height: number;
  iconSize: number;
  tickMs?: number;
  worldTime?: number;
}

export type ThemeMode = 'dark' | 'light' | 'system';
export type ThemeStyle = 'default' | 'flat';
import type { GraphicsQuality, QualityPreset } from './graphics-quality.js';
export type GraphicsPresetId = QualityPreset;
export type GpuPreference = 'auto' | 'low_power' | 'high_performance';
export type SsoProviderKind = 'server_handoff' | 'oauth2_pkce' | 'hub_passport';
export type ResizeDir = 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw';
export type ToastSeverity = 'info' | 'success' | 'warning' | 'error';

export interface SsoProviderConfig {
  id: string;
  label: string;
  labelEn?: string | null;
  kind: SsoProviderKind;
  entryUrl: string;
  loginUrl?: string | null;
  serverMatch: string[];
  allowedOrigins: string[];
  iconUrl?: string | null;
}

export interface NativeRenderSettings {
  preset: GraphicsPresetId;
  resolutionScale: number;
  smoothCamera: boolean;
  antiAliasing: GraphicsQuality['antiAliasing'] | 'sharp_bilinear' | 'xbr_lite' | boolean;
  smoothLighting?: boolean;
  bloom?: GraphicsQuality['bloom'];
  tonemap?: GraphicsQuality['tonemap'];
  sharpening?: number;
  hidpiMaptext?: boolean;
  atmosphere?: boolean;
  scalingMode?: GraphicsQuality['scalingMode'];
  mapScaling?: GraphicsQuality['scalingMode'];
  gi2d?: boolean;
  fogOfWar: boolean;
  radianceCascades: boolean;
  giIntensity: number;
  volumetricBeams?: boolean;
  volumetric_beams?: boolean;
  dustDensity?: number;
  vsync: boolean;
  /** 0 = Unlimited (or Follow Display Refresh Rate when vsync=true), otherwise FPS cap (e.g. 30, 60, 90, 120, 144, 165, 240). */
  maxFps: number;
  /** Detected active monitor refresh rate in Hz (e.g. 60, 144, 165, 240), if reported by the OS. */
  displayRefreshHz?: number | null;
  /** Skip heavy multi-pass plane filters (bloom/AO/blur) on low-end GPUs. */
  reducePlaneFilters?: boolean;
  /** Preferred GPU adapter selection on hybrid-graphics systems (takes effect on restart). */
  gpuPreference?: GpuPreference;
}

export interface NativeAudioSettings {
  muted: boolean;
  master: number;
  music: number;
  sfx: number;
  ambience: number;
  spatialAcoustics: boolean;
  occlusionStrength: number;
  reverbAmount: number;
}

export interface NativeBackendsInfo {
  audio: string;
  webview: string;
  gpu: string;
  gpuBackend: string;
  gpuDeviceType: string;
}

export interface WindowStateMsg {
  t: 'window_state';
  maximized: boolean;
  fullscreen: boolean;
  frameless?: boolean;
  isGameWindow?: boolean;
  platform?: 'windows' | 'linux' | 'macos' | string;
}

export interface NativeSettingsStateMsg {
  t: 'native_settings_state';
  themeMode: ThemeMode;
  themeStyle?: ThemeStyle;
  uiScale: number;
  locale: 'zh-Hans' | 'en' | string;
  playerName: string;
  preferBinaryView: boolean;
  autoSaveReplayOnExit?: boolean;
  developerMode?: boolean;
  render: NativeRenderSettings;
  audio: NativeAudioSettings;
  directoryMirrors: string[];
  ssoProviders: SsoProviderConfig[];
  backends: NativeBackendsInfo;
}

export interface MegaAtlasTelemetry {
  activeLayers: number;
  maxLayers: number;
  entries: number;
  utilization: number;
  evictions: number;
}

export interface AcousticTelemetry {
  inVacuum: boolean;
  listenerInVacuum: boolean;
  wallsOccluded: number;
  lowpassCutoffHz: number;
  reverbMix: number;
  vacuumAttenuation: number;
  pan: number;
  occludedCuesTotal: number;
  spatialCuesTotal: number;
}

export interface NativeTelemetryMsg {
  t: 'native_telemetry';
  fps: number;
  avgFrameMs: number;
  p99FrameMs: number;
  frameHistoryMs: number[];
  gpu: string;
  backend: string;
  deviceType: string;
  drawCalls: number;
  spriteInstances: number;
  uploadedTextures: number;
  activePlanes: number;
  gpuParticlesActive: number;
  radianceCascadesEnabled: boolean;
  radianceCascadesMs: number;
  megaAtlas: MegaAtlasTelemetry;
  acoustic: AcousticTelemetry;
}

export interface FavoriteServerItem {
  name: string;
  address: string;
  description: string;
  featured?: boolean;
  webUrl?: string | null;
}

export interface DirectoryServerItem {
  id: string;
  name: string;
  address: string;
  webUrl?: string | null;
  tagline?: string | null;
  bannerUrl?: string | null;
  codebase?: string | null;
  language?: string | null;
  tags?: string[];
  players: number;
  maxPlayers?: number;
  authMode?: string;
  pubkeyAuth?: boolean;
  ssoLabel?: string | null;
  online: boolean;
  lastSeenMs?: number;
}

export interface DiscoveredMirrorItem {
  url: string;
  operator?: string;
  region?: string;
  lastVerifiedMs?: number;
}

export interface ServerAuthSsoInfo {
  enabled: boolean;
  providerId?: string | null;
  provider_id?: string | null;
  domain?: string | null;
  entryUrl?: string;
  entry_url?: string;
  loginUrl?: string;
  login_url?: string;
  label: string;
  labelEn?: string | null;
  label_en?: string | null;
}

export interface HubExternalProviderItem {
  id: string;
  label: string;
  labelEn?: string | null;
  label_en?: string | null;
  protocol?: string | null;
  iconUrl?: string | null;
  icon_url?: string | null;
}

export interface HubExternalPendingState {
  sessionId: string;
  providerId: string;
  mode: 'login' | 'link';
  authorizeUrl: string;
  hubOrigin?: string | null;
  address?: string | null;
  expiresAt?: number | null;
}

export interface SsoDomainSessionItem {
  domainKey: string;
  providerId: string;
  label: string;
  labelEn?: string | null;
  key: string;
  ckey: string;
  lastVerifiedAt?: number | null;
  stations: string[];
}

export interface ServerPassportHubInfo {
  enabled: boolean;
  issuer?: string | null;
  url?: string | null;
}

export interface ServerAuthConfigInfo {
  mode: string;
  pubkeyAuth?: boolean;
  pubkey_auth?: boolean;
  allowGuest?: boolean;
  mailEnabled?: boolean;
  mailAvailable?: boolean;
  byondNativeEnabled?: boolean;
  byondPort?: number | null;
  sso?: ServerAuthSsoInfo | null;
  passportHub?: ServerPassportHubInfo | null;
  passport_hub?: ServerPassportHubInfo | null;
}

export interface ServerProbeItem {
  online: boolean;
  /** A reachable /status may explicitly pause new admissions. Absent on legacy servers. */
  admissionOpen?: boolean;
  admissionPhase?: 'booting' | 'verifying' | 'shutting_down';
  rttMs?: number | null;
  error?: string | null;
  name?: string | null;
  players?: number | null;
  tagline?: string | null;
  bannerUrl?: string | null;
  codebase?: string | null;
  language?: string | null;
  tags?: string[];
  authConfig?: ServerAuthConfigInfo | null;
  byond?: {
    version?: string | null;
    players?: number | null;
    mode?: string | null;
    rttMs?: number | null;
  } | null;
}

export interface LocalDirEntryItem {
  name: string;
  path: string;
  isDir: boolean;
}

export interface RunningDmeInfo {
  path: string;
  httpUrl: string;
  pid?: number;
}

export interface StudioWorkspaceOption {
  label: string;
  path: string;
  hasDme: boolean;
}

export interface StudioAssetCounts {
  dmi: number;
  dmm: number;
  dme: number;
  gags: number;
  truncated?: boolean;
}

export interface StudioFleetInstance {
  id?: string;
  name: string;
  state: string;
  online: boolean;
  branch?: string;
  commit?: string | null;
  players: number;
  httpPort: number;
  connectUrl: string;
  pendingDeploy?: boolean;
  activeTestMerges?: number;
}

export interface LauncherStateMsg {
  t: 'launcher_state';
  version?: string;
  initialTab?: 'home' | 'sites' | 'host' | 'studio' | null;
  presetBrand?: {
    name?: string;
    tagline?: string;
    heroBanner?: string;
  } | null;
  favorites: FavoriteServerItem[];
  recentAddresses: string[];
  directory: {
    loading: boolean;
    activeMirror?: string | null;
    error?: string | null;
    servers: DirectoryServerItem[];
    discoveredMirrors: DiscoveredMirrorItem[];
  };
  probes: Record<string, ServerProbeItem>;
  sessions: Record<string, boolean>;
  ssoPending?: { address: string; providerId?: string | null } | null;
  ssoDomains?: SsoDomainSessionItem[];
  hubExternalProviders?: HubExternalProviderItem[];
  hubExternalPending?: HubExternalPendingState | null;
  localIdentityFingerprint?: string | null;
  pickedPath?: { target: string; path: string; seq: number } | null;
  local: {
    dir: string;
    entries: LocalDirEntryItem[];
    error?: string | null;
    runningDme?: RunningDmeInfo | null;
  };
  studio: {
    workspace: string;
    remoteUrl: string;
    remoteTokenSet: boolean;
    detectedWorkspaces: StudioWorkspaceOption[];
    assetCounts?: StudioAssetCounts | null;
    engineAvailable: boolean;
    enginePath?: string | null;
    studioDistAvailable: boolean;
    vscodeExtPath?: string | null;
    fleet: {
      remote: boolean;
      loading: boolean;
      error?: string | null;
      instances: StudioFleetInstance[];
    };
  };
}

export interface LauncherToastMsg {
  t: 'launcher_toast';
  message: string;
  severity?: ToastSeverity;
  ttlMs?: number;
  dismissible?: boolean;
  persistent?: boolean;
  action?: NativeActionKind;
  actionLabel?: string;
}

export interface LauncherAuthFeedbackMsg {
  t: 'launcher_auth_feedback';
  address?: string;
  message: string;
  isError?: boolean;
  cooldownSecs?: number;
  openModal?: boolean;
  closeModal?: boolean;
}

export type UpdaterStatus =
  | 'idle'
  | 'checking'
  | 'up_to_date'
  | 'available'
  | 'downloading'
  | 'verifying'
  | 'installing'
  | 'error';

export interface UpdaterStateMsg {
  t: 'updater_state';
  status: UpdaterStatus;
  currentVersion: string;
  latestVersion?: string | null;
  releaseNotes?: string | null;
  downloadUrl?: string | null;
  assetName?: string | null;
  progressPct?: number | null;
  downloadedBytes?: number | null;
  totalBytes?: number | null;
  error?: string | null;
}

export interface StudioEmbedOpenMsg {
  t: 'studio_embed_open';
  url: string;
  persona?: string;
  title?: string;
  rawUrl?: string;
}

export interface StudioEmbedCloseMsg {
  t: 'studio_embed_close';
}

export interface NativeInitMsg {
  t: 'native_init';
  serverUrl?: string;
  serverName?: string;
  playerKey?: string;
  locale?: string;
  storage?: Record<string, string>;
  version?: string;
}

export interface NativeStatusMsg {
  t: 'native_status';
  connected: boolean;
  fps?: number;
  gpu?: string;
  backend?: string;
  frameMs?: number;
  pingMs?: number | null;
  protocol?: string;
}

export interface NativeModeMsg {
  t: 'native_mode';
  mode: 'ingame' | 'launcher';
}

export interface NativeSessionResetMsg {
  t: 'native_session_reset';
}

export interface NativeSubmapOpsMsg {
  t: 'native_submap_ops';
  maps: Record<string, SubmapBatch>;
}

export interface NativeChatMsg {
  t: 'chat';
  text: string;
}

export interface NativeBrowseRscMsg {
  t: 'browse_rsc';
  name?: string;
  file?: string;
  url?: string;
}

export interface NativeViewMetaMsg {
  t: 'view_meta';
  width?: number;
  height?: number;
  rx?: number;
  ry?: number;
  iconSize?: number;
  tl?: number;
  wt?: number;
  pipeline?: boolean;
}

export interface InspectPlanesMsg {
  t: 'inspect_planes';
  id: number;
  graph: { id: number; plane: number; target?: string | null; source?: string | null; blend: number;
    filters?: import('./protocol.js').AppearanceFilter[] | null }[];
}

export type HostToShellMsg =
  | ({t:'acoustic_pulse'} & import('./acoustic-hud.js').AcousticPulse)
  | {t:'hover_target'; name?: string | null }
  | { t:'replay_state'; enabled?:boolean; source?:'local' | 'server'; files?:string[];
      replays?:import('./replay-browser.js').ReplayListing[]; message?:string;
      state?:import('./replay-player.js').ReplayState | null;
      player?:(Partial<Omit<import('./replay-player.js').ReplayState, 'minimap'>> & {
        camera?:number[];
        rate?:number;
        round_id?:string | number;
        export_formats?:{id:string; label:string; ext?:string; backend?:string}[];
        lighting_mode?:import('./replay-player.js').ReplayLightingMode;
        z_levels?:import('./replay-format.js').ReplayZLevelMeta[];
        minimap?:import('./replay-format.js').ReplayMinimapData | null;
      }) | null }
  | { t:'replay_export'; event:'progress' | 'done' | 'cancelled' | 'error';
      phase?:'preparing' | 'recording' | 'encoding' | 'finalizing';
      fraction?:number; tick?:number; startTick?:number; endTick?:number;
      filename?:string; path?:string; size?:number; error?:string }
  | {t:'local_replays' | 'server_replays'; replays:import('./replay-browser.js').ReplayListing[]}
  | InspectPlanesMsg
  | NativeInitMsg
  | NativeStatusMsg
  | NativeModeMsg
  | NativeSessionResetMsg
  | NativeSubmapOpsMsg
  | NativeChatMsg
  | NativeBrowseRscMsg
  | NativeViewMetaMsg
  | WindowStateMsg
  | NativeSettingsStateMsg
  | NativeTelemetryMsg
  | LauncherStateMsg
  | LauncherToastMsg
  | LauncherAuthFeedbackMsg
  | UpdaterStateMsg
  | StudioEmbedOpenMsg
  | StudioEmbedCloseMsg
  | ServerMsg;

export interface StageRectMsg {
  t: 'stage_rect';
  x: number;
  y: number;
  w: number;
  h: number;
  dpr: number;
  vw?: number;
  vh?: number;
  physX: number;
  physY: number;
  physW: number;
  physH: number;
}

export interface MapPointerMsg {
  t: 'map_pointer';
  kind: 'down' | 'up' | 'cancel' | 'move' | 'enter' | 'leave' | 'wheel';
  x: number;
  y: number;
  button: number;
  buttons: number;
  deltaY: number;
  deltaX?: number;
  shift: boolean;
  ctrl: boolean;
  alt: boolean;
}

export interface MapKeyMsg {
  t: 'map_key';
  kind: 'down' | 'up';
  code: string;
  key: string;
  shift: boolean;
  ctrl: boolean;
  alt: boolean;
  repeat: boolean;
}

export type NativeActionKind =
  | 'open_replay_file' | 'open_replays_dir' | 'delete_local_replay' | 'replay_control' | 'list_local_replays' | 'fetch_server_replays'
  | 'replay_export_video' | 'replay_export_dmrec' | 'replay_export_cancel'
  | 'save_pov_clip' | 'toggle_pov_recorder'
  | 'open_launcher'
  | 'open_launcher_window'
  | 'reconnect'
  | 'fullscreen'
  | 'toggle_settings'
  | 'toggle_f3'
  | 'set_quality'
  | 'set_volume'
  | 'set_locale'
  | 'quit'
  | 'window_drag'
  | 'window_resize'
  | 'window_minimize'
  | 'window_toggle_maximize'
  | 'window_close'
  | 'studio_draft_dirty'
  | 'update_settings'
  | 'set_telemetry_stream'
  | 'register_protocol'
  | 'save_sso_providers'
  | 'save_directory_mirrors'
  | 'launcher_refresh_directory'
  | 'launcher_probe_server'
  | 'launcher_launch_game'
  | 'launcher_save_favorite'
  | 'launcher_remove_favorite'
  | 'launcher_start_sso'
  | 'launcher_cancel_sso'
  | 'launcher_close_auth_modal'
  | 'launcher_logout_sso'
  | 'launcher_auth_submit'
  | 'launcher_pick_path'
  | 'launcher_scan_local'
  | 'launcher_run_local_dme'
  | 'launcher_stop_local_dme'
  | 'launcher_open_studio'
  | 'launcher_refresh_studio'
  | 'check_update'
  | 'install_update';

export interface SubmapMouseMsg {
  t: 'submap_mouse';
  kind: 'click' | 'mouse_down' | 'mouse_up' | 'mouse_drag' | 'mouse_drop' | 'mouse_entered' | 'mouse_exited' | 'mouse_move' | 'mouse_wheel' | 'context_menu';
  control: string;
  id: number;
  ix: number;
  iy: number;
  vx?: number;
  vy?: number;
  button?: 'left' | 'right' | 'middle';
  shift?: boolean;
  ctrl?: boolean;
  alt?: boolean;
  sl?: string;
  double?: boolean;
  dx?: number;
  dy?: number;
  x?: number;
  y?: number;
}

export type ShellToHostMsg =
  | { t: 'inspect'; id: number }
  | { t: 'telemetry' }
  | { t: 'shell_ready' }
  | StageRectMsg
  | { t: 'stage_focus'; focused: boolean }
  | MapPointerMsg
  | SubmapMouseMsg
  | MapKeyMsg
  | { t: 'topic'; href: string; window?: string }
  | { t: 'command'; text: string }
  | { t: 'winset_sync'; control: string; params: string }
  | { t: 'winget_reply'; id: number; values: Record<string, string> }
  | { t: 'prompt_reply'; id: number; value: string | null }
  | { t: 'context_menu_select'; id: number; proc: string; holder: number; verb: string; target: string }
  | { t: 'measure_reply'; id: number; width: number; height: number }
  | { t: 'render_icon_reply'; id: number; dataUrl: string; png: string }
  | { t: 'storage_set'; key: string; value: string }
  | { t: 'storage_remove'; key: string }
  | { t: 'storage_clear' }
  | { t: 'statpanel'; name: string }
  | { t: 'stat_click'; id: number }
  | { t: 'open_external'; url: string }
  | { t: 'native_action'; action: NativeActionKind; payload?: Record<string, unknown> };

export interface BridgeSocket {
  readonly readyState: number;
  onopen: ((ev: unknown) => void) | null;
  onclose: ((ev: unknown) => void) | null;
  onerror: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  send(data: string): void;
  close(code?: number, reason?: string): void;
}

export interface NativeBridgeOptions {
  url?: string;
  createSocket?: (url: string) => BridgeSocket;
  reconnectDelayMs?: number;
  maxReconnectDelayMs?: number;
  onMessage?: (msg: HostToShellMsg) => void;
  onOpen?: () => void;
  onClose?: () => void;
}

const WS_OPEN = 1;
const MAX_QUEUE = 256;

/** Extract the loopback auth token from the URL query string or dmrun_tok cookie. */
export function readBridgeToken(
  search = typeof location !== 'undefined' ? location.search : '',
  cookie = typeof document !== 'undefined' ? document.cookie : '',
  port = typeof location !== 'undefined' ? location.port : '',
): string {
  const sp = new URLSearchParams(search);
  const fromQuery = (sp.get('dmrun_tok') || sp.get('token') || '').trim();
  if (fromQuery) return fromQuery;
  const names = port ? [`dmrun_tok_${port}`, 'dmrun_tok'] : ['dmrun_tok'];
  for (const name of names) {
    const match = new RegExp(`(?:^|;\\s*)${name}=([^;]+)`).exec(cookie);
    if (match?.[1]) return decodeURIComponent(match[1].trim());
  }
  return '';
}

/** Build the loopback WebSocket URL (`ws://127.0.0.1:<port>/ws?token=<tok>`). */
export function bridgeWsUrl(
  loc: Pick<Location, 'protocol' | 'host' | 'search'> = location,
  cookie = typeof document !== 'undefined' ? document.cookie : '',
): string {
  const proto = loc.protocol === 'https:' ? 'wss:' : 'ws:';
  const token = readBridgeToken(loc.search, cookie);
  const query = token ? `?token=${encodeURIComponent(token)}` : '';
  return `${proto}//${loc.host}/ws${query}`;
}

/** Resilient JSON-over-WebSocket client for the Rust native UI bridge. */
export class NativeBridge {
  private ws: BridgeSocket | null = null;
  private queue: ShellToHostMsg[] = [];
  private disposed = false;
  private reconnectTimer: ReturnType<typeof setTimeout> | undefined;
  private reconnectDelay: number;
  private readonly baseReconnectDelay: number;
  private readonly maxReconnectDelay: number;
  private readonly url: string;
  private readonly createSocket: (url: string) => BridgeSocket;

  constructor(private readonly options: NativeBridgeOptions = {}) {
    this.url = options.url ?? bridgeWsUrl();
    this.createSocket = options.createSocket ?? ((url) => new WebSocket(url) as unknown as BridgeSocket);
    this.baseReconnectDelay = options.reconnectDelayMs ?? 250;
    this.maxReconnectDelay = options.maxReconnectDelayMs ?? 3000;
    this.reconnectDelay = this.baseReconnectDelay;
  }

  get connected(): boolean {
    return this.ws !== null && this.ws.readyState === WS_OPEN;
  }

  connect(): void {
    if (this.disposed) return;
    clearTimeout(this.reconnectTimer);
    this.reconnectTimer = undefined;
    const ws = this.createSocket(this.url);
    this.ws = ws;
    ws.onopen = () => {
      if (this.ws !== ws || this.disposed) return;
      this.reconnectDelay = this.baseReconnectDelay;
      ws.send(JSON.stringify({ t: 'shell_ready' } satisfies ShellToHostMsg));
      this.flushQueue();
      this.options.onOpen?.();
    };
    ws.onmessage = (ev) => {
      if (this.ws !== ws || this.disposed) return;
      if (typeof ev.data !== 'string') return;
      let parsed: unknown;
      try {
        parsed = JSON.parse(ev.data);
      } catch (error) {
        console.warn('[native-bridge] malformed JSON message', error);
        return;
      }
      if (!parsed || typeof parsed !== 'object' || typeof (parsed as { t?: unknown }).t !== 'string') return;
      this.options.onMessage?.(parsed as HostToShellMsg);
    };
    ws.onerror = () => {
      // onclose handles reconnect scheduling.
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.options.onClose?.();
      if (!this.disposed) this.scheduleReconnect();
    };
  }

  send(msg: ShellToHostMsg): void {
    if (this.disposed) return;
    if (this.ws && this.ws.readyState === WS_OPEN) {
      this.ws.send(JSON.stringify(msg));
      return;
    }
    // Coalesce repeated stage_rect updates while offline so only the latest rect is sent.
    if (msg.t === 'stage_rect') {
      const existing = this.queue.findIndex((item) => item.t === 'stage_rect');
      if (existing >= 0) {
        this.queue[existing] = msg;
        return;
      }
    }
    if (this.queue.length >= MAX_QUEUE) {
      // Never drop replies or discrete down/up/click commands ahead of noisy pointer moves.
      const dropMove = this.queue.findIndex((item) => item.t === 'map_pointer' && item.kind === 'move');
      const drop = dropMove >= 0 ? dropMove : this.queue.findIndex((item) => item.t === 'map_pointer');
      this.queue.splice(drop >= 0 ? drop : 0, 1);
    }
    this.queue.push(msg);
  }

  dispose(): void {
    this.disposed = true;
    clearTimeout(this.reconnectTimer);
    this.reconnectTimer = undefined;
    this.queue.length = 0;
    const ws = this.ws;
    this.ws = null;
    if (ws) {
      ws.onopen = ws.onclose = ws.onerror = ws.onmessage = null;
      try { ws.close(1000, 'dispose'); } catch { /* ignore */ }
    }
  }

  private flushQueue(): void {
    if (!this.ws || this.ws.readyState !== WS_OPEN || !this.queue.length) return;
    const pending = this.queue.splice(0);
    for (const msg of pending) {
      if (!this.ws || this.ws.readyState !== WS_OPEN) {
        this.queue.unshift(msg);
        break;
      }
      this.ws.send(JSON.stringify(msg));
    }
  }

  private scheduleReconnect(): void {
    clearTimeout(this.reconnectTimer);
    const delay = this.reconnectDelay;
    this.reconnectDelay = Math.min(this.maxReconnectDelay, Math.round(this.reconnectDelay * 1.6));
    this.reconnectTimer = setTimeout(() => this.connect(), delay);
  }
}
