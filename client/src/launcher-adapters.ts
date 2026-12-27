import {
  type DirectoryServerItem,
  type DiscoveredMirrorItem,
  type FavoriteServerItem,
  type NativeActionKind,
  type ShellToHostMsg,
  type SsoProviderConfig,
  type ThemeMode,
  type ThemeStyle,
} from './native-bridge.js';
import { defaultSettingsState, normalizeThemeStyle } from './settings-overlay.js';
import { type Locale, normalizeLocale, resolveLocaleDict } from './i18n-locales.js';
import { admissionPhase } from './launcher-stations.js';
import { type LauncherApp } from './launcher-app.js';
import { LAUNCHER_COPY, type CopyKey } from './launcher-copy.js';
import { detectDocumentLocale, replayText } from './replay-i18n.js';
import {
  type StudioPersona,
  type LauncherPickPathOpts,
  type LauncherPresetManifest,
  type HubAccountSummary,
  type HubExternalProviderItem,
  type LauncherStateSnapshot,
  type LauncherHostAdapter,
  DEFAULT_MIRRORS,
  isLegacyDefaultLocalFavorite,
  buildReleaseManifestUrls,
  deriveHubApiOrigins,
  decodeHubPassportSummary,
  normalizeHubAccount,
  normalizeHubExternalProviders,
  isValidReleasesManifest,
  usableStationAddress,
  normalizeHttpBase,
  buildDmrunProtocolUrl,
  buildDmrunStudioProtocolUrl,
  buildStudioRemoteUrl,
  resolveServerWebUrl,
  defaultLauncherState,
} from './launcher-core.js';

/** Native Desktop Launcher adapter — communicates exclusively over UiBridge v2 `native_action`. */
export class NativeLauncherAdapter implements LauncherHostAdapter {
  readonly mode = 'native' as const;
  constructor(private readonly send: (msg: ShellToHostMsg) => void) {}

  async listReplays(address='') {
    this.act('list_local_replays');
    const trimmed = address.trim();
    if (trimmed) this.act('fetch_server_replays',{address:trimmed});
  }
  openReplay(source?:File|string, assetBase?:string) {
    const raw = typeof source==='string' ? source.trim() : (source as (File & {path?:string}) | undefined)?.path?.trim();
    const payload=/^https?:/.test(raw ?? '') ? {url:raw} : {path:raw};
    this.act('open_replay_file',raw ? {...payload,...(assetBase && {asset_base_url:assetBase})} : (assetBase ? {asset_base_url:assetBase} : undefined));
  }
  deleteReplay(path:string) {
    const trimmed = path.trim();
    if (trimmed) this.act('delete_local_replay', { path: trimmed });
  }
  openReplayDir() {
    this.act('open_replays_dir');
  }

  private act(action: NativeActionKind, payload?: Record<string, unknown>): void {
    this.send(payload ? { t: 'native_action', action, payload } : { t: 'native_action', action });
  }

  launchGame(opts: { address: string; title?: string; playerName?: string }): void {
    this.act('launcher_launch_game', {
      address: opts.address,
      ...(opts.title ? { title: opts.title } : {}),
      ...(opts.playerName ? { playerName: opts.playerName } : {}),
    });
  }

  probeServer(address: string): void {
    this.act('launcher_probe_server', { address });
  }

  refreshDirectory(mirror?: string): void {
    this.act('launcher_refresh_directory', mirror ? { mirror } : {});
  }

  saveFavorite(item: { name: string; address: string; description?: string }): void {
    this.act('launcher_save_favorite', item);
  }

  removeFavorite(address: string): void {
    this.act('launcher_remove_favorite', { address });
  }

  startSso(opts: { address: string; providerId?: string; action?: 'entry' | 'login' }): void {
    this.act('launcher_start_sso', opts);
  }

  cancelSso(): void {
    this.act('launcher_cancel_sso', {});
  }

  closeAuthModal(): void {
    this.act('launcher_close_auth_modal', {});
  }

  logoutSso(address: string, domainKey?: string): void {
    this.act('launcher_logout_sso', { address, ...(domainKey ? { domainKey } : {}) });
  }

  submitAuth(payload: Record<string, unknown>): void {
    this.act('launcher_auth_submit', payload);
  }

  pickPath(opts: LauncherPickPathOpts): void {
    this.act('launcher_pick_path', {
      target: opts.target,
      kind: opts.kind,
      ...(opts.initialDir ? { initialDir: opts.initialDir } : {}),
      ...(typeof opts.port === 'number' ? { port: opts.port } : {}),
      ...(typeof opts.lenient === 'boolean' ? { lenient: opts.lenient } : {}),
    });
  }

  scanLocal(opts: { dir?: string; parent?: boolean }): void {
    this.act('launcher_scan_local', opts);
  }

  runLocalDme(opts: { dmePath: string; port?: number; lenient?: boolean }): void {
    this.act('launcher_run_local_dme', opts);
  }

  stopLocalDme(): void {
    this.act('launcher_stop_local_dme');
  }

  openStudio(opts: { persona: StudioPersona; workspace?: string; remote?: boolean; remoteUrl?: string; remoteToken?: string }): void {
    this.act('launcher_open_studio', opts);
  }

  refreshStudio(opts: { workspace?: string; remote?: boolean; remoteUrl?: string; remoteToken?: string }): void {
    this.act('launcher_refresh_studio', opts);
  }

  openExternal(url: string): void {
    this.send({ t: 'open_external', url });
  }

  checkUpdate(): void {
    this.act('check_update');
  }

  installUpdate(): void {
    this.act('install_update');
  }

  windowDrag(): void {
    this.act('window_drag');
  }

  windowMinimize(): void {
    this.act('window_minimize');
  }

  windowToggleMaximize(): void {
    this.act('window_toggle_maximize');
  }

  setStudioDraftDirty(dirty: boolean): void {
    this.act('studio_draft_dirty', { dirty });
  }

  windowClose(): void {
    this.act('window_close');
  }

  updateSettings(patch: Record<string, unknown>): void {
    this.act('update_settings', patch);
  }

  saveSsoProviders(providers: SsoProviderConfig[]): void {
    this.act('save_sso_providers', { providers });
  }

  saveDirectoryMirrors(mirrors: string[], restoreDefaults?: boolean): void {
    this.act('save_directory_mirrors', { mirrors, ...(restoreDefaults ? { restoreDefaults: true } : {}) });
  }
}

export interface WebLauncherAdapterOptions {
  fetchImpl?: typeof fetch;
  storage?: Storage;
  openUrl?: (url: string, newTab?: boolean) => void;
  replaceUrl?: (url: string) => void;
  presetsUrl?: string;
  releasesUrl?: string;
  defaultMirrors?: string[];
  /** Optional explicit Hub API origin override (defaults to current page `http(s)` origin in Web mode). */
  hubOrigin?: string | null;
  /** Optional polling interval in ms for BYOND One-Click status checks (default 1500ms). */
  hubPollIntervalMs?: number;
}

const WEB_STORE_PREFIX = 'dmrun-web-launcher:';
const HUB_PASSPORT_STORAGE_KEY = 'hubPassport';
const PASSPORT_RETURN_SESSION_KEY = 'dmrun-web-launcher:passportReturn';
const DEFAULT_HUB_POLL_INTERVAL_MS = 1500;

/** Standalone Web Launcher adapter for Cloudflare Workers (`dmrun.org`). */
export function appendPassportHandoffFragment(
  targetUrl: string,
  passport: string,
  hubOrigin?: string | null,
): string {
  const trimmedPassport = passport.trim();
  if (!trimmedPassport.startsWith('dmrp1.')) return targetUrl;
  try {
    const parsed = new URL(targetUrl);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return targetUrl;
    const frag = new URLSearchParams(parsed.hash.startsWith('#') ? parsed.hash.slice(1) : parsed.hash);
    frag.set('dmrun_passport', trimmedPassport);
    const cleanOrigin = hubOrigin?.trim().replace(/\/+$/, '');
    if (cleanOrigin && /^https?:\/\//i.test(cleanOrigin)) {
      frag.set('dmrun_hub', cleanOrigin);
    }
    parsed.hash = frag.toString();
    return parsed.toString();
  } catch {
    return targetUrl;
  }
}

export function normalizePassportReturnUrl(raw: string | null | undefined): string | null {
  const trimmed = raw?.trim() ?? '';
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
    if (parsed.username || parsed.password) return null;
    parsed.hash = '';
    return parsed.toString();
  } catch {
    return null;
  }
}

export class WebLauncherAdapter implements LauncherHostAdapter {
  readonly mode = 'web' as const;
  async listReplays() {
    const locale = this.app?.getLocale() ?? detectDocumentLocale(typeof document !== 'undefined' ? document : null);
    const res = await this.fetchImpl('/api/replays',{cache:'no-store'});
    if (!res.ok) throw Error(replayText(locale, 'listingUnavailable'));
    const items = await res.json();
    const list = Array.isArray(items) ? items : items.replays ?? items.items ?? [];
    return list.map((row:import('./replay-browser.js').ReplayListing & {header?:object})=>({...row.header,...row}));
  }
  async replayDetails(id:string) {
    const locale = this.app?.getLocale() ?? detectDocumentLocale(typeof document !== 'undefined' ? document : null);
    const res=await this.fetchImpl('/api/replays/'+encodeURIComponent(id)+'/index');
    if (!res.ok) throw Error(replayText(locale, 'indexUnavailable'));
    const {index}=await res.json();
    return {markers:index.markers?.length, mobs:index.mobs?.length, player_count:index.player_count};
  }
  openReplay(source?:File|string, _assetBase?:string, openExport=false) {
    if (!source) return;
    const locale = this.app?.getLocale() ?? detectDocumentLocale(typeof document !== 'undefined' ? document : null);
    const frame=document.createElement('iframe');
    frame.title=replayText(locale, 'replayTitle');
    frame.style.cssText='position:fixed;inset:0;width:100%;height:100%;border:none;z-index:2147483600;background:#101219';
    const onMessage=(e:MessageEvent)=>{
      if (e.origin!==location.origin || e.source!==frame.contentWindow) return;
      if (e.data==='replay-ready') frame.contentWindow?.postMessage({source, locale, export: openExport},location.origin);
      if (e.data==='replay-close') {frame.remove();window.removeEventListener('message',onMessage);}
    };
    window.addEventListener('message',onMessage);
    frame.src=`./replay.html?replay=1&locale=${encodeURIComponent(locale)}${openExport ? '&export=1' : ''}`;
    document.body.append(frame);
  }
  private app: LauncherApp | null = null;
  private readonly fetchImpl: typeof fetch;
  private readonly storage: Storage | null;
  private readonly openUrl: (url: string, newTab?: boolean) => void;
  private readonly replaceUrl: (url: string) => void;
  private readonly presetsUrl: string;
  private readonly releasesUrl: string;
  private readonly defaultMirrors: string[];
  private readonly explicitHubOrigin: string | null | undefined;
  private readonly hubPollIntervalMs: number;
  private state: LauncherStateSnapshot = defaultLauncherState();
  private mirrors: string[];
  private ssoProviders: SsoProviderConfig[] = [];
  private hubPassport: string | null = null;
  private passportReturnTarget: string | null = null;
  private hubByondPollTimer: ReturnType<typeof setInterval> | null = null;
  private hubByondPollInFlight = false;
  private hubByondPollSessionId: string | null = null;
  private directoryRequest: AbortController | null = null;
  private readonly probeRequests = new Map<string, AbortController>();
  private readonly warmedStations = new Set<string>();
  private disposed = false;

  constructor(options: WebLauncherAdapterOptions = {}) {
    this.fetchImpl = options.fetchImpl ?? ((...args) => globalThis.fetch(...args));
    this.storage = options.storage ?? (typeof localStorage !== 'undefined' ? localStorage : null);
    this.openUrl = options.openUrl ?? ((url, newTab) => {
      if (typeof window === 'undefined') return;
      if (newTab) window.open(url, '_blank', 'noopener,noreferrer');
      else if (/^(?:byond|dmrun):\/\//i.test(url) && typeof document !== 'undefined' && document.body) {
        const a = document.createElement('a');
        a.href = url;
        a.style.display = 'none';
        document.body.append(a);
        a.click();
        a.remove();
      } else {
        window.location.href = url;
      }
    });
    this.replaceUrl = options.replaceUrl ?? (options.openUrl
      ? (url: string) => options.openUrl!(url, false)
      : (url: string) => {
          if (typeof window === 'undefined') return;
          if (typeof window.location?.replace === 'function') {
            window.location.replace(url);
          } else {
            window.location.href = url;
          }
        });
    this.presetsUrl = options.presetsUrl ?? '/launcher-presets.json';
    this.releasesUrl = options.releasesUrl ?? '/api/v1/releases';
    this.defaultMirrors = options.defaultMirrors ? [...options.defaultMirrors] : [...DEFAULT_MIRRORS];
    this.explicitHubOrigin = options.hubOrigin;
    this.hubPollIntervalMs = typeof options.hubPollIntervalMs === 'number' && options.hubPollIntervalMs >= 5
      ? options.hubPollIntervalMs
      : DEFAULT_HUB_POLL_INTERVAL_MS;
    this.mirrors = this.loadJson<string[]>('mirrors', this.defaultMirrors);
    this.ssoProviders = this.loadJson<SsoProviderConfig[]>('ssoProviders', []);
    const storedFavorites = this.loadJson<FavoriteServerItem[]>('favorites', []);
    const cleanedFavorites = Array.isArray(storedFavorites)
      ? storedFavorites.filter((fav) => fav && typeof fav === 'object' && !isLegacyDefaultLocalFavorite(fav))
      : [];
    this.state.favorites = cleanedFavorites;
    if (Array.isArray(storedFavorites) && cleanedFavorites.length !== storedFavorites.length) {
      this.saveJson('favorites', cleanedFavorites);
    }
    this.state.recentAddresses = this.loadJson<string[]>('recents', []);
    this.state.studio.remoteUrl = this.loadJson<string>('remoteStudioUrl', '');
    this.state.directory.activeMirror = this.mirrors[0] ?? DEFAULT_MIRRORS[0];
    this.restoreHubPassport();
  }

  private restoreHubPassport(): void {
    try {
      const raw = this.storage?.getItem(WEB_STORE_PREFIX + HUB_PASSPORT_STORAGE_KEY);
      if (!raw) return;
      let token = raw.trim();
      if (token.startsWith('"') && token.endsWith('"')) {
        try { token = String(JSON.parse(token)); } catch { /* keep raw */ }
      }
      const summary = decodeHubPassportSummary(token);
      if (!summary) {
        try { this.storage?.removeItem(WEB_STORE_PREFIX + HUB_PASSPORT_STORAGE_KEY); } catch { /* ignore */ }
        this.hubPassport = null;
        this.state.hubAccount = null;
        return;
      }
      this.hubPassport = token;
      this.state.hubAccount = summary;
    } catch {
      this.hubPassport = null;
      this.state.hubAccount = null;
    }
  }

  private persistHubPassport(passport: string, claims?: unknown, user?: unknown): boolean {
    const trimmed = passport.trim();
    const decoded = decodeHubPassportSummary(trimmed);
    const mergedRaw = {
      ...(user && typeof user === 'object' ? (user as Record<string, unknown>) : {}),
      ...(claims && typeof claims === 'object' ? (claims as Record<string, unknown>) : {}),
    };
    const fromClaims = normalizeHubAccount(mergedRaw);
    const summary: HubAccountSummary | null = decoded
      ? {
          ...decoded,
          ...(fromClaims
            ? {
                email: decoded.email ?? fromClaims.email ?? null,
                byondCkey: decoded.byondCkey ?? fromClaims.byondCkey ?? null,
                byondDisplayKey: decoded.byondDisplayKey ?? fromClaims.byondDisplayKey ?? null,
                byondVerified: decoded.byondVerified || fromClaims.byondVerified,
                hasDmrunAccount: typeof mergedRaw.has_dmrun_account === 'boolean'
                  ? mergedRaw.has_dmrun_account
                  : decoded.hasDmrunAccount,
              }
            : {}),
        }
      : fromClaims;
    if (!summary) return false;
    this.hubPassport = trimmed;
    try {
      this.storage?.setItem(WEB_STORE_PREFIX + HUB_PASSPORT_STORAGE_KEY, trimmed);
    } catch {
      /* ignore quota/private mode */
    }
    this.state.hubAccount = summary;
    this.state.hubByondPending = null;
    this.pushState();
    if (this.passportReturnTarget) {
      void this.tryCompletePassportReturn(trimmed);
    }
    return true;
  }

  private takePassportReturnFromLocation(): string | null {
    try {
      if (typeof window === 'undefined' || !window.location) return null;
      const params = new URLSearchParams(window.location.search);
      const raw = params.get('passport_return');
      if (!raw) return null;
      const clean = normalizePassportReturnUrl(raw);
      params.delete('passport_return');
      const nextSearch = params.toString();
      const nextUrl = window.location.pathname + (nextSearch ? `?${nextSearch}` : '') + window.location.hash;
      window.history?.replaceState?.(window.history.state, '', nextUrl);
      if (clean) {
        try { window.sessionStorage?.setItem(PASSPORT_RETURN_SESSION_KEY, clean); } catch { /* ignore */ }
      }
      return clean;
    } catch {
      return null;
    }
  }

  private takeExternalPassportHashFromLocation(): { passport?: string; error?: string } | null {
    try {
      if (typeof window === 'undefined' || !window.location?.hash) return null;
      const rawHash = window.location.hash.replace(/^#/, '');
      if (!rawHash.includes('dmrun_passport=') && !rawHash.includes('dmrun_auth_error=')) return null;
      const frag = new URLSearchParams(rawHash);
      const passport = frag.get('dmrun_passport')?.trim() || '';
      const error = frag.get('dmrun_auth_error')?.trim() || '';
      frag.delete('dmrun_passport');
      frag.delete('dmrun_hub');
      frag.delete('dmrun_ext_provider');
      frag.delete('dmrun_auth_error');
      const nextHash = frag.toString();
      const nextUrl = window.location.pathname + window.location.search + (nextHash ? `#${nextHash}` : '');
      window.history?.replaceState?.(window.history.state, '', nextUrl);
      if (passport.startsWith('dmrp1.')) return { passport };
      if (error) return { error };
      return null;
    } catch {
      return null;
    }
  }

  private async fetchHubAuthConfig(): Promise<void> {
    if (this.disposed) return;
    const res = await this.hubFetchJson('/api/v1/auth/config', { method: 'GET' });
    if (this.disposed || !res.ok) return;
    const providers: HubExternalProviderItem[] = normalizeHubExternalProviders(res.data.external_providers);
    this.state.hubExternalProviders = providers;
    this.pushState();
  }

  private lookupProbeFor(address: string, webUrl?: string | null): LauncherStateSnapshot['probes'][string] | undefined {
    const keys = [
      address.trim(),
      normalizeHttpBase(address),
      webUrl?.trim() ?? '',
      webUrl ? normalizeHttpBase(webUrl) : '',
    ].filter(Boolean);
    for (const key of keys) {
      if (this.state.probes[key]) return this.state.probes[key];
      const noSlash = key.replace(/\/+$/, '');
      if (this.state.probes[noSlash]) return this.state.probes[noSlash];
      const withSlash = `${noSlash}/`;
      if (this.state.probes[withSlash]) return this.state.probes[withSlash];
    }
    return undefined;
  }

  private passportIssuerMatches(authConfig: Record<string, unknown> | null | undefined, passport: string): boolean {
    if (!authConfig || typeof authConfig !== 'object') return false;
    const rawHub = (authConfig.passportHub ?? authConfig.passport_hub) as Record<string, unknown> | null | undefined;
    if (!rawHub || typeof rawHub !== 'object' || !rawHub.enabled) return false;
    const serverIssuer = typeof rawHub.issuer === 'string' ? normalizeHttpBase(rawHub.issuer) : '';
    const decoded = decodeHubPassportSummary(passport);
    const passportIssuer = decoded?.issuer ? normalizeHttpBase(decoded.issuer) : '';
    if (serverIssuer && passportIssuer && serverIssuer !== passportIssuer) return false;
    return true;
  }

  private async tryCompletePassportReturn(passport: string): Promise<void> {
    const target = this.passportReturnTarget;
    if (!target || this.disposed) return;
    const base = normalizeHttpBase(target);
    if (!base) {
      this.passportReturnTarget = null;
      return;
    }
    try {
      const res = await this.fetchImpl(`${base}/auth/config`, { cache: 'no-store' });
      if (!res.ok) return;
      const authCfg = (await res.json()) as Record<string, unknown>;
      if (!this.passportIssuerMatches(authCfg, passport)) return;
      this.passportReturnTarget = null;
      try { if (typeof window !== 'undefined') window.sessionStorage?.removeItem(PASSPORT_RETURN_SESSION_KEY); } catch { /* ignore */ }
      const handoffUrl = appendPassportHandoffFragment(
        target,
        passport,
        this.resolvePageOrigin() ?? 'https://dmrun.org',
      );
      this.replaceUrl(handoffUrl);
    } catch {
      /* target server unreachable or CORS unavailable; keep user on Hub */
    }
  }

  private clearHubPassport(): void {
    this.stopHubByondPoll();
    this.hubPassport = null;
    this.state.hubAccount = null;
    this.state.hubByondPending = null;
    try {
      this.storage?.removeItem(WEB_STORE_PREFIX + HUB_PASSPORT_STORAGE_KEY);
    } catch {
      /* ignore */
    }
    this.pushState();
  }

  getHubPassport(): string | null {
    if (!this.hubPassport) return null;
    if (!decodeHubPassportSummary(this.hubPassport)) {
      this.clearHubPassport();
      return null;
    }
    return this.hubPassport;
  }

  dispose(): void {
    this.disposed = true;
    this.directoryRequest?.abort();
    this.directoryRequest = null;
    for (const request of this.probeRequests.values()) request.abort();
    this.probeRequests.clear();
    this.stopHubByondPoll();
  }

  private resolvePageOrigin(): string | null {
    if (this.explicitHubOrigin !== undefined) return this.explicitHubOrigin;
    try {
      if (typeof window !== 'undefined' && window.location) {
        const proto = window.location.protocol;
        if (proto === 'http:' || proto === 'https:') {
          return window.location.origin;
        }
      }
    } catch {
      /* ignore */
    }
    return null;
  }

  private hubApiOrigins(preferredOrigin?: string | null): string[] {
    const base = deriveHubApiOrigins(
      this.mirrors.length > 0 ? this.mirrors : this.defaultMirrors,
      this.resolvePageOrigin(),
    );
    const pref = preferredOrigin?.trim().replace(/\/+$/, '');
    if (pref && /^https?:\/\//i.test(pref)) {
      return [pref, ...base.filter((o) => o !== pref)];
    }
    return base;
  }

  private stopHubByondPoll(): void {
    if (this.hubByondPollTimer !== null) {
      clearInterval(this.hubByondPollTimer);
      this.hubByondPollTimer = null;
    }
    this.hubByondPollInFlight = false;
    this.hubByondPollSessionId = null;
  }

  private notifyAuth(message: string, isError: boolean, cooldownSecs?: number): void {
    this.app?.applyAuthFeedback({
      t: 'launcher_auth_feedback',
      message,
      isError,
      ...(typeof cooldownSecs === 'number' && cooldownSecs > 0 ? { cooldownSecs } : {}),
    });
  }

  private tHub(key: CopyKey): string {
    const loc = this.app?.getLocale() ?? 'zh-Hans';
    return resolveLocaleDict(LAUNCHER_COPY, loc)[key];
  }

  private async hubFetchJson(
    path: string,
    opts: {
      method: 'GET' | 'POST';
      body?: Record<string, unknown>;
      bearer?: string | null;
      preferredOrigin?: string | null;
    },
  ): Promise<{ ok: true; origin: string; status: number; data: Record<string, unknown> } | { ok: false; status: number; error: string; retryAfter?: number }> {
    const origins = this.hubApiOrigins(opts.preferredOrigin);
    let lastError = 'unavailable';
    let lastStatus = 0;
    for (const origin of origins) {
      try {
        const headers: Record<string, string> = {};
        if (opts.body) headers['Content-Type'] = 'application/json';
        if (opts.bearer) headers.Authorization = `Bearer ${opts.bearer}`;
        const res = await this.fetchImpl(`${origin}${path}`, {
          method: opts.method,
          headers,
          body: opts.body ? JSON.stringify(opts.body) : undefined,
          cache: 'no-store',
        });
        const data = (await res.json().catch(() => ({}))) as Record<string, unknown>;
        if (res.ok) {
          return { ok: true, origin, status: res.status, data };
        }
        lastStatus = res.status;
        const errCode = typeof data.error === 'string' && data.error.trim() ? data.error.trim() : `HTTP ${res.status}`;
        lastError = errCode;
        // Fail over to next mirror on 404 (older mirror) or 5xx upstream outages.
        if (res.status === 404 || res.status >= 500) {
          continue;
        }
        const retryAfterRaw = Number(data.retry_after ?? res.headers?.get?.('Retry-After'));
        return {
          ok: false,
          status: res.status,
          error: errCode,
          ...(Number.isFinite(retryAfterRaw) && retryAfterRaw > 0 ? { retryAfter: retryAfterRaw } : {}),
        };
      } catch (err) {
        lastError = err instanceof Error ? err.message : 'network_error';
      }
    }
    return { ok: false, status: lastStatus, error: lastError };
  }

  private startHubByondPoll(sessionId: string, origin: string, expiresAt: number): void {
    this.stopHubByondPoll();
    this.hubByondPollSessionId = sessionId;
    const pollOnce = async () => {
      if (this.disposed || this.hubByondPollSessionId !== sessionId || this.hubByondPollInFlight) return;
      if (Date.now() > expiresAt) {
        this.stopHubByondPoll();
        this.state.hubByondPending = null;
        this.pushState();
        this.notifyAuth(this.tHub('hubByondExpired'), true);
        return;
      }
      this.hubByondPollInFlight = true;
      try {
        const res = await this.fetchImpl(
          `${origin}/api/v1/auth/byond/poll?session_id=${encodeURIComponent(sessionId)}`,
          { method: 'GET', cache: 'no-store' },
        );
        if (this.disposed || this.hubByondPollSessionId !== sessionId) return;
        const data = (await res.json().catch(() => ({}))) as Record<string, unknown>;
        const status = String(data.status ?? '');
        if (status === 'verified' && typeof data.passport === 'string' && data.passport.trim()) {
          this.stopHubByondPoll();
          this.persistHubPassport(data.passport, data.claims, data.user);
          this.notifyAuth(this.tHub('hubAuthSuccess'), false);
        } else if (status === 'expired') {
          this.stopHubByondPoll();
          this.state.hubByondPending = null;
          this.pushState();
          this.notifyAuth(this.tHub('hubByondExpired'), true);
        } else if (status === 'error') {
          this.stopHubByondPoll();
          this.state.hubByondPending = null;
          this.pushState();
          const detail = typeof data.error === 'string' && data.error ? data.error : this.tHub('hubAuthFailed');
          this.notifyAuth(detail, true);
        }
      } catch {
        /* ignore transient poll error and retry on next tick */
      } finally {
        this.hubByondPollInFlight = false;
      }
    };
    this.hubByondPollTimer = setInterval(() => { void pollOnce(); }, this.hubPollIntervalMs);
  }

  private loadJson<T>(key: string, fallback: T): T {
    try {
      const raw = this.storage?.getItem(WEB_STORE_PREFIX + key);
      return raw ? (JSON.parse(raw) as T) : fallback;
    } catch {
      return fallback;
    }
  }

  private saveJson(key: string, value: unknown): void {
    try {
      this.storage?.setItem(WEB_STORE_PREFIX + key, JSON.stringify(value));
    } catch {
      /* ignore quota/private mode */
    }
  }

  private pushState(): void {
    this.app?.applyLauncherState(this.state);
  }

  async initialize(app: LauncherApp): Promise<void> {
    this.app = app;
    // Load optional packager/domain preset manifest (`/launcher-presets.json`).
    try {
      const res = await this.fetchImpl(this.presetsUrl, { cache: 'no-cache' });
      if (res.ok) {
        const preset = (await res.json()) as LauncherPresetManifest;
        if (preset.brand) this.state.presetBrand = preset.brand;
        const presetFavs = preset.favorites ?? preset.defaultServers;
        if (Array.isArray(presetFavs) && this.state.favorites.length === 0) {
          this.state.favorites = presetFavs.filter((fav) => fav && typeof fav === 'object' && !isLegacyDefaultLocalFavorite(fav));
        }
        if (Array.isArray(preset.directoryMirrors) && preset.directoryMirrors.length > 0 && !this.storage?.getItem(WEB_STORE_PREFIX + 'mirrors')) {
          this.mirrors = preset.directoryMirrors;
        }
        if (Array.isArray(preset.ssoProviders) && this.ssoProviders.length === 0) {
          this.ssoProviders = preset.ssoProviders;
        }
        if (preset.downloadMirrors) {
          app.updateReleasesBases(preset.downloadMirrors);
        }
      }
    } catch {
      /* graceful fallback when /launcher-presets.json is absent */
    }

    const link = linkLook();
    const savedTheme = link.themeMode ?? this.loadJson<ThemeMode>('themeMode', 'dark');
    const savedStyle = link.themeStyle ?? normalizeThemeStyle(this.loadJson<string>('themeStyle', 'default'));
    const savedLocale = link.locale ?? normalizeLocale(this.loadJson<string>('locale', app.getLocale()), app.getLocale());
    const savedDevMode = this.loadJson<boolean>('developerMode', false);
    app.applySettingsState({
      ...defaultSettingsState(savedLocale),
      t: 'native_settings_state',
      themeMode: savedTheme,
      themeStyle: savedStyle,
      locale: savedLocale,
      developerMode: Boolean(savedDevMode),
      directoryMirrors: this.mirrors,
      ssoProviders: this.ssoProviders,
    });
    this.pushState();
    void this.fetchReleases();
    void this.fetchHubAuthConfig();
    this.refreshDirectory(this.mirrors[0]);

    const returnTarget = this.takePassportReturnFromLocation() ?? (() => {
      try {
        const saved = typeof window !== 'undefined' ? window.sessionStorage?.getItem(PASSPORT_RETURN_SESSION_KEY) : null;
        return saved ? normalizePassportReturnUrl(saved) : null;
      } catch {
        return null;
      }
    })();
    if (returnTarget) {
      this.passportReturnTarget = returnTarget;
    }

    // Consume `#dmrun_passport=...` / `#dmrun_auth_error=...` returned from Hub External SSO `web_redirect`.
    const externalCallback = this.takeExternalPassportHashFromLocation();
    if (externalCallback?.passport) {
      this.persistHubPassport(externalCallback.passport);
      this.notifyAuth(this.tHub('hubAuthSuccess'), false);
    } else if (externalCallback?.error) {
      this.notifyAuth(externalCallback.error, true);
      app.openAuthModal('');
    }

    if (this.passportReturnTarget) {
      const existing = this.getHubPassport();
      if (existing) {
        void this.tryCompletePassportReturn(existing);
      } else {
        app.openAuthModal('');
      }
    }
  }

  private async fetchReleases(): Promise<void> {
    if (!this.app) return;
    const candidates = buildReleaseManifestUrls(
      this.releasesUrl,
      this.mirrors.length > 0 ? this.mirrors : this.defaultMirrors,
    );
    for (const url of candidates) {
      try {
        const res = await this.fetchImpl(url, { cache: 'no-cache' });
        if (!res.ok || (typeof res.status === 'number' && res.status !== 200)) continue;
        const data = await res.json();
        if (!isValidReleasesManifest(data)) continue;
        this.app.applyReleasesManifest(data);
        return;
      } catch {
        /* try next failover mirror */
      }
    }
  }

  launchGame(opts: { address: string; webUrl?: string | null; title?: string; viaProtocol?: boolean }): void {
    const trimmed = opts.address.trim();
    if (!trimmed) return;
    const norm = normalizeHttpBase(trimmed) || trimmed;
    this.state.recentAddresses = [norm, ...this.state.recentAddresses.filter((a) => a !== norm)].slice(0, 12);
    this.saveJson('recents', this.state.recentAddresses);
    this.pushState();

    if (opts.viaProtocol || /^dmrun:\/\//i.test(trimmed)) {
      const target = /^dmrun:\/\//i.test(trimmed)
        ? trimmed
        : buildDmrunProtocolUrl(norm, opts.title);
      this.openUrl(target, false);
      return;
    }
    const browserTarget = resolveServerWebUrl(trimmed, opts.webUrl);
    if (browserTarget) {
      const passport = this.getHubPassport();
      const probe = this.lookupProbeFor(trimmed, browserTarget);
      const authCfg = probe?.authConfig as Record<string, unknown> | null | undefined;
      const shouldAttachPassport = Boolean(
        passport && (authCfg ? this.passportIssuerMatches(authCfg, passport) : !probe || probe.online),
      );
      const finalUrl = shouldAttachPassport && passport
        ? appendPassportHandoffFragment(
            browserTarget,
            passport,
            this.resolvePageOrigin() ?? 'https://dmrun.org',
          )
        : browserTarget;
      this.openUrl(finalUrl, true);
      return;
    }
    this.openUrl(buildDmrunProtocolUrl(norm, opts.title), false);
  }

  probeServer(address: string): void {
    if (this.disposed) return;
    const base = normalizeHttpBase(address);
    if (!base || /^byond:\/\//i.test(base)) {
      this.state.probes[address] = {
        online: false,
        error: 'BYOND protocol probing requires the DMRun Desktop Client.',
      };
      this.pushState();
      return;
    }
    this.probeRequests.get(base)?.abort();
    const request = new AbortController();
    this.probeRequests.set(base, request);
    const timer = setTimeout(() => request.abort(), 4000);
    const t0 = performance.now();
    void (async () => {
      try {
        const [statusRes, authRes] = await Promise.all([
          this.fetchImpl(`${base}/status`, { cache: 'no-store', signal: request.signal }),
          this.fetchImpl(`${base}/auth/config`, { cache: 'no-store', signal: request.signal }).catch(() => null),
        ]);
        const rttMs = Math.max(1, Math.round(performance.now() - t0));
        if (!statusRes.ok) throw new Error(`HTTP ${statusRes.status}`);
        const st = (await statusRes.json()) as Record<string, unknown>;
        let authConfig = null;
        // A broken optional auth response must not erase a valid admission signal.
        if (authRes?.ok) {
          try { authConfig = await authRes.json(); } catch { /* optional */ }
        }
        if (this.probeRequests.get(base) !== request) return;
        if (request.signal.aborted) throw new Error('Probe timeout');
        const phase = st.admission_open === false ? admissionPhase(st.admission_phase) : undefined;
        this.state.probes[base] = {
          online: true,
          ...(typeof st.admission_open === 'boolean' ? { admissionOpen: st.admission_open } : {}),
          ...(phase ? { admissionPhase: phase } : {}),
          rttMs,
          name: typeof st.name === 'string' ? st.name : null,
          players: typeof st.players === 'number' ? st.players : null,
          tagline: typeof st.tagline === 'string' ? st.tagline : null,
          bannerUrl: typeof st.banner_url === 'string' ? st.banner_url : (typeof st.bannerUrl === 'string' ? st.bannerUrl : null),
          codebase: typeof st.codebase === 'string' ? st.codebase : null,
          language: typeof st.language === 'string' ? st.language : null,
          tags: Array.isArray(st.tags) ? st.tags.map(String) : [],
          authConfig,
        };
      } catch (err) {
        if (this.probeRequests.get(base) !== request) return;
        this.state.probes[base] = {
          online: false,
          error: request.signal.aborted ? 'Probe timeout' : err instanceof Error ? err.message : 'Unreachable',
        };
      } finally {
        clearTimeout(timer);
        if (this.probeRequests.get(base) === request) this.probeRequests.delete(base);
      }
      this.pushState();
    })();
  }

  refreshDirectory(mirror?: string): void {
    if (this.disposed) return;
    this.directoryRequest?.abort();
    const candidates = mirror ? [mirror, ...this.mirrors.filter((m) => m !== mirror)] : [...this.mirrors];
    if (candidates.length === 0) candidates.push(...DEFAULT_MIRRORS);
    this.state.directory = {
      ...this.state.directory,
      loading: true,
      error: null,
      activeMirror: candidates[0],
    };
    this.pushState();

    void (async () => {
      let lastError = 'Directory unreachable';
      for (const url of candidates) {
        // Bound both download and body reads. A newer mirror selection owns the UI.
        const request = new AbortController();
        this.directoryRequest = request;
        const timer = setTimeout(() => request.abort(), 4000);
        try {
          const res = await this.fetchImpl(url, { cache: 'no-store', signal: request.signal });
          if (request !== this.directoryRequest) return;
          if (!res.ok) {
            lastError = `HTTP ${res.status}`;
            continue;
          }
          let data: unknown = await res.json();
          if (request !== this.directoryRequest) return;
          if (request.signal.aborted) throw new Error('Directory timeout');
          // A self-hosted Hub root advertises its service, while older static
          // mirrors may already serve the list at /. Only follow the fixed
          // read endpoint on the original origin, under the same timeout.
          if (data && typeof data === 'object' && 'service' in data && data.service === 'dmrun-hub'
              && 'protocol' in data && data.protocol === 'dmrun-hub/v1' && new URL(url).pathname === '/') {
            const list = await this.fetchImpl(new URL('/api/v1/servers', url).href, { cache: 'no-store', signal: request.signal });
            if (request !== this.directoryRequest) return;
            if (!list.ok) throw new Error(`HTTP ${list.status}`);
            data = await list.json();
            if (request !== this.directoryRequest) return;
            if (request.signal.aborted) throw new Error('Directory timeout');
          }
          const json = (Array.isArray(data) ? { servers: data } : data) as Record<string, unknown>;
          if (!Array.isArray(json?.servers)) throw new Error('Invalid directory response');
          const rawServers = json.servers;
          const optionalString = (value: unknown) => typeof value === 'string' ? value : undefined;
          const servers: DirectoryServerItem[] = rawServers
            .filter((s): s is Record<string, unknown> => !!s && typeof s === 'object')
            .map((s) => ({
              id: String(s.id ?? s.address ?? ''),
              name: String(s.name ?? s.address ?? 'DMRun Server'),
              address: typeof s.address === 'string' ? s.address.trim() : '',
              webUrl: optionalString(s.web_url ?? s.webUrl),
              tagline: optionalString(s.tagline),
              bannerUrl: optionalString(s.banner_url ?? s.bannerUrl),
              codebase: optionalString(s.codebase),
              language: optionalString(s.language),
              tags: Array.isArray(s.tags) ? s.tags.map(String) : [],
              players: Number(s.players ?? 0),
              maxPlayers: s.max_players !== undefined ? Number(s.max_players) : (s.maxPlayers !== undefined ? Number(s.maxPlayers) : undefined),
              authMode: optionalString(s.auth_mode ?? s.authMode),
              pubkeyAuth: Boolean(s.pubkey_auth ?? s.pubkeyAuth ?? false),
              ssoLabel: optionalString(s.sso_label ?? s.ssoLabel),
              online: s.online !== false,
              lastSeenMs: Number(s.last_seen_ms ?? s.lastSeenMs ?? 0) || undefined,
            }))
            .filter((s) => usableStationAddress(s.address));
          if (rawServers.length && !servers.length) throw new Error('Directory has no usable addresses');
          const rawMirrors = Array.isArray(json.mirrors) ? json.mirrors : [];
          const discoveredMirrors: DiscoveredMirrorItem[] = rawMirrors
            .filter((m): m is Record<string, unknown> => !!m && typeof m === 'object' && typeof m.url === 'string')
            .map((m) => ({
              url: String(m.url),
              operator: typeof m.operator === 'string' ? m.operator : undefined,
              region: typeof m.region === 'string' ? m.region : undefined,
              lastVerifiedMs: Number(m.last_verified_ms ?? m.lastVerifiedMs ?? 0) || undefined,
            }));
          this.state.directory = {
            loading: false,
            activeMirror: url,
            error: null,
            servers,
            discoveredMirrors,
          };
          // A successful directory replaces old observations, including stations
          // that went offline or dropped out of this refresh's eight-probe budget.
          const stale = new Set(this.warmedStations);
          this.warmedStations.clear();
          for (const srv of servers) {
            stale.add(normalizeHttpBase(srv.address));
            const webTarget = resolveServerWebUrl(srv.address, srv.webUrl);
            if (!webTarget) continue;
            const normAddr = normalizeHttpBase(webTarget);
            stale.add(normAddr);
            if (srv.online && normAddr && this.warmedStations.size < 8) this.warmedStations.add(normAddr);
          }
          for (const base of stale) {
            this.probeRequests.get(base)?.abort();
            this.probeRequests.delete(base);
            // Keep a known pause while refreshing that endpoint, never after the new result.
            if (this.warmedStations.has(base) && this.state.probes[base]?.admissionOpen === false) continue;
            delete this.state.probes[base];
          }
          this.pushState();
          // Preload passport_hub eligibility without delaying the player's click.
          for (const base of this.warmedStations) this.probeServer(base);
          return;
        } catch (err) {
          if (request !== this.directoryRequest) return;
          lastError = request.signal.aborted ? 'Directory timeout' : err instanceof Error ? err.message : 'Network error';
        } finally {
          clearTimeout(timer);
          if (this.directoryRequest === request) this.directoryRequest = null;
        }
      }
      this.state.directory = {
        ...this.state.directory,
        loading: false,
        error: lastError,
      };
      this.pushState();
    })();
  }

  saveFavorite(item: { name: string; address: string; description?: string }): void {
    const norm = normalizeHttpBase(item.address) || item.address.trim();
    if (!norm) return;
    const entry: FavoriteServerItem = {
      name: item.name.trim() || norm,
      address: norm,
      description: (item.description ?? '').trim(),
    };
    const idx = this.state.favorites.findIndex((f) => normalizeHttpBase(f.address) === norm);
    if (idx >= 0) this.state.favorites[idx] = { ...this.state.favorites[idx], ...entry };
    else this.state.favorites = [...this.state.favorites, entry];
    this.saveJson('favorites', this.state.favorites);
    this.pushState();
  }

  removeFavorite(address: string): void {
    const norm = normalizeHttpBase(address) || address.trim();
    this.state.favorites = this.state.favorites.filter((f) => normalizeHttpBase(f.address) !== norm);
    this.saveJson('favorites', this.state.favorites);
    this.pushState();
  }

  startSso(opts: { address: string }): void {
    const base = normalizeHttpBase(opts.address);
    if (base) this.openUrl(base, true);
  }

  cancelSso(): void {
    this.state.ssoPending = null;
    this.pushState();
  }

  logoutSso(address: string, domainKey?: string): void {
    if (domainKey) {
      this.state.ssoDomains = (this.state.ssoDomains ?? []).filter((d) => d.domainKey !== domainKey);
      this.pushState();
      return;
    }
    if (!address) {
      this.state.sessions = {};
      this.state.ssoDomains = [];
      this.pushState();
      return;
    }
    const base = normalizeHttpBase(address);
    for (const key of Object.keys(this.state.sessions)) {
      if (key === address || (base && (key === base || key === `${base}/` || normalizeHttpBase(key) === base))) {
        delete this.state.sessions[key];
      }
    }
    this.pushState();
  }

  submitAuth(payload: Record<string, unknown>): void {
    const kind = String(payload.kind ?? '');
    if (kind === 'hub_external_cancel') {
      this.state.hubExternalPending = null;
      this.pushState();
      return;
    }
    if (kind === 'hub_external_start') {
      const providerId = String(payload.providerId ?? payload.provider_id ?? '').trim().toLowerCase();
      if (!providerId) {
        this.notifyAuth(this.tHub('hubAuthFailed'), true);
        return;
      }
      const mode: 'login' | 'link' = payload.mode === 'link' ? 'link' : 'login';
      const bearer = mode === 'link' ? this.getHubPassport() : null;
      if (mode === 'link' && !bearer) {
        this.notifyAuth(this.tHub('hubAuthFailed'), true);
        return;
      }
      if (this.passportReturnTarget) {
        try { if (typeof window !== 'undefined') window.sessionStorage?.setItem(PASSPORT_RETURN_SESSION_KEY, this.passportReturnTarget); } catch { /* ignore */ }
      }
      const pageOrigin = this.resolvePageOrigin();
      const returnUrl = pageOrigin
        ? `${pageOrigin}${typeof window !== 'undefined' && window.location?.pathname ? window.location.pathname : '/'}`
        : undefined;
      void (async () => {
        const res = await this.hubFetchJson(`/api/v1/auth/external/${encodeURIComponent(providerId)}/start`, {
          method: 'POST',
          body: {
            mode,
            return_mode: 'web_redirect',
            ...(returnUrl ? { return_url: returnUrl } : {}),
          },
          bearer,
        });
        if (this.disposed) return;
        const authorizeUrl = res.ok ? String(res.data.authorize_url ?? '').trim() : '';
        if (!res.ok || !/^https?:\/\//i.test(authorizeUrl)) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.openUrl(authorizeUrl, false);
      })();
      return;
    }
    if (kind === 'hub_byond_cancel') {
      this.stopHubByondPoll();
      this.state.hubByondPending = null;
      this.pushState();
      return;
    }
    if (kind === 'hub_logout') {
      this.state.hubSetupPending = null;
      this.clearHubPassport();
      this.notifyAuth(this.tHub('hubLoggedOut'), false);
      return;
    }
    if (kind === 'hub_cancel_setup') {
      this.state.hubSetupPending = null;
      this.pushState();
      return;
    }
    if (kind === 'hub_byond_start') {
      const mode: 'login' | 'link' = payload.mode === 'link' ? 'link' : 'login';
      const bearer = mode === 'link' ? this.getHubPassport() : null;
      if (mode === 'link' && !bearer) {
        this.notifyAuth(this.tHub('hubAuthFailed'), true);
        return;
      }
      this.stopHubByondPoll();
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/byond/start', {
          method: 'POST',
          body: { mode },
          bearer,
        });
        if (this.disposed) return;
        if (!res.ok) {
          this.notifyAuth(res.error || this.tHub('hubAuthFailed'), true);
          return;
        }
        const sessionId = String(res.data.session_id ?? '').trim();
        const byondUrl = String(res.data.byond_url ?? '').trim();
        const expiresIn = Math.max(30, Number(res.data.expires_in ?? 300) || 300);
        if (!sessionId || !/^byond:\/\//i.test(byondUrl)) {
          this.notifyAuth(this.tHub('hubAuthFailed'), true);
          return;
        }
        const expiresAt = Date.now() + expiresIn * 1000;
        this.state.hubByondPending = {
          sessionId,
          mode,
          byondUrl,
          hubOrigin: res.origin,
          expiresAt,
        };
        this.pushState();
        this.openUrl(byondUrl, false);
        this.startHubByondPoll(sessionId, res.origin, expiresAt);
      })();
      return;
    }
    if (kind === 'hub_byond_redeem') {
      const code = String(payload.code ?? '').trim();
      if (!code) return;
      const mode: 'login' | 'link' = payload.mode === 'link'
        ? 'link'
        : (this.state.hubByondPending?.mode ?? 'login');
      const bearer = mode === 'link' ? this.getHubPassport() : null;
      const preferredOrigin = this.state.hubByondPending?.hubOrigin ?? null;
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/byond/redeem', {
          method: 'POST',
          body: { code, mode },
          bearer,
          preferredOrigin,
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.stopHubByondPoll();
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_send_code') {
      const email = String(payload.email ?? '').trim();
      const rawPurpose = String(payload.purpose ?? 'otp');
      const purpose = rawPurpose === 'bind' || rawPurpose === 'reset' || rawPurpose === 'register' || rawPurpose === 'login'
        ? rawPurpose
        : 'otp';
      if (!email) return;
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/send-code', {
          method: 'POST',
          body: { email, purpose },
        });
        if (this.disposed) return;
        if (!res.ok) {
          this.notifyAuth(res.error || this.tHub('hubAuthFailed'), true, res.retryAfter);
          return;
        }
        const cooldown = Number(res.data.cooldown ?? 60) || 60;
        this.notifyAuth(this.tHub('hubCodeSent'), false, cooldown);
      })();
      return;
    }
    if (kind === 'hub_email_otp') {
      const email = String(payload.email ?? '').trim();
      const code = String(payload.code ?? '').trim();
      if (!email || !code) return;
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/email-otp', {
          method: 'POST',
          body: { email, code },
        });
        if (this.disposed) return;
        if (!res.ok) {
          this.notifyAuth(res.error || this.tHub('hubAuthFailed'), true, res.retryAfter);
          return;
        }
        if (res.data.needs_username === true && typeof res.data.setup_token === 'string' && res.data.setup_token.trim()) {
          this.state.hubSetupPending = {
            setupToken: res.data.setup_token.trim(),
            email: String(res.data.email ?? email).trim(),
            hasPassword: Boolean(res.data.has_password),
            hubOrigin: res.origin,
          };
          this.pushState();
          this.notifyAuth(this.tHub('hubSetupPrompt'), false);
          return;
        }
        if (typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(this.tHub('hubAuthFailed'), true);
          return;
        }
        this.state.hubSetupPending = null;
        this.stopHubByondPoll();
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_complete_profile') {
      const setupToken = String(payload.setupToken ?? payload.setup_token ?? this.state.hubSetupPending?.setupToken ?? '').trim();
      const key = String(payload.key ?? '').trim();
      const password = String(payload.password ?? '');
      if (!setupToken || !key) return;
      const preferredOrigin = this.state.hubSetupPending?.hubOrigin ?? null;
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/complete-profile', {
          method: 'POST',
          body: { setup_token: setupToken, key, ...(password ? { password } : {}) },
          preferredOrigin,
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.state.hubSetupPending = null;
        this.stopHubByondPoll();
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_set_password') {
      const bearer = this.getHubPassport();
      const password = String(payload.password ?? payload.new_password ?? '');
      if (!bearer || !password) {
        this.notifyAuth(this.tHub('hubAuthFailed'), true);
        return;
      }
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/set-password', {
          method: 'POST',
          body: { password },
          bearer,
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubSetPasswordSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_bind_dmrun') {
      const bearer = this.getHubPassport();
      if (!bearer) {
        this.notifyAuth(this.tHub('hubAuthFailed'), true);
        return;
      }
      const email = String(payload.email ?? '').trim();
      const code = String(payload.code ?? '').trim();
      const password = String(payload.password ?? '');
      const key = typeof payload.key === 'string' && payload.key.trim() ? payload.key.trim() : undefined;
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/byond/bind-dmrun', {
          method: 'POST',
          body: { email, code, ...(password ? { password } : {}), ...(key ? { key } : {}) },
          bearer,
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubBindSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_email_login') {
      const email = String(payload.email ?? '').trim();
      const password = String(payload.password ?? '');
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/login', {
          method: 'POST',
          body: { email, password },
        });
        if (this.disposed) return;
        if (!res.ok) {
          this.notifyAuth(res.error || this.tHub('hubAuthFailed'), true, res.retryAfter);
          return;
        }
        if (res.data.needs_username === true && typeof res.data.setup_token === 'string' && res.data.setup_token.trim()) {
          this.state.hubSetupPending = {
            setupToken: res.data.setup_token.trim(),
            email: String(res.data.email ?? email).trim(),
            hasPassword: true,
            hubOrigin: res.origin,
          };
          this.pushState();
          this.notifyAuth(this.tHub('hubSetupPrompt'), false);
          return;
        }
        if (typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(this.tHub('hubAuthFailed'), true);
          return;
        }
        this.state.hubSetupPending = null;
        this.stopHubByondPoll();
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_email_register') {
      const email = String(payload.email ?? '').trim();
      const code = String(payload.code ?? '').trim();
      const key = String(payload.key ?? '').trim();
      const password = String(payload.password ?? '');
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/register', {
          method: 'POST',
          body: { email, code, key, password },
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.stopHubByondPoll();
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_reset_password') {
      const email = String(payload.email ?? '').trim();
      const code = String(payload.code ?? '').trim();
      const password = String(payload.password ?? '');
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/reset-password', {
          method: 'POST',
          body: { email, code, new_password: password },
        });
        if (this.disposed) return;
        if (!res.ok) {
          this.notifyAuth(res.error || this.tHub('hubAuthFailed'), true);
          return;
        }
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    const address = String(payload.address ?? '');
    if (address) this.openUrl(normalizeHttpBase(address) || address, true);
  }

  scanLocal(): void {
    /* Not available in browser Web mode */
  }

  runLocalDme(): void {
    /* Not available in browser Web mode */
  }

  stopLocalDme(): void {
    /* Not available in browser Web mode */
  }

  openStudioProtocol(persona: StudioPersona): void {
    this.openUrl(buildDmrunStudioProtocolUrl(persona), false);
  }

  async probeStudio(url: string, token?: string): Promise<{ ok: boolean; error?: string; count?: number }> {
    const base = normalizeHttpBase(url);
    if (!base || !/^https?:\/\//i.test(base)) {
      return { ok: false, error: 'Invalid URL' };
    }
    try {
      const headers: Record<string, string> = {};
      if (token?.trim()) headers.Authorization = `Bearer ${token.trim()}`;
      const res = await this.fetchImpl(`${base}/api/v1/instances`, { headers, cache: 'no-store' });
      if (!res.ok) return { ok: false, error: `HTTP ${res.status}` };
      let count = 0;
      try {
        const raw = (await res.json()) as { instances?: unknown[] } | unknown[];
        count = Array.isArray(raw) ? raw.length : (Array.isArray(raw?.instances) ? raw.instances.length : 0);
      } catch {
        /* 200 OK without JSON body is still reachable */
      }
      this.state.studio.remoteUrl = base;
      this.saveJson('remoteStudioUrl', base);
      this.pushState();
      return { ok: true, count };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : 'Network error' };
    }
  }

  openStudio(opts: { persona: StudioPersona; remoteUrl?: string; remoteToken?: string }): void {
    const rawUrl = (opts.remoteUrl ?? this.state.studio.remoteUrl ?? '').trim();
    const base = rawUrl ? normalizeHttpBase(rawUrl) : '';
    if (!base) {
      this.app?.openStudioModal(opts.persona);
      return;
    }
    void this.probeStudio(base, opts.remoteToken).then((probe) => {
      if (probe.ok) {
        this.openUrl(buildStudioRemoteUrl(base, opts.persona, opts.remoteToken), true);
        this.app?.notifyStudioOpened();
      } else {
        this.app?.openStudioModal(opts.persona, {
          initialUrl: base,
          initialToken: opts.remoteToken,
          error: probe.error || 'Unreachable',
        });
      }
    });
  }

  refreshStudio(opts: { remoteUrl?: string; remoteToken?: string }): void {
    const remoteUrl = normalizeHttpBase(opts.remoteUrl || '');
    if (!remoteUrl) return;
    this.state.studio.remoteUrl = remoteUrl;
    this.saveJson('remoteStudioUrl', remoteUrl);
    this.state.studio.fleet = { ...this.state.studio.fleet, remote: true, loading: true, error: null };
    this.pushState();
    void (async () => {
      try {
        const headers: Record<string, string> = {};
        if (opts.remoteToken) headers.Authorization = `Bearer ${opts.remoteToken}`;
        const res = await this.fetchImpl(`${remoteUrl}/api/v1/instances`, { headers, cache: 'no-store' });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const raw = (await res.json()) as { instances?: Record<string, unknown>[] } | Record<string, unknown>[];
        const list = Array.isArray(raw) ? raw : (Array.isArray(raw.instances) ? raw.instances : []);
        this.state.studio.fleet = {
          remote: true,
          loading: false,
          error: null,
          instances: list.map((it) => {
            const runtime = (it.runtime && typeof it.runtime === 'object' ? it.runtime : null) as Record<string, unknown> | null;
            const telemetry = (runtime?.telemetry && typeof runtime.telemetry === 'object' ? runtime.telemetry : null) as Record<string, unknown> | null;
            const stateStr = String(runtime?.state ?? it.state ?? (it.online ? 'running' : 'stopped'));
            return {
              id: String(it.id ?? it.name ?? ''),
              name: String(it.name ?? 'instance'),
              state: stateStr,
              online: Boolean(it.online ?? stateStr === 'running'),
              branch: typeof it.branch === 'string' ? it.branch : undefined,
              commit: typeof (runtime?.git_commit ?? it.commit) === 'string' ? String(runtime?.git_commit ?? it.commit) : null,
              players: Number(telemetry?.players ?? it.players ?? 0),
              httpPort: Number(it.httpPort ?? it.http_port ?? 8380),
              connectUrl: String(it.connectUrl ?? it.connect_url ?? remoteUrl),
              pendingDeploy: Boolean(it.pendingDeploy ?? it.pending_deploy ?? false),
              activeTestMerges: Number(it.activeTestMerges ?? it.active_test_merges ?? 0),
            };
          }),
        };
      } catch (err) {
        this.state.studio.fleet = {
          remote: true,
          loading: false,
          error: err instanceof Error ? err.message : 'Failed to load fleet',
          instances: [],
        };
      }
      this.pushState();
    })();
  }

  openExternal(url: string): void {
    this.openUrl(url, true);
  }

  updateSettings(patch: Record<string, unknown>): void {
    dropLinkLook(patch);
    if (patch.themeMode === 'dark' || patch.themeMode === 'light' || patch.themeMode === 'system') {
      this.saveJson('themeMode', patch.themeMode);
    }
    if (patch.themeStyle !== undefined) this.saveJson('themeStyle', normalizeThemeStyle(patch.themeStyle));
    if (typeof patch.locale === 'string' && patch.locale.trim()) {
      this.saveJson('locale', normalizeLocale(patch.locale));
    }
    if (typeof patch.developerMode === 'boolean') {
      this.saveJson('developerMode', patch.developerMode);
    }
  }

  saveSsoProviders(providers: SsoProviderConfig[]): void {
    this.ssoProviders = providers;
    this.saveJson('ssoProviders', providers);
  }

  saveDirectoryMirrors(mirrors: string[], restoreDefaults?: boolean): void {
    this.mirrors = restoreDefaults ? [...this.defaultMirrors] : [...mirrors];
    this.saveJson('mirrors', this.mirrors);
    this.refreshDirectory(this.mirrors[0]);
  }
}

export interface LinkLook {
  themeMode?: ThemeMode;
  themeStyle?: ThemeStyle;
  locale?: Locale;
}

/** The look a shared link asks for: `?style=flat`, `?theme=light`, `?lang=en`. It is shown but not saved. */
export function linkLook(search = typeof window === 'undefined' ? '' : window.location?.search ?? ''): LinkLook {
  const params = new URLSearchParams(search);
  const theme = params.get('theme');
  const style = params.get('style');
  const lang = params.get('lang');
  const locale = normalizeLocale(lang, 'en');
  // A language nobody knows comes back as the fallback, whichever that is
  const known = locale === normalizeLocale(lang, 'ja');
  return {
    ...(theme === 'dark' || theme === 'light' || theme === 'system' ? { themeMode: theme } : {}),
    ...(style === 'flat' || style === 'default' ? { themeStyle: style } : {}),
    ...(known ? { locale } : {}),
  };
}

/** A choice made on the page wins over the link, also after a reload. */
function dropLinkLook(patch: Record<string, unknown>): void {
  try {
    const url = new URL(window.location.href);
    if (patch.themeMode !== undefined) url.searchParams.delete('theme');
    if (patch.themeStyle !== undefined) url.searchParams.delete('style');
    if (patch.locale !== undefined) url.searchParams.delete('lang');
    if (url.href !== window.location.href) window.history.replaceState(window.history.state, '', url);
  } catch {
    /* opaque location */
  }
}
