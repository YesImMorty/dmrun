import {
  type FavoriteServerItem,
  type HubExternalPendingState,
  type HubExternalProviderItem,
  type LauncherStateMsg,
  type ServerAuthConfigInfo,
  type ServerAuthSsoInfo,
  type SsoDomainSessionItem,
  type SsoProviderConfig,
  type ThemeMode,
} from './native-bridge.js';
import { DEFAULT_DIRECTORY_MIRRORS, SettingsOverlay, type SettingsSectionFilter } from './settings-overlay.js';
import { type Locale } from './i18n-locales.js';
import { type LauncherApp } from './launcher-app.js';

export type LauncherTab = 'replays' | 'home' | 'sites' | 'host' | 'studio' | 'download' | 'features';
export type SitesFilter = 'all' | 'saved' | 'directory';
export type DownloadMirrorId = 'cn' | 'global';
export type StudioPersona = 'world' | 'dmi' | 'gags' | 'dmm' | 'developer' | 'operator';
export type DetectedOs = 'windows' | 'linux-deb' | 'linux-rpm' | 'linux' | 'macos' | 'unknown';
export type DownloadArtifactKind = 'win-exe' | 'win-zip' | 'linux-run' | 'linux-deb' | 'linux-rpm' | 'linux-targz' | 'other';

export interface ReleaseArtifact {
  os: 'windows' | 'linux';
  label: string;
  labelZh?: string;
  filename: string;
  url: string;
  sha256?: string;
  sizeBytes?: number;
}

export interface OrderedReleaseArtifact extends ReleaseArtifact {
  kind: DownloadArtifactKind;
  recommended: boolean;
}

export interface ReleaseHistoryItem {
  version: string;
  tag: string;
  publishedAt?: string | null;
  releaseNotes?: string | null;
  isLatest: boolean;
  artifacts: Record<DownloadMirrorId, ReleaseArtifact[]>;
}

export interface ReleasesState {
  version: string;
  publishedAt?: string | null;
  releaseNotes?: string | null;
  loading: boolean;
  mirror: DownloadMirrorId;
  mirrors: Record<DownloadMirrorId, { label: string; labelEn: string; baseUrl: string }>;
  artifacts: Record<DownloadMirrorId, ReleaseArtifact[]>;
  history: ReleaseHistoryItem[];
}

export interface LauncherPresetManifest {
  brand?: {
    name?: string;
    tagline?: string;
    heroBanner?: string;
  };
  favorites?: FavoriteServerItem[];
  defaultServers?: FavoriteServerItem[];
  directoryMirrors?: string[];
  ssoProviders?: SsoProviderConfig[];
  downloadMirrors?: Partial<Record<DownloadMirrorId, string>>;
}

export interface HubPassportClaims {
  iss?: string;
  sub?: string;
  key?: string;
  ckey?: string;
  namespace?: string;
  email?: string | null;
  email_verified?: boolean;
  byond_ckey?: string | null;
  byond_display_key?: string | null;
  byond_verified?: boolean;
  has_dmrun_account?: boolean;
  has_password?: boolean;
  iat?: number;
  exp?: number;
}

export interface HubAccountSummary {
  sub?: string;
  key: string;
  ckey: string;
  email?: string | null;
  emailVerified?: boolean;
  byondCkey?: string | null;
  byondDisplayKey?: string | null;
  byondVerified: boolean;
  hasDmrunAccount: boolean;
  hasPassword?: boolean;
  issuer?: string | null;
  expiresAt?: number | null;
  passport?: string | null;
}

export interface HubSetupPendingState {
  setupToken: string;
  email: string;
  hasPassword?: boolean;
  address?: string | null;
  hubOrigin?: string | null;
}

export interface HubByondPendingState {
  sessionId: string;
  mode: 'login' | 'link';
  byondUrl: string;
  hubOrigin?: string | null;
  expiresAt?: number | null;
}

export type { HubExternalProviderItem, HubExternalPendingState, SsoDomainSessionItem };

export interface LauncherStateSnapshot extends LauncherStateMsg {
  hubAccount?: HubAccountSummary | null;
  hubSetupPending?: HubSetupPendingState | null;
  hubByondPending?: HubByondPendingState | null;
  hubExternalProviders?: HubExternalProviderItem[];
  hubExternalPending?: HubExternalPendingState | null;
  ssoDomains?: SsoDomainSessionItem[];
}

export interface LauncherPickPathOpts {
  target: 'studio_workspace' | 'local_dir' | 'local_dme';
  kind: 'folder' | 'dme' | 'dmm' | 'file';
  initialDir?: string;
  port?: number;
  lenient?: boolean;
}

export interface LauncherHostAdapter {
  readonly mode: 'native' | 'web';
  listReplays?(address?:string): Promise<import('./replay-browser.js').ReplayListing[] | void>;
  replayDetails?(id:string): Promise<import('./replay-browser.js').ReplayListing>;
  openReplay?(source?:File | string, assetBase?:string, openExport?:boolean): void;
  deleteReplay?(path:string): void;
  openReplayDir?(): void;
  initialize?(app: LauncherApp): void | Promise<void>;
  dispose?(): void;
  getHubPassport?(): string | null;
  launchGame(opts: { address: string; webUrl?: string | null; title?: string; playerName?: string; viaProtocol?: boolean }): void;
  probeServer(address: string): void;
  refreshDirectory(mirror?: string): void;
  saveFavorite(item: { name: string; address: string; description?: string }): void;
  removeFavorite(address: string): void;
  startSso(opts: { address: string; providerId?: string; action?: 'entry' | 'login' }): void;
  cancelSso(): void;
  closeAuthModal?(): void;
  logoutSso(address: string, domainKey?: string): void;
  submitAuth(payload: Record<string, unknown>): void;
  pickPath?(opts: LauncherPickPathOpts): void;
  scanLocal(opts: { dir?: string; parent?: boolean }): void;
  runLocalDme(opts: { dmePath: string; port?: number; lenient?: boolean }): void;
  stopLocalDme(): void;
  openStudio(opts: { persona: StudioPersona; workspace?: string; remote?: boolean; remoteUrl?: string; remoteToken?: string }): void;
  openStudioProtocol?(persona: StudioPersona): void;
  probeStudio?(url: string, token?: string): Promise<{ ok: boolean; error?: string; count?: number }>;
  refreshStudio(opts: { workspace?: string; remote?: boolean; remoteUrl?: string; remoteToken?: string }): void;
  openExternal(url: string): void;
  checkUpdate?(): void;
  installUpdate?(): void;
  windowDrag?(): void;
  windowMinimize?(): void;
  windowToggleMaximize?(): void;
  windowClose?(): void;
  setStudioDraftDirty?(dirty: boolean): void;
  updateSettings?(patch: Record<string, unknown>): void;
  saveSsoProviders?(providers: SsoProviderConfig[]): void;
  saveDirectoryMirrors?(mirrors: string[], restoreDefaults?: boolean): void;
}

export interface LauncherAppOptions {
  doc?: Document;
  mount: HTMLElement;
  adapter: LauncherHostAdapter;
  settingsOverlay?: SettingsOverlay;
  locale?: Locale;
  themeMode?: ThemeMode;
  detectedOs?: DetectedOs;
  heroRotateIntervalMs?: number;
  onOpenSettings?: (section?: SettingsSectionFilter) => void;
  onLocaleChange?: (locale: Locale) => void;
  onThemeChange?: (mode: ThemeMode) => void;
}

export const DEFAULT_MIRRORS: string[] = [...DEFAULT_DIRECTORY_MIRRORS];
export const HERO_ROTATE_INTERVAL_MS = 9000;
export const CANONICAL_RELEASES_URL = 'https://dmrun.org/api/v1/releases';
const MIRROR_HOST_TO_RELEASE_ORIGIN: Record<string, string> = {
  'hub.dmrun.org': 'https://dmrun.org',
};

export const DEFAULT_DOWNLOAD_BASES: Record<DownloadMirrorId, { label: string; labelEn: string; baseUrl: string }> = {
  cn: {
    label: '社区镜像 (dmrun.org)',
    labelEn: 'Mirror (dmrun.org)',
    baseUrl: 'https://dmrun.org',
  },
  global: {
    label: '全球主站 (dmrun.org)',
    labelEn: 'Global (dmrun.org)',
    baseUrl: 'https://dmrun.org',
  },
};

/** Default built-in station hero artwork URL for native vs web mode. */
export function defaultHeroStationArtUrl(mode: 'native' | 'web'): string {
  return mode === 'web' ? './brand/hero-station.webp' : './hero-station.webp';
}

/** Resolve Hero Stage artwork URL with priority: server bannerUrl -> presetBrand.heroBanner -> built-in station art. */
export function resolveHeroArtUrl(opts: {
  bannerUrl?: string | null;
  presetBanner?: string | null;
  mode: 'native' | 'web';
}): string {
  return safeImageUrl(opts.bannerUrl)
    || safeImageUrl(opts.presetBanner)
    || defaultHeroStationArtUrl(opts.mode);
}

/** Detect loopback/local host addresses (used to display the orbital wireframe globe thumbnail in Station Line). */
export function isLocalHostAddress(address: string): boolean {
  const host = hostOf(address);
  return host === '127.0.0.1'
    || host === 'localhost'
    || host === '::1'
    || host === '[::1]'
    || host === '0.0.0.0'
    || host.startsWith('127.');
}

/** Detect the legacy auto-seeded "Local DMRun Server" default entry (never matches user-named custom favorites). */
export function isLegacyDefaultLocalFavorite(
  fav: Pick<FavoriteServerItem, 'name' | 'address' | 'description'> | null | undefined,
): boolean {
  if (!fav) return false;
  const base = normalizeHttpBase(fav.address || '');
  if (base !== 'http://127.0.0.1:8380' && base !== 'http://localhost:8380') return false;
  const name = (fav.name ?? '').trim();
  const desc = (fav.description ?? '').trim();
  return name === 'Local DMRun Server' || desc.startsWith('Local development instance');
}

function deriveReleaseManifestUrl(mirrorUrl: string): string | null {
  const trimmed = mirrorUrl.trim();
  if (!trimmed) return null;
  try {
    const u = new URL(trimmed);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
    const mappedOrigin = MIRROR_HOST_TO_RELEASE_ORIGIN[u.hostname.toLowerCase()];
    return `${mappedOrigin ?? u.origin}/api/v1/releases`;
  } catch {
    return null;
  }
}

/** Build a deduplicated failover list of `/api/v1/releases` manifest URLs across primary, mirrors, and dmrun.org. */
export function buildReleaseManifestUrls(primaryUrl: string, directoryMirrors: readonly string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const add = (url: string | null | undefined) => {
    const trimmed = url?.trim() ?? '';
    if (!trimmed || seen.has(trimmed)) return;
    seen.add(trimmed);
    out.push(trimmed);
  };
  add(primaryUrl);
  for (const mirror of directoryMirrors) {
    add(deriveReleaseManifestUrl(mirror));
  }
  add(CANONICAL_RELEASES_URL);
  return out;
}

/** Derive a deduplicated failover list of Hub API origins (`<scheme>://<host>[:port]`)
 * from `directoryMirrors` (mapping `hub.*` hosts to their canonical portal origins),
 * optionally prioritizing the current Web page origin and always ending with `https://dmrun.org`. */
export function deriveHubApiOrigins(mirrors: readonly string[], pageOrigin?: string | null): string[] {
  const canonical = 'https://dmrun.org';
  const out: string[] = [];
  const seen = new Set<string>();
  const normalizeOrigin = (raw: string | null | undefined): string | null => {
    const trimmed = raw?.trim() ?? '';
    if (!trimmed) return null;
    try {
      const u = new URL(trimmed);
      if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
      const mapped = MIRROR_HOST_TO_RELEASE_ORIGIN[u.hostname.toLowerCase()];
      return (mapped ?? u.origin).replace(/\/+$/, '');
    } catch {
      return null;
    }
  };
  const add = (raw: string | null | undefined) => {
    const origin = normalizeOrigin(raw);
    if (!origin || seen.has(origin)) return;
    seen.add(origin);
    out.push(origin);
  };
  add(pageOrigin);
  for (const mirror of mirrors) {
    add(mirror);
  }
  add(canonical);
  return out;
}

/** Decode the non-secret JSON payload claims from a `dmrp1.<payload>.<sig>` Hub Passport
 * for display purposes (returns null if malformed or expired). */
export function decodeHubPassportSummary(
  passport: string,
  nowSec: number = Math.floor(Date.now() / 1000),
): HubAccountSummary | null {
  const trimmed = passport.trim();
  const parts = trimmed.split('.');
  if (parts.length !== 3 || parts[0] !== 'dmrp1' || !parts[1]) return null;
  try {
    let b64 = parts[1].replace(/-/g, '+').replace(/_/g, '/');
    while (b64.length % 4 !== 0) b64 += '=';
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    const parsed = JSON.parse(new TextDecoder('utf-8').decode(bytes)) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
    const exp = typeof parsed.exp === 'number' && Number.isFinite(parsed.exp) ? parsed.exp : null;
    if (exp !== null && exp <= nowSec) return null;
    const key = String(parsed.key ?? parsed.display_key ?? parsed.ckey ?? '').trim();
    const ckey = String(parsed.ckey ?? '').trim();
    if (!key && !ckey) return null;
    const email = typeof parsed.email === 'string' && parsed.email.trim() ? parsed.email.trim() : null;
    const byondCkey = typeof parsed.byond_ckey === 'string' && parsed.byond_ckey.trim() ? parsed.byond_ckey.trim() : null;
    const byondDisplayKey = typeof parsed.byond_display_key === 'string' && parsed.byond_display_key.trim()
      ? parsed.byond_display_key.trim()
      : null;
    const byondVerified = Boolean(parsed.byond_verified);
    const hasDmrunAccount = typeof parsed.has_dmrun_account === 'boolean'
      ? parsed.has_dmrun_account
      : Boolean(email);
    return {
      sub: typeof parsed.sub === 'string' ? parsed.sub : undefined,
      key: key || ckey,
      ckey: ckey || key.toLowerCase().replace(/[^a-z0-9]/g, ''),
      email,
      emailVerified: Boolean(parsed.email_verified),
      byondCkey,
      byondDisplayKey,
      byondVerified,
      hasDmrunAccount,
      ...(typeof parsed.has_password === 'boolean' ? { hasPassword: parsed.has_password } : {}),
      issuer: typeof parsed.iss === 'string' ? parsed.iss : null,
      expiresAt: exp,
    };
  } catch {
    return null;
  }
}

export function normalizeHubAccount(raw: unknown): HubAccountSummary | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const key = String(obj.key ?? obj.display_key ?? obj.displayKey ?? obj.ckey ?? '').trim();
  const ckey = String(obj.ckey ?? '').trim();
  if (!key && !ckey) return null;
  const emailRaw = obj.email;
  const email = typeof emailRaw === 'string' && emailRaw.trim() ? emailRaw.trim() : null;
  const byondCkeyRaw = obj.byondCkey ?? obj.byond_ckey;
  const byondCkey = typeof byondCkeyRaw === 'string' && byondCkeyRaw.trim() ? byondCkeyRaw.trim() : null;
  const byondDisplayRaw = obj.byondDisplayKey ?? obj.byond_display_key;
  const byondDisplayKey = typeof byondDisplayRaw === 'string' && byondDisplayRaw.trim() ? byondDisplayRaw.trim() : null;
  const byondVerified = Boolean(obj.byondVerified ?? obj.byond_verified);
  const rawHasDmrun = obj.hasDmrunAccount ?? obj.has_dmrun_account;
  const hasDmrunAccount = typeof rawHasDmrun === 'boolean' ? rawHasDmrun : Boolean(email);
  const rawHasPassword = obj.hasPassword ?? obj.has_password;
  const expNum = Number(obj.expiresAt ?? obj.expires_at ?? obj.exp);
  return {
    sub: typeof obj.sub === 'string' ? obj.sub : undefined,
    key: key || ckey,
    ckey: ckey || key.toLowerCase().replace(/[^a-z0-9]/g, ''),
    email,
    emailVerified: Boolean(obj.emailVerified ?? obj.email_verified),
    byondCkey,
    byondDisplayKey,
    byondVerified,
    hasDmrunAccount,
    ...(typeof rawHasPassword === 'boolean' ? { hasPassword: rawHasPassword } : {}),
    issuer: typeof (obj.issuer ?? obj.iss) === 'string' ? String(obj.issuer ?? obj.iss) : null,
    expiresAt: Number.isFinite(expNum) && expNum > 0 ? expNum : null,
    passport: typeof obj.passport === 'string' && obj.passport.trim() ? obj.passport.trim() : null,
  };
}

export function normalizeHubSetupPending(raw: unknown): HubSetupPendingState | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const setupToken = String(obj.setupToken ?? obj.setup_token ?? '').trim();
  const email = String(obj.email ?? '').trim();
  if (!setupToken || !email) return null;
  const rawHasPassword = obj.hasPassword ?? obj.has_password;
  return {
    setupToken,
    email,
    ...(typeof rawHasPassword === 'boolean' ? { hasPassword: rawHasPassword } : {}),
    address: typeof obj.address === 'string' && obj.address.trim() ? obj.address.trim() : null,
    hubOrigin: typeof (obj.hubOrigin ?? obj.hub_origin) === 'string'
      ? String(obj.hubOrigin ?? obj.hub_origin).trim() || null
      : null,
  };
}

/**
 * Returns true ONLY when a server explicitly declares its own independent account system
 * (community SSO, pubkey-only/explicit pubkey auth, or standalone local email without DMRun Hub Passport).
 * Servers using DMRun Global Passport (or legacy auth) return false so per-server login clutter stays hidden.
 */
export function stationDeclaresOwnAuth(
  authConfig?: ServerAuthConfigInfo | null,
  opts?: {
    ssoLabel?: string | null;
    pubkeyAuth?: boolean;
    matchedProviders?: readonly SsoProviderConfig[];
  },
): boolean {
  const passportHubEnabled = Boolean(
    authConfig?.passportHub?.enabled ?? authConfig?.passport_hub?.enabled,
  );
  const ssoEnabled = Boolean(
    authConfig?.sso?.enabled ||
      (opts?.ssoLabel && opts.ssoLabel.trim().length > 0) ||
      (opts?.matchedProviders && opts.matchedProviders.length > 0),
  );
  const mode = (authConfig?.mode ?? '').trim().toLowerCase();
  const pubkeyExplicit = Boolean(
    mode === 'pubkey' ||
      authConfig?.pubkeyAuth === true ||
      authConfig?.pubkey_auth === true ||
      opts?.pubkeyAuth === true,
  );
  const standaloneEmail = Boolean(
    (mode === 'email' || mode === 'email-verify') && !passportHubEnabled,
  );
  return ssoEnabled || pubkeyExplicit || standaloneEmail;
}

export function normalizeHubExternalProviders(raw: unknown): HubExternalProviderItem[] {
  if (!Array.isArray(raw)) return [];
  const out: HubExternalProviderItem[] = [];
  const seen = new Set<string>();
  for (const item of raw) {
    if (!item || typeof item !== 'object' || Array.isArray(item)) continue;
    const obj = item as Record<string, unknown>;
    const id = String(obj.id ?? '').trim().toLowerCase();
    const label = String(obj.label ?? '').trim();
    if (!id || !label || seen.has(id)) continue;
    seen.add(id);
    const labelEnRaw = obj.labelEn ?? obj.label_en;
    const labelEn = typeof labelEnRaw === 'string' && labelEnRaw.trim() ? labelEnRaw.trim() : null;
    const protocol = typeof obj.protocol === 'string' && obj.protocol.trim() ? obj.protocol.trim() : null;
    const iconRaw = obj.iconUrl ?? obj.icon_url;
    const iconUrl = typeof iconRaw === 'string' && iconRaw.trim() ? iconRaw.trim() : null;
    out.push({ id, label, labelEn, protocol, iconUrl });
  }
  return out;
}

export function normalizeHubExternalPending(raw: unknown): HubExternalPendingState | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const sessionId = String(obj.sessionId ?? obj.session_id ?? '').trim();
  const providerId = String(obj.providerId ?? obj.provider_id ?? '').trim().toLowerCase();
  const authorizeUrl = String(obj.authorizeUrl ?? obj.authorize_url ?? '').trim();
  if (!sessionId && !authorizeUrl) return null;
  const expNum = Number(obj.expiresAt ?? obj.expires_at);
  return {
    sessionId,
    providerId,
    mode: obj.mode === 'link' ? 'link' : 'login',
    authorizeUrl,
    hubOrigin: typeof (obj.hubOrigin ?? obj.hub_origin) === 'string' ? String(obj.hubOrigin ?? obj.hub_origin) : null,
    address: typeof obj.address === 'string' ? obj.address : null,
    expiresAt: Number.isFinite(expNum) && expNum > 0 ? expNum : null,
  };
}

export function normalizeSsoDomainSessions(raw: unknown): SsoDomainSessionItem[] {
  if (!Array.isArray(raw)) return [];
  const out: SsoDomainSessionItem[] = [];
  const seen = new Set<string>();
  for (const item of raw) {
    if (!item || typeof item !== 'object' || Array.isArray(item)) continue;
    const obj = item as Record<string, unknown>;
    const domainKey = String(obj.domainKey ?? obj.domain_key ?? '').trim();
    if (!domainKey || seen.has(domainKey)) continue;
    seen.add(domainKey);
    const label = String(obj.label ?? 'SSO').trim() || 'SSO';
    const labelEnRaw = obj.labelEn ?? obj.label_en;
    const labelEn = typeof labelEnRaw === 'string' && labelEnRaw.trim() ? labelEnRaw.trim() : null;
    const lastVerifiedNum = Number(obj.lastVerifiedAt ?? obj.last_verified_at);
    out.push({
      domainKey,
      providerId: String(obj.providerId ?? obj.provider_id ?? 'community-sso').trim() || 'community-sso',
      label,
      labelEn,
      key: String(obj.key ?? '').trim(),
      ckey: String(obj.ckey ?? '').trim(),
      lastVerifiedAt: Number.isFinite(lastVerifiedNum) && lastVerifiedNum > 0 ? lastVerifiedNum : null,
      stations: Array.isArray(obj.stations) ? obj.stations.map(String).filter(Boolean) : [],
    });
  }
  return out;
}

/** Mirror of Rust `canonical_sso_domain_key`: derive a stable SSO domain key for Plan B sibling-station grouping. */
export function canonicalSsoDomainKey(
  serverHttpBase: string,
  serverSso?: ServerAuthSsoInfo | null,
  matchedProvider?: SsoProviderConfig | null,
): string | null {
  if (matchedProvider?.id?.trim()) {
    return `provider:${matchedProvider.id.trim().toLowerCase()}`;
  }
  const pid = (serverSso?.providerId ?? serverSso?.provider_id ?? '').trim().toLowerCase() || 'community-sso';
  const explicitDomain = (serverSso?.domain ?? '').trim().toLowerCase();
  if (explicitDomain) {
    return `domain:${explicitDomain}|${pid}`;
  }
  const loginUrl = (serverSso?.loginUrl ?? serverSso?.login_url ?? '').trim();
  if (/^https?:\/\//i.test(loginUrl)) {
    try {
      return `domain:${new URL(loginUrl).origin.toLowerCase()}|${pid}`;
    } catch { /* ignore */ }
  }
  const base = normalizeHttpBase(serverHttpBase);
  if (!base) return null;
  try {
    const u = new URL(base);
    const host = u.hostname.toLowerCase();
    const isIp = /^\d{1,3}(?:\.\d{1,3}){3}$/.test(host) || host.includes(':');
    if (pid !== 'community-sso' && !isIp) {
      const labels = host.split('.').filter(Boolean);
      if (labels.length >= 2) {
        return `site:${labels[labels.length - 2]}.${labels[labels.length - 1]}|${pid}`;
      }
    }
    const loginPrefix = loginUrl.split('?')[0].replace(/\/+$/, '').toLowerCase();
    return `origin:${u.origin.toLowerCase()}|${loginPrefix}|${pid}`;
  } catch {
    return null;
  }
}

export function normalizeHubByondPending(raw: unknown): HubByondPendingState | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const sessionId = String(obj.sessionId ?? obj.session_id ?? '').trim();
  const byondUrl = String(obj.byondUrl ?? obj.byond_url ?? '').trim();
  if (!sessionId && !byondUrl) return null;
  const expNum = Number(obj.expiresAt ?? obj.expires_at);
  return {
    sessionId,
    mode: obj.mode === 'link' ? 'link' : 'login',
    byondUrl,
    hubOrigin: typeof (obj.hubOrigin ?? obj.hub_origin) === 'string' ? String(obj.hubOrigin ?? obj.hub_origin) : null,
    expiresAt: Number.isFinite(expNum) && expNum > 0 ? expNum : null,
  };
}

export function isValidReleasesManifest(raw: unknown): raw is Record<string, unknown> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return false;
  const obj = raw as Record<string, unknown>;
  const hasVersion = typeof obj.version === 'string' && obj.version.trim().length > 0;
  const hasArtifacts = Array.isArray(obj.artifacts) && obj.artifacts.length > 0;
  const hasMirrors = Boolean(obj.mirrors && typeof obj.mirrors === 'object' && !Array.isArray(obj.mirrors));
  return hasVersion || hasArtifacts || hasMirrors;
}

export function displayHostWithPort(address: string): string {
  const trimmed = address.trim();
  if (/^byond:\/\//i.test(trimmed)) {
    return trimmed.replace(/^byond:\/\//i, '').replace(/\/+$/, '');
  }
  const base = normalizeHttpBase(trimmed);
  try {
    return new URL(base).host;
  } catch {
    return trimmed.replace(/^https?:\/\//i, '').replace(/\/+$/, '');
  }
}

/** Validate directory hosts without changing the launch scheme or explicit port. */
export function usableStationAddress(raw: string): boolean {
  const address = raw.trim();
  const separator = address.indexOf('://');
  if (separator >= 0 && !/^(?:https?|wss?|byond|dmruns?)$/i.test(address.slice(0, separator))) return false;
  const endpoint = separator < 0 ? address : address.slice(separator + 3);
  if (!endpoint || endpoint.startsWith('/') || /[\s\\\x00-\x1f\x7f]/.test(endpoint)) return false;
  try {
    const url = new URL('https://' + endpoint);
    return !!url.hostname && !url.username && !url.password && url.port !== '0';
  } catch {
    return false;
  }
}

/** Normalize any user/server address into an HTTP(S) base URL suitable as session/probe key. */
export function normalizeHttpBase(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  if (/^dmrun:\/\//i.test(trimmed)) {
    try {
      const u = new URL(trimmed);
      const nested = u.searchParams.get('server') || u.searchParams.get('url') || u.searchParams.get('address');
      if (nested) return normalizeHttpBase(nested);
      if (u.host) return `https://${u.host}`;
    } catch {
      return '';
    }
  }
  if (/^byond:\/\//i.test(trimmed)) {
    return trimmed.replace(/\/+$/, '').toLowerCase();
  }
  const withProto = /^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed)
    ? trimmed
    : (/^(localhost|127\.0\.0\.1|\[::1\]|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/i.test(trimmed)
      ? `http://${trimmed}`
      : `https://${trimmed}`);
  try {
    const u = new URL(withProto);
    if (u.protocol === 'ws:') u.protocol = 'http:';
    else if (u.protocol === 'wss:') u.protocol = 'https:';
    else if (u.protocol !== 'http:' && u.protocol !== 'https:') return trimmed.replace(/\/+$/, '');
    const path = u.pathname === '/' ? '' : u.pathname.replace(/\/+$/, '');
    return `${u.protocol}//${u.host}${path}`;
  } catch {
    return trimmed.replace(/\/+$/, '');
  }
}

/** Build a `dmrun://` deep link for launching the native desktop client from the Web Launcher. */
export function buildDmrunProtocolUrl(address: string, title?: string): string {
  const base = normalizeHttpBase(address) || address.trim();
  const params = new URLSearchParams({ url: base });
  if (title) params.set('title', title);
  return `dmrun://connect?${params.toString()}`;
}

/** Map Launcher StudioPersona to the canonical `tool`/`persona` query value. */
export function studioPersonaToolParam(persona: StudioPersona): string {
  return persona === 'developer' ? 'dev' : persona;
}

/** Build a `dmrun://studio?tool=<tool>` deep link for waking the native desktop Studio. */
export function buildDmrunStudioProtocolUrl(persona: StudioPersona): string {
  return `dmrun://studio?tool=${encodeURIComponent(studioPersonaToolParam(persona))}`;
}

/** Build a direct remote Studio web URL (`<remoteUrl>/?persona=<tool>[&token=...]`). */
export function buildStudioRemoteUrl(baseUrl: string, persona: StudioPersona, token?: string): string {
  const base = (normalizeHttpBase(baseUrl) || baseUrl.trim()).replace(/\/+$/, '');
  const tool = studioPersonaToolParam(persona);
  const params = new URLSearchParams(persona === 'world' ? { tool } : { persona: tool });
  const tok = token?.trim();
  if (tok) params.set('token', tok);
  const hash = persona === 'operator' ? 'operator' : persona === 'developer' ? 'developer' : 'atelier';
  return `${base}/?${params.toString()}#${hash}`;
}

/** Validate banner/icon image URLs before setting `<img src>` to prevent `javascript:` URLs. */
export function safeImageUrl(raw: string | null | undefined): string {
  if (!raw) return '';
  const s = raw.trim();
  if (/^https?:\/\//i.test(s) || s.startsWith('/') || s.startsWith('./')) return s;
  return '';
}

/** Resolve the HTTP(S) browser-playable URL for a server, or null for BYOND-only servers without a webUrl. */
export function resolveServerWebUrl(address: string, webUrl?: string | null): string | null {
  const explicit = webUrl?.trim() ?? '';
  if (explicit) {
    try {
      const u = new URL(explicit);
      if (u.protocol === 'http:' || u.protocol === 'https:') return explicit;
    } catch {
      /* ignore invalid explicit webUrl */
    }
  }
  const trimmed = address.trim();
  if (!trimmed || /^byond:\/\//i.test(trimmed)) return null;
  if (/^https?:\/\//i.test(trimmed)) {
    try {
      const u = new URL(trimmed);
      if (u.protocol === 'http:' || u.protocol === 'https:') return trimmed;
    } catch {
      return null;
    }
  }
  const norm = normalizeHttpBase(trimmed);
  return /^https?:\/\//i.test(norm) ? norm : null;
}

/** Detect the visitor's OS/distro from navigator.userAgentData, userAgent, and platform. */
export function detectUserOs(env?: {
  userAgentDataPlatform?: string;
  userAgent?: string;
  platform?: string;
}): DetectedOs {
  const nav = env === undefined && typeof navigator !== 'undefined'
    ? (navigator as Navigator & { userAgentData?: { platform?: string } })
    : undefined;
  const uad = String(env?.userAgentDataPlatform ?? nav?.userAgentData?.platform ?? '').toLowerCase();
  const ua = String(env?.userAgent ?? nav?.userAgent ?? '').toLowerCase();
  const plat = String(env?.platform ?? nav?.platform ?? '').toLowerCase();
  const combined = `${uad} ${plat} ${ua}`;

  if (/\b(windows|win32|win64|wow64)\b/.test(combined) || uad === 'windows' || uad.startsWith('win')) {
    return 'windows';
  }
  if (/ubuntu|debian|linuxmint|\bmint\b|pop!_os|pop_os|popos|\bpop\b|kali/.test(combined)) {
    return 'linux-deb';
  }
  if (/fedora|rhel|centos|rocky|alma|opensuse|suse/.test(combined)) {
    return 'linux-rpm';
  }
  if (/\blinux\b|\bx11\b|nixos|\barch\b|manjaro|gentoo|wayland/.test(combined) || uad === 'linux') {
    return 'linux';
  }
  return /macintosh|macintel|mac os|macos/.test(combined) ? 'macos' : 'unknown';
}

const ARTIFACT_ORDER_RANK: Record<DownloadArtifactKind, number> = {
  'win-exe': 0,
  'win-zip': 1,
  'linux-run': 2,
  'linux-deb': 3,
  'linux-rpm': 4,
  'linux-targz': 5,
  other: 6,
};

export const OS_PRIMARY_ARTIFACT_KIND: Partial<Record<DetectedOs, DownloadArtifactKind>> = {
  windows: 'win-exe',
  'linux-deb': 'linux-deb',
  'linux-rpm': 'linux-rpm',
  linux: 'linux-run',
};

export const CANONICAL_ARTIFACT_LABELS: Partial<Record<DownloadArtifactKind, { en: string; zh: string }>> = {
  'win-exe': { en: 'Windows Installer (.exe)', zh: 'Windows 一键安装程序 (.exe)' },
  'win-zip': { en: 'Windows Portable (.zip)', zh: 'Windows 绿色便携版 (.zip)' },
  'linux-run': { en: 'Linux Universal Installer (.run)', zh: 'Linux 通用一键安装程序 (.run)' },
  'linux-deb': { en: 'Debian / Ubuntu Package (.deb)', zh: 'Debian / Ubuntu 安装包 (.deb)' },
  'linux-rpm': { en: 'Fedora / RHEL Package (.rpm)', zh: 'Fedora / RHEL 安装包 (.rpm)' },
  'linux-targz': { en: 'Linux Portable Archive (.tar.gz)', zh: 'Linux 便携压缩包 (.tar.gz)' },
};

/** Classify a release artifact by filename/URL into a canonical download package kind. */
export function classifyReleaseArtifact(
  art: Pick<ReleaseArtifact, 'filename' | 'url' | 'label' | 'os'>,
): DownloadArtifactKind {
  const hay = `${art.filename || ''} ${art.url || ''} ${art.label || ''}`.toLowerCase();
  if (/\.exe\b/.test(hay)) return 'win-exe';
  if (/\.zip\b/.test(hay)) return 'win-zip';
  if (/\.run\b/.test(hay)) return 'linux-run';
  if (/\.deb\b/.test(hay)) return 'linux-deb';
  if (/\.rpm\b/.test(hay)) return 'linux-rpm';
  if (/(\.tar\.gz|\.tgz)\b/.test(hay)) return 'linux-targz';
  return 'other';
}

/** Order release artifacts deterministically with the detected OS primary package FIRST, followed by fixed logical order. */
export function orderReleaseArtifacts(
  artifacts: readonly ReleaseArtifact[],
  detectedOs: DetectedOs,
): OrderedReleaseArtifact[] {
  const primaryKind = OS_PRIMARY_ARTIFACT_KIND[detectedOs];
  const classified: OrderedReleaseArtifact[] = artifacts.map((art) => {
    const kind = classifyReleaseArtifact(art);
    return {
      ...art,
      kind,
      recommended: kind === primaryKind,
    };
  });
  let primaryAssigned = false;
  for (const item of classified) {
    if (item.recommended) {
      if (primaryAssigned) item.recommended = false;
      else primaryAssigned = true;
    }
  }
  return classified.sort((a, b) => {
    if (a.recommended !== b.recommended) return a.recommended ? -1 : 1;
    const rankDiff = ARTIFACT_ORDER_RANK[a.kind] - ARTIFACT_ORDER_RANK[b.kind];
    if (rankDiff !== 0) return rankDiff;
    return (a.filename || a.label).localeCompare(b.filename || b.label);
  });
}

export function hostOf(address: string): string {
  const base = normalizeHttpBase(address);
  try {
    return new URL(base).hostname.toLowerCase();
  } catch {
    return address.toLowerCase();
  }
}

/** Match configured SSO providers against a target server address. */
export function matchSsoProviders(address: string, providers: readonly SsoProviderConfig[]): SsoProviderConfig[] {
  const host = hostOf(address);
  return providers.filter((p) => {
    if (!p.entryUrl && !p.loginUrl) return false;
    if (!p.serverMatch || p.serverMatch.length === 0) return true;
    return p.serverMatch.some((pattern) => {
      const pat = pattern.trim().toLowerCase();
      if (!pat || pat === '*') return true;
      if (pat.startsWith('*.')) {
        const suffix = pat.slice(1);
        return host.endsWith(suffix) || host === pat.slice(2);
      }
      return host === pat || address.toLowerCase().includes(pat);
    });
  });
}

export function defaultLauncherState(): LauncherStateSnapshot {
  return {
    t: 'launcher_state',
    version: '',
    presetBrand: null,
    favorites: [],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: DEFAULT_MIRRORS[0],
      error: null,
      servers: [],
      discoveredMirrors: [],
    },
    probes: {},
    sessions: {},
    ssoPending: null,
    hubAccount: null,
    hubByondPending: null,
    localIdentityFingerprint: null,
    local: {
      dir: '',
      entries: [],
      error: null,
      runningDme: null,
    },
    studio: {
      workspace: '',
      remoteUrl: '',
      remoteTokenSet: false,
      detectedWorkspaces: [],
      assetCounts: null,
      engineAvailable: false,
      enginePath: null,
      studioDistAvailable: false,
      vscodeExtPath: null,
      fleet: {
        remote: false,
        loading: false,
        error: null,
        instances: [],
      },
    },
  };
}

export function defaultReleasesState(locale: Locale, bases?: Partial<Record<DownloadMirrorId, string>>): ReleasesState {
  const cnBase = (bases?.cn || DEFAULT_DOWNLOAD_BASES.cn.baseUrl).replace(/\/+$/, '');
  const globalBase = (bases?.global || DEFAULT_DOWNLOAD_BASES.global.baseUrl).replace(/\/+$/, '');
  const makeArtifacts = (base: string): ReleaseArtifact[] => [
    {
      os: 'windows',
      label: 'Windows Installer (.exe)',
      labelZh: 'Windows 一键安装程序 (.exe)',
      filename: 'DMRun-Client-Setup-x86_64.exe',
      url: `${base}/releases/DMRun-Client-Setup-x86_64.exe`,
    },
    {
      os: 'windows',
      label: 'Windows Portable (.zip)',
      labelZh: 'Windows 绿色便携版 (.zip)',
      filename: 'dmrun-client-windows-x86_64.zip',
      url: `${base}/releases/dmrun-client-windows-x86_64.zip`,
    },
    {
      os: 'linux',
      label: 'Linux Universal Installer (.run)',
      labelZh: 'Linux 通用一键安装程序 (.run)',
      filename: 'dmrun-client-linux-x86_64-installer.run',
      url: `${base}/releases/dmrun-client-linux-x86_64-installer.run`,
    },
    {
      os: 'linux',
      label: 'Debian / Ubuntu Package (.deb)',
      labelZh: 'Debian / Ubuntu 安装包 (.deb)',
      filename: 'dmrun-client_0.1.3_amd64.deb',
      url: `${base}/releases/dmrun-client_0.1.3_amd64.deb`,
    },
    {
      os: 'linux',
      label: 'Fedora / RHEL Package (.rpm)',
      labelZh: 'Fedora / RHEL 安装包 (.rpm)',
      filename: 'dmrun-client-0.1.3-1.x86_64.rpm',
      url: `${base}/releases/dmrun-client-0.1.3-1.x86_64.rpm`,
    },
    {
      os: 'linux',
      label: 'Linux Portable Archive (.tar.gz)',
      labelZh: 'Linux 便携压缩包 (.tar.gz)',
      filename: 'dmrun-client-linux-x86_64.tar.gz',
      url: `${base}/releases/dmrun-client-linux-x86_64.tar.gz`,
    },
  ];
  return {
    version: 'latest',
    loading: false,
    mirror: locale === 'zh-Hans' ? 'cn' : 'global',
    mirrors: {
      cn: { ...DEFAULT_DOWNLOAD_BASES.cn, baseUrl: cnBase },
      global: { ...DEFAULT_DOWNLOAD_BASES.global, baseUrl: globalBase },
    },
    artifacts: {
      cn: makeArtifacts(cnBase),
      global: makeArtifacts(globalBase),
    },
    history: [],
  };
}
