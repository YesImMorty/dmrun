import { replayBrowser, type ReplayBrowserHandle, type ReplaySourceOption } from './replay-browser.js';
// Unified DMRun Launcher UI — powers BOTH:
//   1. Native Desktop Launcher inside native-client's transparent WebView (via NativeLauncherAdapter)
//   2. Standalone Web Launcher deployed to Cloudflare Workers on dmrun.org
//      (via WebLauncherAdapter)
//
// Zero hardcoded community SSO brands: all SSO providers come dynamically from
// server `/auth/config`, packager `/launcher-presets.json`, or user `config.json`.

import {
  type LauncherAuthFeedbackMsg,
  type NativeSettingsStateMsg,
  type ServerAuthSsoInfo,
  type ServerProbeItem,
  type SsoProviderConfig,
  type StudioEmbedOpenMsg,
  type ThemeMode,
  type ToastSeverity,
  type UpdaterStateMsg,
  type UpdaterStatus,
  type WindowStateMsg,
} from './native-bridge.js';
import {
  applyThemeMode,
  formatByteSize,
  normalizeUpdaterState,
  resolveEffectiveTheme,
  SettingsOverlay,
  ssoProvidersEqual,
  stringArraysEqual,
} from './settings-overlay.js';
import {
  type Locale,
  SUPPORTED_LOCALES,
  TRANSLATE_ICON_SVG,
  normalizeLocale,
  resolveLocaleDict,
} from './i18n-locales.js';
import { renderMarkdownInto, selectLocalizedReleaseNotes } from './markdown-lite.js';
import { type CardContext, syncStationCards } from './launcher-cards.js';
import { ICONS } from './launcher-icons.js';
import { LAUNCHER_COPY, type CopyKey } from './launcher-copy.js';
import {
  type LauncherTab,
  type SitesFilter,
  type DownloadMirrorId,
  type StudioPersona,
  type DetectedOs,
  type DownloadArtifactKind,
  type ReleaseArtifact,
  type ReleaseHistoryItem,
  type ReleasesState,
  type HubAccountSummary,
  type HubByondPendingState,
  type HubExternalPendingState,
  type HubSetupPendingState,
  type LauncherStateSnapshot,
  type LauncherHostAdapter,
  type LauncherAppOptions,
  DEFAULT_MIRRORS,
  HERO_ROTATE_INTERVAL_MS,
  HERO_BANNER_ROTATE_INTERVAL_MS,
  defaultHeroStationArtUrl,
  normalizeBannerUrls,
  resolveHeroArtUrl,
  resolveHeroArtUrls,
  resolveHeroImageFit,
  safeImageUrl,
  normalizeHubAccount,
  normalizeByondAccount,
  normalizeHubByondPending,
  normalizeHubExternalProviders,
  normalizeHubExternalPending,
  normalizeHubSetupPending,
  normalizeSsoDomainSessions,
  stationDeclaresOwnAuth,
  canonicalSsoDomainKey,
  displayHostWithPort,
  normalizeHttpBase,
  resolveServerWebUrl,
  buildDmrunStudioProtocolUrl,
  buildStudioRemoteUrl,
  detectUserOs,
  CANONICAL_ARTIFACT_LABELS,
  orderReleaseArtifacts,
  hostOf,
  isLocalHostAddress,
  matchSsoProviders,
  defaultLauncherState,
  defaultReleasesState,
} from './launcher-core.js';
import { linkLook, WebLauncherAdapter } from './launcher-adapters.js';
import { type UnifiedStation, admissionClosed, admissionLabel, buildStations, filterStations } from './launcher-stations.js';

// Keep the public entry point stable for both host integrations.
export * from './launcher-core.js';
export * from './launcher-adapters.js';
export { LAUNCHER_COPY } from './launcher-copy.js';

export const DMRUN_GITHUB_REPO_URL = 'https://github.com/sernseek/dmrun';

function artifactOsIconSvg(kind: DownloadArtifactKind): { icon: string; name: string } {
  switch (kind) {
    case 'win-exe': return { icon: ICONS.osWin, name: 'windows' };
    case 'win-zip': return { icon: ICONS.osArchive, name: 'archive' };
    case 'linux-run': return { icon: ICONS.osLinux, name: 'linux' };
    case 'linux-deb': return { icon: ICONS.osDeb, name: 'debian' };
    case 'linux-rpm': return { icon: ICONS.osRpm, name: 'fedora' };
    case 'linux-targz': return { icon: ICONS.osArchive, name: 'archive' };
    default: return { icon: ICONS.download, name: 'download' };
  }
}

type AuthTab = 'quick' | 'keypair' | 'email' | 'token';
type EmbeddedStudioView = 'overview' | 'operator' | 'atelier' | 'developer' | 'access';
type EmbeddedAtelierTool = 'world' | 'dmi' | 'gags' | 'dmm';

function parseEmbeddedStudioView(raw: unknown): EmbeddedStudioView | null {
  if (typeof raw !== 'string') return null;
  const s = raw.trim().toLowerCase().replace(/^#/, '');
  if (s === 'overview' || s === 'operator' || s === 'atelier' || s === 'developer' || s === 'access') {
    return s;
  }
  if (s === 'dev') return 'developer';
  if (s === 'world' || s === 'dmi' || s === 'gags' || s === 'dmm' || s.startsWith('atelier-')) {
    return 'atelier';
  }
  return null;
}

function parseEmbeddedAtelierTool(raw: unknown): EmbeddedAtelierTool | undefined {
  if (typeof raw !== 'string') return undefined;
  const m = /^(?:atelier-)?(world|dmi|gags|dmm)$/i.exec(raw.trim());
  return m ? (m[1].toLowerCase() as EmbeddedAtelierTool) : undefined;
}

/**
 * Strictly validate that a URL from embedded Studio (`dmrun:open-native-game` or
 * `dmrun:open-external-url`) points to a loopback HTTP server (`http://127.0.0.1:<port>`,
 * `http://localhost:<port>`, or `http://[::1]:<port>`). Rejects non-loopback hosts, non-HTTP
 * schemes, credentials, and portless origins.
 */
export function parseLoopbackLiveGameUrl(raw: unknown): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed || /[\u0000-\u001f\u007f\s]/.test(trimmed)) return null;
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }
  if (parsed.protocol !== 'http:') return null;
  if (parsed.username || parsed.password) return null;
  const host = parsed.hostname.toLowerCase();
  const isLoopback = host === '127.0.0.1' || host === 'localhost' || host === '[::1]' || host === '::1';
  if (!isLoopback) return null;
  let portNum: number;
  if (parsed.port) {
    if (!/^[1-9]\d{0,4}$/.test(parsed.port)) return null;
    portNum = Number(parsed.port);
  } else {
    const authority = trimmed.slice('http://'.length).split(/[/?#]/, 1)[0] ?? '';
    if (!authority.endsWith(':80')) return null;
    portNum = 80;
  }
  if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) return null;
  const normalizedHost = host === '::1' ? '[::1]' : host;
  return `http://${normalizedHost}:${portNum}`;
}

/**
 * Validate a live game or external URL sent by the trusted same-origin embedded Studio
 * iframe (`dmrun:open-native-game` or `dmrun:open-external-url`). Accepts both local
 * loopback and remote `http:` / `https:` URLs while rejecting non-HTTP schemes,
 * embedded credentials, control characters, whitespace, and invalid/empty hostnames.
 */
export function parseTrustedLiveGameUrl(raw: unknown): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed || /[\u0000-\u001f\u007f\s]/.test(trimmed)) return null;
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
  if (parsed.username || parsed.password) return null;
  const host = parsed.hostname.trim().toLowerCase();
  if (!host || host === '0.0.0.0' || host === '::' || host === '[::]') return null;
  if (parsed.port) {
    if (!/^[1-9]\d{0,4}$/.test(parsed.port)) return null;
    const portNum = Number(parsed.port);
    if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) return null;
  }
  return parsed.href;
}

export function sanitizeLiveMappingPlayerName(raw: unknown): string {
  if (typeof raw !== 'string') return 'Mapper';
  const cleaned = raw.replace(/\s+/g, ' ').replace(/[\u0000-\u001f\u007f]/g, '').trim().slice(0, 32);
  return /[\p{Alphabetic}\p{Number}]/u.test(cleaned) ? cleaned : 'Mapper';
}

export function sanitizeLiveMappingTitle(raw: unknown): string {
  if (typeof raw !== 'string') return 'DMRun Live Mapping';
  const cleaned = raw.replace(/\s+/g, ' ').replace(/[\u0000-\u001f\u007f]/g, '').trim().slice(0, 80);
  return cleaned || 'DMRun Live Mapping';
}

export class LauncherApp {
  readonly doc: Document;
  readonly win: Window;
  readonly root: HTMLDivElement;
  readonly adapter: LauncherHostAdapter;
  private readonly settingsOverlay?: SettingsOverlay;
  private readonly options: LauncherAppOptions;
  private readonly listeners: AbortController;

  private tab: LauncherTab = 'home';
  private studioSubView: 'hub' | 'local' | 'host' = 'hub';
  private locale: Locale;
  private themeMode: ThemeMode;
  private readonly detectedOs: DetectedOs;
  private readonly cachedBridgeToken: string;
  private windowMaximized = false;
  private windowFullscreen = false;
  private windowFrameless = true;
  private cancelPendingWindowDrag: (() => void) | null = null;
  private state: LauncherStateSnapshot = defaultLauncherState();
  private updaterState: UpdaterStateMsg | null = null;
  private updaterDeltaMeta: { isDelta: boolean; fullTotalBytes: number | null } = {
    isDelta: false,
    fullTotalBytes: null,
  };
  private updaterBannerDismissed = false;
  private initialTabApplied = false;
  private ssoProviders: SsoProviderConfig[] = [];
  private directoryMirrors: string[] = [...DEFAULT_MIRRORS];
  private releases: ReleasesState;
  private studioDirtyWatcher?: MutationObserver;
  private studioDraftDirty = false;
  private embeddedStudio: {
    url: string;
    persona: StudioPersona;
    originPersona: StudioPersona;
    view: EmbeddedStudioView;
    tool?: EmbeddedAtelierTool;
    title: string;
    rawUrl?: string;
    remote: boolean;
    remoteHost?: string;
    liveInstanceId?: string;
    loading: boolean;
    returnTab: LauncherTab;
    returnSubView: 'hub' | 'host';
  } | null = null;
  private studioEmbedRemote = false;
  private studioRemoteConfigOpen = false;
  private pendingStudioView?: EmbeddedStudioView;
  private pendingStudioLiveInstanceId?: string;

  // UI view state
  private selectedAddress = '';
  private directAddress = '';
  private sitesFilter: SitesFilter = 'all';
  private showAdult = false;
  private sitesSearch = '';
  private addingStation = false;
  private stationDraft = { name: '', address: '', description: '' };
  private byondLoginModalOpen = false;
  private byondLoginBusy = false;
  private byondLoginError: string | null = null;
  private byondLoginKeyDraft = '';
  private composingInput: Element | null = null;
  private pendingBodyRender = false;
  private directProbePending = '';
  private landingLayout = '';
  private heroSnapshot = '';
  private titlebarSnapshot = '';
  private directSnapshot = '';
  private replayBrowserHandle: ReplayBrowserHandle | null = null;
  private replayBrowserLocale: Locale | null = null;
  private modalReturnFocus: HTMLElement | null = null;
  private authViewSnapshot = '';
  private stationCache?: UnifiedStation[];
  private localPort = 8380;
  private localLenient = true;
  private localDefines = '';
  private hostFleetRemote = false;
  private remoteStudioUrl = '';
  private remoteStudioToken = '';
  private workspaceInput = '';
  private playerName = '';
  private lastPickedSeq = 0;

  // Home Hero carousel auto-rotation state
  private readonly reducedMotion: boolean;
  private readonly heroRotateIntervalMs: number;
  private heroRotateTimer: ReturnType<typeof setInterval> | null = null;
  private heroRotationPaused = false;
  private heroUserPinned = false;
  private windowFocused = true;

  // Per-station Hero multi-banner cross-fade carousel state
  private readonly heroBannerRotateIntervalMs: number;
  private heroBannerTimer: ReturnType<typeof setInterval> | null = null;
  private heroBannerTransitionTimer: ReturnType<typeof setTimeout> | null = null;
  private heroBannerStationKey = '';
  private heroBannerUrls: string[] = [];
  private heroBannerIndex = 0;
  private heroBannerFailed = new Set<string>();
  private heroBannerFadeGen = 0;
  private heroBannerMediaEl: HTMLElement | null = null;
  private heroBannerImgEl: HTMLImageElement | null = null;
  private heroBannerOverlayEl: HTMLImageElement | null = null;
  private heroBannerDotsEl: HTMLElement | null = null;
  private heroBannerIsDefault = false;
  private hasAppliedLauncherState = false;
  private disposed = false;

  // Titlebar dropdown popovers & Modals
  private openMenu: 'locale' | 'theme' | null = null;
  private authModalAddress: string | null = null;
  private authTab: AuthTab | null = null;
  private authTargetDraft: string | null = null;
  private authEmailMode: 'otp' | 'login' | 'register' | 'reset' = 'otp';
  private authEmailScope: 'hub' | 'server' | null = null;
  private authEmailDraft = '';
  private authOtpCodeDraft = '';
  private hubSetupKeyDraft = '';
  private hubSetupPasswordDraft = '';
  private hubSetPasswordOpen = false;
  private hubSetPasswordDraft = '';
  private hubBindFormOpen = false;
  private hubBindEmail = '';
  private hubBindCode = '';
  private hubBindPassword = '';
  private hubBindKey = '';
  private hubFallbackCode = '';
  private authFeedback: { text: string; isError: boolean } | null = null;
  private lastAuthSubmitKind: string | null = null;
  private authCooldownUntil = 0;
  private quickOpen = false;
  private quickQuery = '';
  private refreshQuickList?: () => void;
  private dossierAddress: string | null = null;
  private addStationModalOpen = false;
  private changelogModalOpen = false;
  private studioModalPersona: StudioPersona | null = null;
  private studioModalUrl = 'http://127.0.0.1:8394';
  private studioModalToken = '';
  private studioModalBusy = false;
  private studioModalError: string | null = null;
  private confirmDiscardModal: { message: string; onConfirm: () => void } | null = null;

  // Containers
  private readonly barEl: HTMLElement;
  private readonly updaterBannerEl: HTMLElement;
  private readonly bodyEl: HTMLElement;
  private readonly studioEmbedEl: HTMLElement;
  private readonly modalBackEl: HTMLDivElement;
  private readonly toastEl: HTMLDivElement;
  private toastTimer: ReturnType<typeof setTimeout> | undefined;
  private probeToast?: { endpoint: string; previous?: ServerProbeItem };
  private launchingAddress: string | null = null;
  private launchingResetTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(options: LauncherAppOptions) {
    this.options = options;
    this.doc = options.doc ?? document;
    this.win = this.doc.defaultView ?? window;
    this.adapter = options.adapter;
    this.settingsOverlay = options.settingsOverlay;
    this.locale = normalizeLocale(options.locale, 'zh-Hans');
    this.themeMode = options.themeMode ?? 'dark';
    this.reducedMotion = this.win.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    this.heroUserPinned = this.reducedMotion;
    this.detectedOs = options.detectedOs ?? detectUserOs();
    this.heroRotateIntervalMs =
      typeof options.heroRotateIntervalMs === 'number' &&
      Number.isFinite(options.heroRotateIntervalMs) &&
      options.heroRotateIntervalMs >= 0
        ? options.heroRotateIntervalMs
        : HERO_ROTATE_INTERVAL_MS;
    this.heroBannerRotateIntervalMs =
      typeof options.heroBannerRotateIntervalMs === 'number' &&
      Number.isFinite(options.heroBannerRotateIntervalMs) &&
      options.heroBannerRotateIntervalMs >= 0
        ? options.heroBannerRotateIntervalMs
        : HERO_BANNER_ROTATE_INTERVAL_MS;
    this.cachedBridgeToken = this.extractBridgeTokenFromWindow();
    this.releases = defaultReleasesState(this.locale);
    const AbortCtor = (this.win as unknown as { AbortController?: typeof AbortController }).AbortController ?? AbortController;
    this.listeners = new AbortCtor();

    this.doc.documentElement.lang = this.locale;
    this.doc.documentElement.dataset.style = 'flat';
    applyThemeMode(this.doc, this.themeMode);

    // Real-time OS color-scheme sync when following system theme.
    try {
      const mql = this.win.matchMedia?.('(prefers-color-scheme: light)');
      if (mql) {
        const onSchemeChange = () => {
          if (this.themeMode !== 'system') return;
          applyThemeMode(this.doc, 'system');
          this.renderTitlebar();
          this.syncEmbeddedStudioContext();
        };
        if (typeof mql.addEventListener === 'function') {
          mql.addEventListener('change', onSchemeChange, { signal: this.listeners.signal });
        } else {
          const legacy = mql as MediaQueryList & {
            addListener?: (fn: () => void) => void;
            removeListener?: (fn: () => void) => void;
          };
          if (typeof legacy.addListener === 'function') {
            legacy.addListener(onSchemeChange);
            this.listeners.signal.addEventListener('abort', () => legacy.removeListener?.(onSchemeChange), { once: true });
          }
        }
      }
    } catch {
      /* matchMedia unavailable in minimal test DOMs */
    }

    this.root = this.doc.createElement('div');
    this.root.className = 'dm-launcher-root';
    this.root.dataset.launcherHost = this.adapter.mode;
    if (typeof this.win.addEventListener === 'function') {
      this.win.addEventListener('resize', () => this.syncActiveHeroFit(), { signal: this.listeners.signal });
      this.win.addEventListener('blur', () => { this.windowFocused = false; }, { signal: this.listeners.signal });
      this.win.addEventListener('focus', () => { this.windowFocused = true; }, { signal: this.listeners.signal });
    }

    this.barEl = this.doc.createElement('header');
    this.barEl.id = 'dm-launcher-bar';
    this.barEl.className = 'dm-lbar';

    this.updaterBannerEl = this.doc.createElement('div');
    this.updaterBannerEl.id = 'dm-update-banner';
    this.updaterBannerEl.className = 'dm-update-banner';
    this.updaterBannerEl.setAttribute('role', 'status');
    this.updaterBannerEl.setAttribute('aria-live', 'polite');
    this.updaterBannerEl.hidden = true;

    this.bodyEl = this.doc.createElement('main');
    this.bodyEl.className = 'dm-lbody';
    // Do not detach the IME's input when a probe or directory refresh completes.
    this.bodyEl.addEventListener('compositionstart', (event) => {
      const input = event.target as Element | null;
      if (input?.matches('.dm-direct-input, .dm-search-box, .dm-add-form input')) {
        this.composingInput = input;
      }
    }, { signal: this.listeners.signal });
    this.bodyEl.addEventListener('compositionend', () => {
      this.composingInput = null;
      // The final input event can follow compositionend.
      if (this.pendingBodyRender) setTimeout(() => {
        if (!this.disposed && this.pendingBodyRender) this.renderBody();
      }, 0);
    }, { signal: this.listeners.signal });

    this.studioEmbedEl = this.doc.createElement('section');
    this.studioEmbedEl.id = 'dm-studio-embed';
    this.studioEmbedEl.className = 'dm-studio-embed';
    this.studioEmbedEl.hidden = true;

    this.modalBackEl = this.doc.createElement('div');
    this.modalBackEl.className = 'dm-modal-back';
    this.modalBackEl.setAttribute('aria-hidden', 'true');
    this.modalBackEl.addEventListener('pointerdown', (e) => {
      if (e.target === this.modalBackEl) this.closeModals();
    }, { signal: this.listeners.signal });

    this.toastEl = this.doc.createElement('div');
    this.toastEl.className = 'dm-ltoast';
    this.toastEl.setAttribute('role', 'status');
    this.toastEl.setAttribute('aria-live', 'polite');

    this.root.append(this.barEl, this.updaterBannerEl, this.bodyEl, this.studioEmbedEl, this.modalBackEl, this.toastEl);
    options.mount.append(this.root);

    this.doc.addEventListener('pointerdown', (e) => {
      if (!this.openMenu) return;
      if ((e.target as Element | null)?.closest('.dm-lbar-menu-wrap')) return;
      this.closeMenu(false);
    }, { signal: this.listeners.signal });

    this.barEl.addEventListener('keydown', event => {
      if (event.isComposing || event.altKey || event.metaKey || event.ctrlKey) return;
      const target = event.target as HTMLElement;
      const trigger = target.closest<HTMLButtonElement>('[aria-haspopup="menu"]');
      if (trigger && ['ArrowDown', 'ArrowUp'].includes(event.key)) {
        event.preventDefault();
        if (!this.openMenu) trigger.click();
        this.focusMenuItem(event.key === 'ArrowUp' ? 'last' : 'first');
        return;
      }
      const menu = target.closest('[role=menu]');
      if (menu && event.key === 'Tab') {
        this.closeMenu(true);
        return;
      }
      const group = menu ?? target.closest('[role=tablist]');
      if (!group) return;
      const keys = menu ? ['ArrowUp', 'ArrowDown'] : ['ArrowLeft', 'ArrowRight'];
      if (![...keys, 'Home', 'End'].includes(event.key)) return;
      event.preventDefault();
      const buttons = Array.from(group.querySelectorAll('button'));
      const index = buttons.findIndex(button => button === target);
      const next = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1
        : (index + (event.key === keys[0] ? -1 : 1) + buttons.length) % buttons.length;
      buttons[next]?.focus();
      if (!menu) buttons[next]?.click();
    }, { signal: this.listeners.signal });

    this.win.addEventListener('keydown', (e) => {
      // Only handle launcher shortcuts when launcher is visible.
      if (!this.isVisible() || e.defaultPrevented || e.isComposing || e.keyCode === 229 || this.composingInput === e.target) return;
      if (this.doc.getElementById('confirm-exit-modal') || this.doc.querySelector('.dm-settings-backdrop.open')) return;
      if (this.hasOpenModal() && e.key === 'Tab') {
        const items = Array.from(this.modalBackEl.querySelectorAll<HTMLElement>(
          'a[href], button:enabled, input:enabled:not([type=hidden]), textarea:enabled, select:enabled, [tabindex="0"]',
        )).filter(item => !item.closest('[hidden]') && item.getClientRects().length);
        const from = this.doc.activeElement;
        const first = items[0], last = items[items.length - 1];
        if (first && (!this.modalBackEl.contains(from) || from === (e.shiftKey ? first : last))) {
          e.preventDefault();
          (e.shiftKey ? last : first).focus();
        }
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !this.hasOpenModal() && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        this.closeMenu(true);
        this.openQuickConnect();
        return;
      }
      if (e.key === 'Escape') {
        if (this.openMenu !== null) {
          e.preventDefault();
          this.closeMenu(true);
          return;
        }
        if (this.hasOpenModal()) {
          e.preventDefault();
          this.closeModals();
        }
        return;
      }
      // Keep browser navigation, Find, reload and editing shortcuts available on the web.
      if (this.adapter.mode === 'web') return;
      const target = (e.composedPath?.()[0] ?? e.target) as Element | null;
      const inEditable = !!target?.closest?.('input, textarea, select, [contenteditable]:not([contenteditable="false"])');
      const code = e.code || e.key || '';
      const keyLower = (e.key || '').toLowerCase();
      if (code === 'F3' || code === 'F5' || code === 'F7' ||
          (e.altKey && !e.ctrlKey && !e.metaKey && (code === 'ArrowLeft' || code === 'ArrowRight' || e.key === 'ArrowLeft' || e.key === 'ArrowRight')) ||
          ((e.ctrlKey || e.metaKey) && !e.altKey && (
            /^(?:Key[BDEFGHJKLNOPRSTUW])$/.test(code) || (!code && keyLower.length === 1 && 'bdefghjklnoprstuw'.includes(keyLower)) ||
            (!inEditable && (/^(?:Key[AQVXYZ])$/.test(code) || (!code && keyLower.length === 1 && 'aqvxyz'.includes(keyLower))))
          ))) {
        e.preventDefault();
      }
    // Native shell controls stop key bubbling at document to isolate game input.
    }, { capture: true, signal: this.listeners.signal });

    this.doc.addEventListener('dragover', (e) => {
      if (this.isVisible()) e.preventDefault();
    }, { signal: this.listeners.signal });
    this.doc.addEventListener('drop', (e) => {
      if (this.isVisible()) e.preventDefault();
    }, { signal: this.listeners.signal });

    this.win.addEventListener('message', (ev: MessageEvent) => {
      if (!this.embeddedStudio) return;
      const origin = this.win.location?.origin;
      if (!origin || origin === 'null' || ev.origin !== origin) return;
      const frame = this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame');
      if (frame?.contentWindow && ev.source !== frame.contentWindow) return;
      const data = ev.data as Record<string, unknown> | null;
      if (!data || typeof data !== 'object') return;
      if (data.type === 'dmrun-studio-ready') {
        this.embeddedStudio.loading = false;
        const loadingEl = this.studioEmbedEl.querySelector<HTMLElement>('#dm-studio-embed-loading');
        if (loadingEl) loadingEl.hidden = true;
        const reportedView = parseEmbeddedStudioView(data.view);
        const reportedTool = parseEmbeddedAtelierTool(data.tool);
        if (reportedView) {
          this.applyEmbeddedStudioViewState(reportedView, reportedTool);
        }
        this.syncEmbeddedStudioContext({ consumeInstance: true });
      } else if (data.type === 'dmrun:studio-view-changed') {
        if (!frame?.contentWindow || ev.source !== frame.contentWindow) return;
        const nextView = parseEmbeddedStudioView(data.view);
        if (!nextView) return;
        const nextTool = parseEmbeddedAtelierTool(data.tool);
        this.applyEmbeddedStudioViewState(nextView, nextTool);
      } else if (data.type === 'dmrun-studio-launch-game' && typeof data.address === 'string' && data.address.trim()) {
        this.adapter.launchGame({
          address: data.address.trim(),
          title: typeof data.title === 'string' ? data.title : undefined,
        });
      } else if (data.type === 'dmrun-studio-open-replay' && typeof data.url === 'string' && data.url.trim()) {
        const assetBase = typeof data.assetBase === 'string' && data.assetBase.trim() ? data.assetBase.trim() : undefined;
        this.adapter.openReplay?.(data.url.trim(), assetBase, data.export === true);
      } else if (data.type === 'dmrun:open-native-game') {
        if (this.adapter.mode !== 'native') return;
        if (!frame?.contentWindow || ev.source !== frame.contentWindow) return;
        const trustedUrl = parseTrustedLiveGameUrl(data.url);
        if (!trustedUrl) return;
        this.adapter.launchGame({
          address: trustedUrl,
          ...(data.playerName !== undefined ? { playerName: sanitizeLiveMappingPlayerName(data.playerName) } : {}),
          title: sanitizeLiveMappingTitle(data.title),
        });
      } else if (data.type === 'dmrun:open-external-url') {
        if (this.adapter.mode !== 'native') return;
        if (!frame?.contentWindow || ev.source !== frame.contentWindow) return;
        const trustedUrl = parseTrustedLiveGameUrl(data.url);
        if (!trustedUrl) return;
        this.adapter.openExternal(trustedUrl);
      }
    }, { signal: this.listeners.signal });

    this.render();
    void this.adapter.initialize?.(this);
  }

  private extractBridgeTokenFromWindow(): string {
    try {
      const search = this.win.location?.search ?? '';
      if (search) {
        const sp = new URLSearchParams(search);
        const fromQuery = (sp.get('dmrun_tok') || sp.get('token') || '').trim();
        if (fromQuery) return fromQuery;
      }
    } catch {
      /* ignore opaque/invalid location */
    }
    try {
      const cookies = this.doc.cookie || '';
      const port = this.win.location?.port || '';
      const names = port ? [`dmrun_tok_${port}`, 'dmrun_tok'] : ['dmrun_tok'];
      for (const name of names) {
        const re = new RegExp(`(?:^|;\\s*)${name}=([^;]+)`);
        const m = re.exec(cookies);
        if (m?.[1]) return decodeURIComponent(m[1].trim());
      }
    } catch {
      /* ignore cookie access failure */
    }
    return '';
  }

  private readBridgeToken(): string {
    return this.cachedBridgeToken || this.extractBridgeTokenFromWindow();
  }

  private decorateStudioProxyUrl(
    rawUrl: string,
    opts?: { view?: EmbeddedStudioView; instanceId?: string },
  ): string {
    const trimmed = rawUrl.trim();
    if (!trimmed) return trimmed;
    try {
      const baseHref = this.win.location?.href && /^https?:/i.test(this.win.location.href)
        ? this.win.location.href
        : 'http://127.0.0.1/';
      const parsed = new URL(trimmed, baseHref);
      if (!parsed.pathname.startsWith('/studio-proxy')) {
        return trimmed;
      }
      parsed.searchParams.set('embed', '1');
      parsed.searchParams.set('theme', resolveEffectiveTheme(this.themeMode, this.win));
      parsed.searchParams.set('lang', this.locale);
      if (opts?.view) {
        parsed.hash = `#${opts.view}`;
        parsed.searchParams.set('persona', opts.view);
        if (opts.view !== 'atelier') {
          parsed.searchParams.delete('tool');
        }
      }
      if (opts?.instanceId) {
        parsed.searchParams.set('instance', opts.instanceId);
      }
      const winOrigin = this.win.location?.origin;
      const isSameOrigin = trimmed.startsWith('/') || (!!winOrigin && winOrigin !== 'null' && parsed.origin === winOrigin);
      if (isSameOrigin && !parsed.searchParams.has('dmrun_tok')) {
        const tok = this.readBridgeToken();
        if (tok) parsed.searchParams.set('dmrun_tok', tok);
      }
      return parsed.toString();
    } catch {
      return trimmed;
    }
  }

  private syncEmbeddedStudioContext(opts?: {
    view?: EmbeddedStudioView;
    tool?: EmbeddedAtelierTool;
    consumeInstance?: boolean;
  }): void {
    if (!this.embeddedStudio) return;
    const frame = this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame');
    const targetWin = frame?.contentWindow;
    const origin = this.win.location?.origin;
    if (!targetWin || !origin || origin === 'null') return;
    try {
      const parsed = new URL(this.embeddedStudio.url, this.win.location.href);
      if (parsed.origin !== origin) return;
      const msg: Record<string, unknown> = {
        type: 'dmrun-studio-sync',
        theme: resolveEffectiveTheme(this.themeMode, this.win),
        lang: this.locale,
      };
      if (opts?.view) msg.view = opts.view;
      if (opts?.tool) msg.tool = opts.tool;
      if (this.embeddedStudio.liveInstanceId) {
        msg.instance = this.embeddedStudio.liveInstanceId;
        if (opts?.consumeInstance) {
          this.embeddedStudio.liveInstanceId = undefined;
        }
      }
      targetWin.postMessage(msg, origin);
    } catch {
      /* ignore postMessage failure */
    }
  }

  private resolveNormalizedRemoteStudio(): { cleanUrl: string; cleanToken: string } {
    const rawUrl = this.remoteStudioUrl.trim();
    let cleanUrl = rawUrl;
    let cleanToken = this.remoteStudioToken.trim();
    if (rawUrl) {
      try {
        const candidate = /^[a-z][a-z0-9+.-]*:\/\//i.test(rawUrl)
          ? rawUrl
          : (/^(localhost|127\.0\.0\.1|\[::1\]|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/i.test(rawUrl)
            ? `http://${rawUrl}` : `https://${rawUrl}`);
        const parsed = new URL(candidate);
        if (!cleanToken) {
          const qTok = parsed.searchParams.get('token')?.trim();
          if (qTok) {
            cleanToken = qTok;
            this.remoteStudioToken = qTok;
          }
        }
        const normalized = normalizeHttpBase(candidate);
        if (normalized) {
          cleanUrl = normalized;
          this.remoteStudioUrl = normalized;
        }
      } catch {
        /* let host surface parse error */
      }
    }
    return { cleanUrl, cleanToken };
  }

  private isWorkshopRemoteActive(): boolean {
    return this.adapter.mode === 'web' || (this.hostFleetRemote && Boolean(this.remoteStudioUrl.trim()));
  }

  private launchStudioFromWorkshop(
    persona: StudioPersona,
    opts?: { targetView?: EmbeddedStudioView; instanceId?: string },
  ): void {
    const useRemote = this.isWorkshopRemoteActive();
    const { cleanUrl, cleanToken } = useRemote
      ? this.resolveNormalizedRemoteStudio()
      : { cleanUrl: '', cleanToken: '' };
    this.pendingStudioView = opts?.targetView;
    this.pendingStudioLiveInstanceId = opts?.instanceId?.trim() || undefined;
    if (this.adapter.mode === 'native') {
      this.showToast(this.t('studioLaunching'), 'info');
    }
    this.adapter.openStudio({
      persona,
      workspace: this.workspaceInput || this.state.studio.workspace,
      remote: useRemote,
      remoteUrl: useRemote ? cleanUrl : '',
      remoteToken: useRemote ? (cleanToken || undefined) : undefined,
    });
  }

  private isVisible(): boolean {
    if (this.adapter.mode === 'web') return true;
    return this.doc.body.dataset.nativeMode === 'launcher';
  }

  private t(key: CopyKey): string {
    return resolveLocaleDict(LAUNCHER_COPY, this.locale)[key];
  }

  private formatPlayersCount(count: number): string {
    const unit = count === 1 ? this.t('playerCountSingle') : this.t('playersCountUnit');
    return `${count} ${unit}`;
  }

  getLocale(): Locale {
    return this.locale;
  }

  getTab(): LauncherTab {
    return this.tab;
  }

  getStudioSubView(): 'hub' | 'local' | 'host' {
    return this.studioSubView;
  }

  openStudioSubView(subView: 'hub' | 'local' | 'host'): void {
    const targetTab: LauncherTab = this.adapter.mode === 'web' ? 'features' : 'studio';
    const apply = () => {
      this.tab = targetTab;
      this.studioSubView = subView;
      if (this.adapter.mode === 'native') {
        if (subView === 'local' && this.state.local.entries.length === 0) {
          this.adapter.scanLocal({});
        } else if (subView === 'host' && !this.hostFleetRemote && this.state.studio.fleet.instances.length === 0 && !this.state.studio.fleet.loading) {
          this.adapter.refreshStudio({ workspace: this.workspaceInput || this.state.studio.workspace, remote: false });
        }
      }
      this.render();
    };
    if (this.embeddedStudio) {
      this.requestConfirmCloseEmbeddedStudio(apply);
      return;
    }
    apply();
  }

  selectTab(tab: LauncherTab): void {
    const isHostAlias = tab === 'host';
    const resolved: LauncherTab = tab === 'replays' ? tab : this.adapter.mode === 'web'
      ? (tab === 'download' ? 'download' : (tab === 'features' || tab === 'studio' || isHostAlias) ? 'features' : 'home')
      : ((tab === 'features' || tab === 'studio' || isHostAlias) ? 'studio' : 'home');
    const nextSubView: 'hub' | 'local' | 'host' = isHostAlias
      ? 'host'
      : (resolved === 'studio' || resolved === 'features')
        ? 'hub'
        : this.studioSubView;
    const hadEmbed = this.embeddedStudio !== null;
    const apply = () => {
      const tabChanged = this.tab !== resolved;
      const subChanged = this.studioSubView !== nextSubView;
      if (!tabChanged && !subChanged) {
        if (hadEmbed) this.render();
        if (tab === 'sites' && resolved === 'home') {
          this.bodyEl.querySelector('.dm-sites-toolbar')?.scrollIntoView?.({ block: 'start' });
        }
        return;
      }
      this.tab = resolved;
      this.studioSubView = nextSubView;
      if (isHostAlias && this.adapter.mode === 'native') {
        if (this.state.local.entries.length === 0) this.adapter.scanLocal({});
        if (!this.hostFleetRemote && this.state.studio.fleet.instances.length === 0 && !this.state.studio.fleet.loading) {
          this.adapter.refreshStudio({ workspace: this.workspaceInput || this.state.studio.workspace, remote: false });
        }
      }
      this.render();
      if (tab === 'sites' && resolved === 'home') {
        this.bodyEl.querySelector('.dm-sites-toolbar')?.scrollIntoView?.({ block: 'start' });
      }
    };
    if (hadEmbed) {
      this.requestConfirmCloseEmbeddedStudio(apply);
      return;
    }
    apply();
  }

  getDetectedOs(): DetectedOs {
    return this.detectedOs;
  }

  getEmbeddedStudio(): { url: string; persona: StudioPersona; title: string; rawUrl?: string } | null {
    if (!this.embeddedStudio) return null;
    const { url, persona, title, rawUrl } = this.embeddedStudio;
    return { url, persona, title, rawUrl };
  }

  openEmbeddedStudio(msg: Pick<StudioEmbedOpenMsg, 'url' | 'persona' | 'title' | 'rawUrl'>): void {
    const rawTarget = (msg.url || '').trim();
    if (!/^https?:\/\//i.test(rawTarget) && !rawTarget.startsWith('/')) return;
    const requestedView = this.pendingStudioView;
    this.pendingStudioView = undefined;
    const requestedInstance = this.pendingStudioLiveInstanceId;
    this.pendingStudioLiveInstanceId = undefined;

    const decoratedUrl = this.decorateStudioProxyUrl(rawTarget, {
      view: requestedView,
      instanceId: requestedInstance,
    });
    const rawPersona = String(msg.persona ?? 'developer').toLowerCase().replace(/^atelier-/, '');
    const persona: StudioPersona = rawPersona === 'world' || rawPersona === 'dmi' || rawPersona === 'gags' || rawPersona === 'dmm' || rawPersona === 'operator'
      ? rawPersona
      : 'developer';
    let urlView: EmbeddedStudioView | null = null;
    let urlTool: EmbeddedAtelierTool | undefined;
    try {
      const baseHref = this.win.location?.href && /^https?:/i.test(this.win.location.href)
        ? this.win.location.href
        : 'http://127.0.0.1/';
      const parsed = new URL(decoratedUrl, baseHref);
      urlView = parseEmbeddedStudioView(parsed.hash) ?? parseEmbeddedStudioView(parsed.searchParams.get('persona'));
      urlTool = parseEmbeddedAtelierTool(parsed.searchParams.get('tool')) ?? parseEmbeddedAtelierTool(parsed.searchParams.get('persona'));
    } catch {
      /* fallback to persona */
    }
    const defaultView: EmbeddedStudioView = persona === 'operator'
      ? 'operator'
      : persona === 'developer'
        ? 'developer'
        : 'atelier';
    const view: EmbeddedStudioView = requestedView ?? urlView ?? defaultView;
    const tool: EmbeddedAtelierTool | undefined = view === 'atelier'
      ? (urlTool ?? (persona === 'world' || persona === 'dmi' || persona === 'gags' || persona === 'dmm' ? persona : 'world'))
      : undefined;

    const rawUrlTrimmed = msg.rawUrl?.trim() || undefined;
    let remote = false;
    let remoteHost: string | undefined;
    if (rawUrlTrimmed && /^https?:\/\//i.test(rawUrlTrimmed)) {
      remote = !isLocalHostAddress(rawUrlTrimmed);
      remoteHost = remote ? hostOf(rawUrlTrimmed) : undefined;
    } else if (this.isWorkshopRemoteActive()) {
      remote = true;
      remoteHost = this.remoteStudioUrl.trim() ? hostOf(this.remoteStudioUrl) : undefined;
    }

    const returnTab: LauncherTab = this.adapter.mode === 'web' ? 'features' : 'studio';
    const returnSubView: 'hub' | 'host' = persona === 'operator' ? 'host' : 'hub';
    const title = msg.title?.trim() || this.studioPersonaTitle(persona);
    const prevUrl = this.embeddedStudio?.url;
    const apply = () => {
      this.closeModals();
      this.stopHeroRotation();
      this.tab = returnTab;
      this.studioSubView = returnSubView;
      this.studioEmbedRemote = remote;
      this.embeddedStudio = {
        url: decoratedUrl,
        persona,
        originPersona: persona,
        view,
        tool,
        title,
        rawUrl: rawUrlTrimmed,
        remote,
        remoteHost,
        liveInstanceId: requestedInstance,
        loading: prevUrl !== decoratedUrl,
        returnTab,
        returnSubView,
      };
      this.renderTitlebar();
      this.renderEmbeddedStudio(prevUrl !== decoratedUrl);
    };
    if (prevUrl && prevUrl !== decoratedUrl) {
      this.requestConfirmCloseEmbeddedStudio(apply);
      return;
    }
    apply();
  }

  // A map may also have been edited after entering through DMI, GAGS or
  // another Studio tab. Only read the public same-origin marker.
  studioDiscardPrompt(): string | undefined {
    const frame = this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame');
    return frame?.contentDocument?.querySelector('html[data-world-dirty="true"], .wb[data-dirty="true"]')
      ? this.t('toolWorldDiscard') : undefined;
  }

  private trackStudioDraft(frame?: HTMLIFrameElement): void {
    this.studioDirtyWatcher?.disconnect();
    this.studioDirtyWatcher = undefined;
    if (!this.adapter.setStudioDraftDirty) return;
    const root = frame?.contentDocument?.documentElement;
    const sync = () => {
      const dirty = root?.dataset?.worldDirty === 'true';
      if (dirty === this.studioDraftDirty) return;
      this.studioDraftDirty = dirty;
      this.adapter.setStudioDraftDirty?.(dirty);
    };
    if (root && typeof MutationObserver !== 'undefined') {
      this.studioDirtyWatcher = new MutationObserver(sync);
      this.studioDirtyWatcher.observe(root, { attributes: true, attributeFilter: ['data-world-dirty'] });
    }
    sync();
  }

  private openConfirmDiscardModal(message: string, onConfirm: () => void): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.confirmDiscardModal = { message, onConfirm };
    this.renderModal();
  }

  private requestConfirmCloseEmbeddedStudio(onClosed: () => void): boolean {
    if (!this.embeddedStudio) {
      onClosed();
      return true;
    }
    const warning = this.studioDiscardPrompt();
    if (!warning) {
      this.closeEmbeddedStudio({ force: true });
      onClosed();
      return true;
    }
    this.openConfirmDiscardModal(warning, onClosed);
    return false;
  }

  closeEmbeddedStudio(options?: { force?: boolean }): boolean {
    if (!this.embeddedStudio) return true;
    const frame = this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame');
    // Removing an iframe does not reliably fire beforeunload.
    if (!options?.force) {
      const warning = this.studioDiscardPrompt();
      if (warning) {
        this.openConfirmDiscardModal(warning, () => {
          this.renderTitlebar();
        });
        return false;
      }
    }
    this.trackStudioDraft();
    if (frame) {
      try { frame.src = 'about:blank'; } catch { /* ignore */ }
    }
    this.embeddedStudio = null;
    this.studioEmbedRemote = false;
    this.bodyEl.hidden = false;
    this.studioEmbedEl.hidden = true;
    this.studioEmbedEl.replaceChildren();
    return true;
  }

  private workspaceBadgeLabel(_persona: StudioPersona): string {
    if (this.embeddedStudio?.remote || this.studioEmbedRemote) {
      if (this.embeddedStudio?.remoteHost) return this.embeddedStudio.remoteHost;
      if (this.remoteStudioUrl.trim()) return hostOf(this.remoteStudioUrl);
    }
    if (this.hostFleetRemote && this.remoteStudioUrl.trim()) {
      return hostOf(this.remoteStudioUrl);
    }
    const raw = (this.workspaceInput || this.state.studio.workspace || '').trim().replace(/[\\/]+$/, '');
    if (!raw || raw === '.') return '';
    const parts = raw.split(/[\\/]/).filter(Boolean);
    return parts[parts.length - 1] || '';
  }

  private embeddedStudioBadgeLabel(cur: NonNullable<LauncherApp['embeddedStudio']>): string {
    switch (cur.view) {
      case 'overview': return this.t('studioNavOverview');
      case 'access': return this.t('studioNavAccess');
      case 'operator': return this.t('embedOperatorTitle');
      case 'developer': return this.studioPersonaTitle('developer');
      case 'atelier': {
        const tool = cur.tool ?? (cur.persona === 'dmi' || cur.persona === 'gags' || cur.persona === 'dmm' ? cur.persona : 'world');
        return this.studioPersonaTitle(tool);
      }
    }
  }

  private applyEmbeddedStudioViewState(view: EmbeddedStudioView, tool?: EmbeddedAtelierTool): void {
    const cur = this.embeddedStudio;
    if (!cur) return;
    const nextTool = view === 'atelier' ? (tool ?? cur.tool ?? 'world') : cur.tool;
    const nextPersona: StudioPersona = view === 'atelier'
      ? (nextTool ?? 'world')
      : view === 'operator'
        ? 'operator'
        : view === 'developer'
          ? 'developer'
          : cur.persona;
    if (cur.view === view && cur.tool === nextTool && cur.persona === nextPersona) return;
    cur.view = view;
    cur.tool = nextTool;
    cur.persona = nextPersona;
    this.studioEmbedEl.dataset.studioPersona = cur.persona;
    this.updateEmbeddedStudioBar();
  }

  private switchEmbeddedStudioView(view: EmbeddedStudioView): void {
    const cur = this.embeddedStudio;
    if (!cur) return;
    const nextTool = view === 'atelier' ? (cur.tool ?? 'world') : undefined;
    cur.view = view;
    if (nextTool) cur.tool = nextTool;
    if (view === 'atelier') cur.persona = nextTool ?? 'world';
    else if (view === 'operator') cur.persona = 'operator';
    else if (view === 'developer') cur.persona = 'developer';
    this.studioEmbedEl.dataset.studioPersona = cur.persona;
    this.updateEmbeddedStudioBar();
    this.syncEmbeddedStudioContext({ view, tool: nextTool });
  }

  private buildEmbeddedStudioBar(cur: NonNullable<LauncherApp['embeddedStudio']>): HTMLElement {
    // Clean minimal native app breadcrumb bar blending directly into the app surface (no browser chrome).
    const bar = this.doc.createElement('header');
    bar.className = 'dm-studio-embed-bar';

    const backBtn = this.doc.createElement('button');
    backBtn.id = 'dm-studio-embed-back';
    backBtn.type = 'button';
    backBtn.className = 'dm-studio-embed-back';
    backBtn.style.flexShrink = '0';
    backBtn.textContent = this.t(cur.originPersona === 'operator' ? 'embedBackHost' : 'embedBackStudio');
    backBtn.addEventListener('click', () => {
      const targetTab = cur.returnTab;
      const targetSub = cur.returnSubView;
      const targetPersona = cur.originPersona;
      this.requestConfirmCloseEmbeddedStudio(() => {
        this.tab = targetTab;
        this.studioSubView = targetSub;
        this.render();
        this.bodyEl.querySelector<HTMLButtonElement>(`button[data-studio-persona="${targetPersona}"]`)?.focus();
      });
    });

    const sep = this.doc.createElement('span');
    sep.className = 'dm-crumb-sep';
    sep.setAttribute('aria-hidden', 'true');
    sep.style.flexShrink = '0';
    sep.textContent = '/';

    const badge = this.doc.createElement('span');
    badge.id = 'dm-studio-embed-badge';
    badge.className = 'dm-studio-embed-tool';
    badge.textContent = this.embeddedStudioBadgeLabel(cur);

    const titleEl = this.doc.createElement('span');
    titleEl.id = 'dm-studio-embed-title';
    titleEl.className = 'dm-studio-embed-title';
    titleEl.textContent = cur.title;

    // Compact native-styled view switcher tabs across all Studio workspaces (zero iframe reload).
    const nav = this.doc.createElement('nav');
    nav.id = 'dm-studio-embed-nav';
    nav.className = 'dm-seg dm-studio-embed-nav';
    nav.setAttribute('role', 'tablist');
    nav.style.padding = '2px';
    nav.style.gap = '2px';
    nav.style.marginLeft = '4px';
    nav.style.flexShrink = '0';

    const navItems: Array<{ view: EmbeddedStudioView; key: CopyKey }> = [
      { view: 'overview', key: 'studioNavOverview' },
      { view: 'operator', key: 'studioNavOperator' },
      { view: 'atelier', key: 'studioNavAtelier' },
      { view: 'developer', key: 'studioNavDeveloper' },
      { view: 'access', key: 'studioNavAccess' },
    ];
    for (const item of navItems) {
      const active = cur.view === item.view;
      const tabBtn = this.doc.createElement('button');
      tabBtn.type = 'button';
      tabBtn.dataset.studioEmbedView = item.view;
      tabBtn.setAttribute('role', 'tab');
      tabBtn.setAttribute('aria-pressed', String(active));
      tabBtn.setAttribute('aria-selected', String(active));
      tabBtn.style.height = '22px';
      tabBtn.style.padding = '0 8px';
      tabBtn.style.fontSize = '11.5px';
      tabBtn.textContent = this.t(item.key);
      tabBtn.addEventListener('click', () => this.switchEmbeddedStudioView(item.view));
      nav.append(tabBtn);
    }

    const wsName = this.workspaceBadgeLabel(cur.persona);
    const wsEl = wsName
      ? this.makePill(wsName, cur.remote ? 'mono accent dm-studio-embed-ws' : 'mono dm-studio-embed-ws')
      : null;
    if (wsEl) {
      wsEl.id = 'dm-studio-embed-workspace';
      if (cur.remote) wsEl.dataset.remoteHost = wsName;
    }

    bar.append(backBtn, sep, badge);
    const onInitialView = cur.view === (cur.originPersona === 'operator'
      ? 'operator'
      : cur.originPersona === 'developer'
        ? 'developer'
        : 'atelier');
    if (cur.title !== badge.textContent && onInitialView) {
      bar.append(titleEl);
    }
    bar.append(nav);
    if (wsEl) bar.append(wsEl);
    if (cur.view === 'atelier' && (cur.tool ?? cur.persona) === 'world' && cur.rawUrl) {
      // Native download support varies. Open the standalone editor without
      // moving either the bridge secret or the Studio session into the browser.
      let url: URL | undefined;
      try { url = new URL(cur.rawUrl); } catch { /* no direct Studio endpoint */ }
      if (url && /^https?:$/.test(url.protocol) && !url.username && !url.password) {
        url.search = '?tool=world';
        url.hash = 'atelier';
        const target = url.href;
        const open = this.doc.createElement('button');
        open.id = 'dm-studio-world-browser';
        open.type = 'button';
        open.className = 'dm-studio-embed-back';
        open.title = this.t('toolWorldBrowserHint');
        this.setIcon(open, ICONS.external);
        open.append(this.t('toolWorldBrowser'));
        open.addEventListener('click', () => {
          this.showToast(this.t('toolWorldBrowserHint'), 'info');
          this.adapter.openExternal(target);
        });
        bar.append(open);
      }
    }
    return bar;
  }

  private updateEmbeddedStudioBar(): void {
    const cur = this.embeddedStudio;
    if (!cur) return;
    const bar = this.buildEmbeddedStudioBar(cur);
    const oldBar = this.studioEmbedEl.querySelector('.dm-studio-embed-bar');
    if (oldBar) oldBar.replaceWith(bar);
    else this.studioEmbedEl.prepend(bar);
  }

  private renderEmbeddedStudio(reloadFrame: boolean): void {
    const cur = this.embeddedStudio;
    if (!cur) {
      this.studioEmbedEl.hidden = true;
      this.studioEmbedEl.replaceChildren();
      return;
    }
    this.bodyEl.hidden = true;
    this.studioEmbedEl.hidden = false;
    this.studioEmbedEl.dataset.studioPersona = cur.persona;

    const existingFrame = !reloadFrame
      ? this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame')
      : null;

    const bar = this.buildEmbeddedStudioBar(cur);

    if (existingFrame) {
      const oldBar = this.studioEmbedEl.querySelector('.dm-studio-embed-bar');
      if (oldBar) oldBar.replaceWith(bar);
      else this.studioEmbedEl.prepend(bar);
      const loadingEl = this.studioEmbedEl.querySelector<HTMLElement>('#dm-studio-embed-loading');
      if (loadingEl) loadingEl.textContent = this.t('embedLoading');
      this.syncEmbeddedStudioContext();
      return;
    }

    const stage = this.doc.createElement('div');
    stage.className = 'dm-studio-embed-stage';

    const loadingEl = this.doc.createElement('div');
    loadingEl.id = 'dm-studio-embed-loading';
    loadingEl.className = 'dm-studio-embed-loading';
    loadingEl.textContent = this.t('embedLoading');
    loadingEl.hidden = !cur.loading;

    // Keep same-origin cookies enabled (no opaque-origin sandbox) and pass embed/theme/lang/dmrun_tok.
    const iframe = this.doc.createElement('iframe');
    iframe.id = 'dm-studio-embed-frame';
    iframe.className = 'dm-studio-frame';
    iframe.setAttribute('allow', 'clipboard-read; clipboard-write');
    iframe.title = cur.title;
    iframe.addEventListener('load', () => {
      if (!iframe.isConnected || iframe !== this.studioEmbedEl.querySelector('#dm-studio-embed-frame')) return;
      this.trackStudioDraft(iframe);
      if (this.embeddedStudio) this.embeddedStudio.loading = false;
      loadingEl.hidden = true;
      this.syncEmbeddedStudioContext();
    });
    iframe.src = cur.url;

    stage.append(loadingEl, iframe);
    this.studioEmbedEl.replaceChildren(bar, stage);
  }

  setLocale(locale: Locale): void {
    const norm = normalizeLocale(locale, this.locale);
    this.locale = norm;
    this.doc.documentElement.lang = norm;
    this.releases.mirror = norm === 'zh-Hans' ? 'cn' : 'global';
    this.settingsOverlay?.setLocale(norm);
    this.render();
    if (this.embeddedStudio) {
      this.renderEmbeddedStudio(false);
      this.syncEmbeddedStudioContext();
    }
  }

  getThemeMode(): ThemeMode {
    return this.themeMode;
  }

  setThemeMode(mode: ThemeMode): void {
    this.themeMode = mode;
    applyThemeMode(this.doc, mode);
    this.renderTitlebar();
    this.syncEmbeddedStudioContext();
  }

  applyWindowState(msg: WindowStateMsg): void {
    this.windowMaximized = !!msg.maximized;
    this.windowFullscreen = !!msg.fullscreen;
    if (typeof msg.frameless === 'boolean') this.windowFrameless = msg.frameless;
    this.renderTitlebar();
  }

  applySettingsState(msg: Partial<NativeSettingsStateMsg>): void {
    let launcherChanged = false;
    if (typeof msg.locale === 'string' && msg.locale.trim()) {
      const nextLocale = normalizeLocale(msg.locale, this.locale);
      if (nextLocale !== this.locale) {
        this.locale = nextLocale;
        this.doc.documentElement.lang = this.locale;
        launcherChanged = true;
      }
    }
    if (msg.themeMode === 'dark' || msg.themeMode === 'light' || msg.themeMode === 'system') {
      if (msg.themeMode !== this.themeMode) {
        this.themeMode = msg.themeMode;
        applyThemeMode(this.doc, this.themeMode);
        launcherChanged = true;
      }
    }
    if (Array.isArray(msg.ssoProviders) && !ssoProvidersEqual(this.ssoProviders, msg.ssoProviders)) {
      this.ssoProviders = msg.ssoProviders;
      launcherChanged = true;
    }
    if (
      Array.isArray(msg.directoryMirrors) &&
      msg.directoryMirrors.length > 0 &&
      !stringArraysEqual(this.directoryMirrors, msg.directoryMirrors)
    ) {
      this.directoryMirrors = msg.directoryMirrors;
      launcherChanged = true;
    }
    if (typeof msg.playerName === 'string') {
      const nextName = msg.playerName.trim();
      if (nextName !== this.playerName) {
        this.playerName = nextName;
        launcherChanged = true;
      }
    }
    this.settingsOverlay?.applySettingsState(msg);
    if (launcherChanged) {
      this.render();
      this.syncEmbeddedStudioContext();
    }
  }

  applyLauncherState(next: LauncherStateSnapshot): void {
    this.hasAppliedLauncherState = true;
    const previous = this.state.directory;
    const prevWorkspace = this.state.studio.workspace;
    const loaded = next.directory && !next.directory.loading && !next.directory.error;
    const rawNext = next as LauncherStateSnapshot & {
      hub_account?: unknown;
      hub_setup_pending?: unknown;
      hub_byond_pending?: unknown;
      hub_external_providers?: unknown;
      hub_external_pending?: unknown;
      sso_domains?: unknown;
      byond_account?: unknown;
      byond_hub?: unknown;
    };
    const nextHubAccount = normalizeHubAccount(rawNext.hubAccount ?? rawNext.hub_account);
    const nextByondAccount = normalizeByondAccount(rawNext.byond_account ?? rawNext.byondAccount);
    const nextHubSetupPending = normalizeHubSetupPending(
      rawNext.hubSetupPending ?? rawNext.hub_setup_pending,
    );
    const nextHubPending = normalizeHubByondPending(rawNext.hubByondPending ?? rawNext.hub_byond_pending);
    const nextHubExtProviders = normalizeHubExternalProviders(
      rawNext.hubExternalProviders ?? rawNext.hub_external_providers,
    );
    const nextHubExtPending = normalizeHubExternalPending(
      rawNext.hubExternalPending ?? rawNext.hub_external_pending,
    );
    const nextSsoDomains = normalizeSsoDomainSessions(rawNext.ssoDomains ?? rawNext.sso_domains);
    this.stationCache = undefined;
    const prevByondLoggedIn = Boolean(this.state.byondAccount?.loggedIn);
    this.state = {
      ...defaultLauncherState(),
      ...next,
      hubAccount: nextHubAccount,
      byondAccount: nextByondAccount,
      byondHub: rawNext.byondHub ?? (rawNext.byond_hub as LauncherStateSnapshot['byondHub']) ?? defaultLauncherState().byondHub,
      hubSetupPending: nextHubSetupPending,
      hubByondPending: nextHubPending,
      hubExternalProviders: nextHubExtProviders,
      hubExternalPending: nextHubExtPending,
      ssoDomains: nextSsoDomains,
      directory: { ...defaultLauncherState().directory, ...(next.directory ?? {}) },
      local: { ...defaultLauncherState().local, ...(next.local ?? {}) },
      studio: {
        ...defaultLauncherState().studio,
        ...(next.studio ?? {}),
        fleet: { ...defaultLauncherState().studio.fleet, ...(next.studio?.fleet ?? {}) },
      },
    };
    if (nextByondAccount.loggedIn && (!prevByondLoggedIn || this.byondLoginBusy)) {
      this.byondLoginBusy = false;
      this.byondLoginError = null;
      if (this.byondLoginModalOpen) {
        this.closeModals(false);
      }
    }
    if (nextHubAccount?.hasDmrunAccount) {
      this.hubBindFormOpen = false;
      this.hubBindCode = '';
      this.hubBindPassword = '';
    }
    if (!nextHubSetupPending) {
      this.hubSetupKeyDraft = '';
      this.hubSetupPasswordDraft = '';
    }
    if (!nextHubAccount) {
      this.hubSetPasswordOpen = false;
      this.hubSetPasswordDraft = '';
    }
    if (!nextHubPending) {
      this.hubFallbackCode = '';
    }
    if (!this.initialTabApplied) {
      this.initialTabApplied = true;
      const initTab = next.initialTab;
      if (initTab === 'host') {
        this.tab = this.adapter.mode === 'web' ? 'features' : 'studio';
        this.studioSubView = 'host';
      } else if (initTab === 'studio') {
        this.tab = this.adapter.mode === 'web' ? 'features' : 'studio';
        this.studioSubView = 'hub';
      } else if (initTab === 'home' || initTab === 'sites') {
        this.tab = 'home';
      }
    }
    if (next.pickedPath && typeof next.pickedPath.seq === 'number' && next.pickedPath.seq > this.lastPickedSeq) {
      this.lastPickedSeq = next.pickedPath.seq;
      if (next.pickedPath.target === 'studio_workspace' && next.pickedPath.path) {
        this.workspaceInput = next.pickedPath.path;
      }
    }
    if (this.state.studio.workspace && (!this.workspaceInput || this.state.studio.workspace !== prevWorkspace)) {
      this.workspaceInput = this.state.studio.workspace;
    }
    if (!this.remoteStudioUrl && this.state.studio.remoteUrl) {
      this.remoteStudioUrl = this.state.studio.remoteUrl;
    }
    const stations = this.buildUnifiedStations();
    if (
      stations.length > 0 &&
      (!this.selectedAddress || !stations.some((s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress))
    ) {
      this.selectedAddress = stations[0].httpBase || stations[0].address;
    }
    // The adapter replaces the probe object even when status stays the same.
    // Unrelated host updates and newer notifications must leave one another alone.
    if (this.probeToast && this.getProbeFor(this.probeToast.endpoint) !== this.probeToast.previous) {
      this.hideToast();
    }
    if (this.directProbePending && this.getProbeFor(this.directProbePending)) this.directProbePending = '';
    if (this.launchingAddress && next.ssoPending) {
      this.clearLaunchingState();
    }
    this.render(true);
    if (loaded && previous.loading && this.recoveringDirectory) this.showToast(this.t('dirRecovered'), 'success');
    if (!next.directory?.loading) this.recoveringDirectory = Boolean(next.directory?.error);
  }

  private recoveringDirectory = false;

  applyUpdaterState(input: UpdaterStateMsg | Record<string, unknown>): void {
    const raw = input as Record<string, unknown>;
    const next = normalizeUpdaterState(input);
    const prev = this.updaterState;
    const rawDeltaFlag = raw.isDelta ?? raw.is_delta;
    const rawMode = typeof (raw.updateMode ?? raw.update_mode) === 'string'
      ? String(raw.updateMode ?? raw.update_mode).toLowerCase()
      : '';
    const isDelta = typeof rawDeltaFlag === 'boolean'
      ? rawDeltaFlag
      : rawMode === 'delta' || Boolean(next.assetName && next.assetName.toLowerCase().endsWith('.dmrpatch'));
    const rawFull = raw.fullTotalBytes ?? raw.full_total_bytes;
    const fullNum = Number(rawFull);
    const fullTotalBytes = rawFull !== undefined && rawFull !== null && rawFull !== '' && Number.isFinite(fullNum) && fullNum > 0
      ? fullNum
      : null;
    this.updaterDeltaMeta = { isDelta, fullTotalBytes };
    if (
      next.status === 'downloading' ||
      next.status === 'verifying' ||
      next.status === 'installing' ||
      (next.status === 'available' && next.latestVersion && next.latestVersion !== prev?.latestVersion)
    ) {
      this.updaterBannerDismissed = false;
    }
    this.updaterState = next;
    this.renderUpdateBanner();
    if (this.changelogModalOpen) this.renderModal();
  }

  getUpdaterState(): UpdaterStateMsg | null {
    return this.updaterState;
  }

  updateReleasesBases(bases: Partial<Record<DownloadMirrorId, string>>): void {
    this.releases = defaultReleasesState(this.locale, bases);
    if (this.tab === 'home' || this.tab === 'download') this.renderBody();
  }

  applyReleasesManifest(raw: Record<string, unknown>): void {
    const version = typeof raw.version === 'string' && raw.version ? raw.version : this.releases.version;
    const parseArtifactList = (
      mirrorsObj: Record<string, Record<string, unknown>> | null,
      topArtifacts: unknown[] | null,
      id: DownloadMirrorId,
      allowDefaultFallback: boolean,
    ): ReleaseArtifact[] => {
      const entry = mirrorsObj?.[id] ?? (id === 'cn' ? mirrorsObj?.china : undefined);
      const files = Array.isArray(entry?.files) ? entry.files : (Array.isArray(entry?.artifacts) ? entry.artifacts : null);
      if (files && files.length > 0) {
        return files
          .filter((f): f is Record<string, unknown> => !!f && typeof f === 'object' && typeof f.url === 'string')
          .map((f) => {
            const rawSize = Number(f.sizeBytes ?? f.size_bytes ?? 0);
            return {
              os: String(f.os ?? f.platform ?? '').toLowerCase() === 'linux' ? 'linux' : 'windows',
              label: String(f.label ?? f.filename ?? 'Download'),
              labelZh: typeof (f.labelZh ?? f.label_zh) === 'string' ? String(f.labelZh ?? f.label_zh) : undefined,
              filename: String(f.filename ?? ''),
              url: String(f.url),
              sha256: typeof f.sha256 === 'string' ? f.sha256 : undefined,
              sizeBytes: Number.isFinite(rawSize) && rawSize > 0 ? rawSize : undefined,
            };
          });
      }
      if (topArtifacts && topArtifacts.length > 0) {
        const mapped = topArtifacts
          .filter((f): f is Record<string, unknown> => !!f && typeof f === 'object')
          .map((f): ReleaseArtifact | null => {
            const urls = (f.urls && typeof f.urls === 'object' ? f.urls : null) as Record<string, unknown> | null;
            const url = String(urls?.[id] ?? f.url ?? '');
            if (!url) return null;
            const rawSize = Number(f.sizeBytes ?? f.size_bytes ?? 0);
            return {
              os: String(f.platform ?? f.os ?? '').toLowerCase() === 'linux' ? 'linux' : 'windows',
              label: String(f.label ?? f.filename ?? 'Download'),
              labelZh: typeof (f.labelZh ?? f.label_zh) === 'string' ? String(f.labelZh ?? f.label_zh) : undefined,
              filename: String(f.filename ?? ''),
              url,
              sha256: typeof f.sha256 === 'string' ? f.sha256 : undefined,
              sizeBytes: Number.isFinite(rawSize) && rawSize > 0 ? rawSize : undefined,
            };
          })
          .filter((x): x is ReleaseArtifact => x !== null);
        if (mapped.length > 0) return mapped;
      }
      if (!allowDefaultFallback) return [];
      const base = typeof (entry?.baseUrl ?? entry?.base_url) === 'string'
        ? String(entry?.baseUrl ?? entry?.base_url)
        : this.releases.mirrors[id].baseUrl;
      return defaultReleasesState(this.locale, { [id]: base }).artifacts[id];
    };

    const mirrorsObj = (raw.mirrors && typeof raw.mirrors === 'object' ? raw.mirrors : null) as Record<string, Record<string, unknown>> | null;
    const topArtifacts = Array.isArray(raw.artifacts) ? raw.artifacts : null;
    const publishedAt = typeof (raw.published_at ?? raw.publishedAt) === 'string'
      ? String(raw.published_at ?? raw.publishedAt).trim() || null
      : this.releases.publishedAt ?? null;
    const rawNotes = raw.release_notes ?? raw.releaseNotes ?? raw.notes ?? raw.body;
    const releaseNotes = typeof rawNotes === 'string' && rawNotes.trim()
      ? rawNotes
      : this.releases.releaseNotes ?? null;

    let history = this.releases.history;
    if (Array.isArray(raw.history)) {
      const seenTags = new Set<string>();
      const parsed: ReleaseHistoryItem[] = [];
      for (const item of raw.history) {
        if (!item || typeof item !== 'object') continue;
        const rec = item as Record<string, unknown>;
        const itemVersion = typeof rec.version === 'string' && rec.version.trim()
          ? rec.version.trim().replace(/^v/i, '')
          : '';
        const itemTag = typeof rec.tag === 'string' && rec.tag.trim()
          ? rec.tag.trim()
          : (itemVersion ? `v${itemVersion}` : '');
        if (!itemTag || seenTags.has(itemTag)) continue;
        const itemMirrors = (rec.mirrors && typeof rec.mirrors === 'object' ? rec.mirrors : null) as Record<string, Record<string, unknown>> | null;
        const itemArtifacts = Array.isArray(rec.artifacts) ? rec.artifacts : null;
        const cnFiles = parseArtifactList(itemMirrors, itemArtifacts, 'cn', false);
        const globalFiles = parseArtifactList(itemMirrors, itemArtifacts, 'global', false);
        if (cnFiles.length === 0 && globalFiles.length === 0) continue;
        seenTags.add(itemTag);
        const itemPublished = typeof (rec.published_at ?? rec.publishedAt) === 'string'
          ? String(rec.published_at ?? rec.publishedAt).trim() || null
          : null;
        const itemRawNotes = rec.release_notes ?? rec.releaseNotes ?? rec.notes ?? rec.body;
        const itemNotes = typeof itemRawNotes === 'string' && itemRawNotes.trim() ? itemRawNotes : null;
        const cleanVersion = itemVersion || itemTag.replace(/^v/i, '');
        const isLatest = typeof (rec.is_latest ?? rec.isLatest) === 'boolean'
          ? Boolean(rec.is_latest ?? rec.isLatest)
          : (cleanVersion === version.replace(/^v/i, ''));
        parsed.push({
          version: cleanVersion,
          tag: itemTag,
          publishedAt: itemPublished,
          releaseNotes: itemNotes,
          isLatest,
          artifacts: {
            cn: cnFiles.length > 0 ? cnFiles : globalFiles,
            global: globalFiles.length > 0 ? globalFiles : cnFiles,
          },
        });
        if (parsed.length >= 5) break;
      }
      history = parsed;
    }

    this.releases = {
      ...this.releases,
      version,
      publishedAt,
      releaseNotes,
      loading: false,
      artifacts: {
        cn: parseArtifactList(mirrorsObj, topArtifacts, 'cn', true),
        global: parseArtifactList(mirrorsObj, topArtifacts, 'global', true),
      },
      history,
    };
    this.renderTitlebar();
    if (this.tab === 'home' || this.tab === 'download') this.renderBody();
    if (this.changelogModalOpen) this.renderModal();
  }

  showToast(message: string, severity: ToastSeverity = 'info', ttlMs = 4200): void {
    this.probeToast = undefined;
    if (this.launchingAddress && severity !== 'info') {
      this.clearLaunchingState();
    }
    this.toastEl.replaceChildren();
    const msg = this.doc.createElement('span');
    msg.className = 'dm-ltoast-text';
    msg.textContent = message;
    const closeBtn = this.doc.createElement('button');
    closeBtn.type = 'button';
    closeBtn.className = 'dm-ltoast-close';
    closeBtn.title = this.t('winClose');
    closeBtn.setAttribute('aria-label', this.t('winClose'));
    closeBtn.textContent = '×';
    closeBtn.addEventListener('click', () => this.hideToast());
    this.toastEl.append(msg, closeBtn);
    this.toastEl.dataset.severity = severity;
    this.toastEl.classList.add('on');
    clearTimeout(this.toastTimer);
    this.toastTimer = undefined;
    if (ttlMs > 0) {
      this.toastTimer = setTimeout(() => this.hideToast(), ttlMs);
    }
  }

  hideToast(): void {
    clearTimeout(this.toastTimer);
    this.toastTimer = undefined;
    this.toastEl.classList.remove('on');
    this.probeToast = undefined;
    // Opacity alone leaves the old message and its close button accessible.
    this.toastEl.replaceChildren();
  }

  private serverSupportsPubkeyAuth(address: string, probe?: ServerProbeItem): boolean {
    if (this.adapter.mode === 'web') return false;
    const resolved = probe ?? (address ? this.getProbeFor(address) : undefined);
    const authCfg = resolved?.authConfig;
    if (authCfg) {
      const explicit = authCfg.pubkeyAuth ?? authCfg.pubkey_auth;
      if (typeof explicit === 'boolean') return explicit;
      return authCfg.mode === 'pubkey';
    }
    const base = normalizeHttpBase(address) || address.trim();
    if (base) {
      const dir = (this.state.directory?.servers ?? []).find(
        (s) => (normalizeHttpBase(s.address) || s.address) === base,
      );
      if (dir?.pubkeyAuth === true) return true;
    }
    return false;
  }

  private setAuthTarget(target: string): void {
    this.authModalAddress = target;
    this.authTargetDraft = null;
    this.authTab = null;
    this.authEmailMode = 'otp';
    this.authOtpCodeDraft = '';
    this.authFeedback = null;
    this.lastAuthSubmitKind = null;
    this.authEmailScope = null;
    this.hubBindFormOpen = false;
    this.hubBindCode = '';
    this.hubBindPassword = '';
    this.hubSetPasswordOpen = false;
    this.hubSetPasswordDraft = '';
  }

  private dispatchAuthSubmit(payload: Record<string, unknown>): void {
    this.lastAuthSubmitKind = typeof payload.kind === 'string' ? payload.kind : null;
    this.adapter.submitAuth(payload);
  }

  private formatAuthFeedbackMessage(msg: LauncherAuthFeedbackMsg): string {
    const raw = msg.message ?? '';
    if (!msg.isError) return raw;
    const trimmed = raw.trim();
    if (/\bpubkey_disabled\b/i.test(trimmed)) {
      return this.t('authPubkeyDisabled');
    }
    const looksNotFound = /\bnot_found\b|\bhttp\s*404\b|\b404\s+not\s+found\b/i.test(trimmed);
    if (looksNotFound) {
      const mentionsPubkey = /pubkey|\/auth\/pubkey/i.test(trimmed);
      const isPubkeyContext =
        this.lastAuthSubmitKind === 'pubkey' ||
        (this.lastAuthSubmitKind === null && this.authTab === 'keypair');
      if (mentionsPubkey || isPubkeyContext) {
        return this.t('authPubkeyDisabled');
      }
    }
    return raw;
  }

  applyPickedPath(msg: { target: string; path: string }): void {
    const picked = (msg.path ?? '').trim();
    if (!picked) return;
    if (msg.target === 'studio_workspace') {
      this.workspaceInput = picked;
      this.state.studio.workspace = picked;
      this.renderBody();
    } else if (msg.target === 'local_dir') {
      this.state.local.dir = picked;
      this.renderBody();
    }
  }

  applyAuthFeedback(msg: LauncherAuthFeedbackMsg): void {
    if (msg.openModal || msg.isError) {
      this.clearLaunchingState();
    }
    const formatted = this.formatAuthFeedbackMessage(msg);
    if ((msg.address ?? '').trim().toLowerCase() === 'byond://hub') {
      this.byondLoginBusy = false;
      if (msg.isError) {
        this.byondLoginError = formatted || this.t('hubAuthFailed');
        if (this.byondLoginModalOpen) this.renderModal();
        else if (formatted) this.showToast(formatted, 'error');
      } else {
        this.byondLoginError = null;
        if (this.byondLoginModalOpen) this.closeModals(false);
        if (formatted) this.showToast(formatted, 'success');
      }
      return;
    }
    if (msg.closeModal) {
      if (this.authModalAddress !== null) {
        this.closeModals(false);
      }
      this.authFeedback = null;
      if (formatted) {
        this.showToast(formatted, msg.isError ? 'error' : 'success');
      }
      return;
    }
    if (msg.openModal) {
      const target = normalizeHttpBase(msg.address ?? '') || (msg.address ?? '').trim();
      if (this.authModalAddress === null || (target && this.authModalAddress !== target)) {
        this.openAuthModal(target);
      }
    }
    this.authFeedback = { text: formatted, isError: !!msg.isError };
    if (typeof msg.cooldownSecs === 'number' && msg.cooldownSecs > 0) {
      this.authCooldownUntil = Date.now() + msg.cooldownSecs * 1000;
    }
    if (this.authModalAddress !== null) this.renderModal();
    else this.showToast(formatted, msg.isError ? 'error' : 'success');
  }

  openAuthModal(address: string): void {
    this.clearLaunchingState();
    const target = normalizeHttpBase(address) || address.trim();
    this.openMenu = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.confirmDiscardModal = null;
    this.byondLoginModalOpen = false;
    this.byondLoginBusy = false;
    this.byondLoginError = null;
    this.setAuthTarget(target);
    if (target && !this.getProbeFor(target)) {
      this.adapter.probeServer(target);
    }
    this.renderModal();
  }

  openDossierModal(address: string): void {
    const target = normalizeHttpBase(address) || address.trim();
    if (!target) return;
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.confirmDiscardModal = null;
    this.byondLoginModalOpen = false;
    this.byondLoginBusy = false;
    this.byondLoginError = null;
    this.dossierAddress = target;
    this.renderModal();
  }

  openAddStationModal(): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.changelogModalOpen = false;
    this.confirmDiscardModal = null;
    this.byondLoginModalOpen = false;
    this.byondLoginBusy = false;
    this.byondLoginError = null;
    this.addStationModalOpen = true;
    this.renderModal();
    const input = this.modalBackEl.querySelector<HTMLInputElement>('#dm-add-station-name');
    input?.focus();
  }

  openChangelogModal(): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.confirmDiscardModal = null;
    this.byondLoginModalOpen = false;
    this.byondLoginBusy = false;
    this.byondLoginError = null;
    this.changelogModalOpen = true;
    this.renderModal();
  }

  openByondLoginModal(): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.confirmDiscardModal = null;
    this.byondLoginModalOpen = true;
    this.byondLoginBusy = false;
    this.byondLoginError = null;
    this.renderModal();
    const input = this.modalBackEl.querySelector<HTMLInputElement>('#dm-byond-login-key');
    input?.focus();
  }

  openQuickConnect(): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.confirmDiscardModal = null;
    this.byondLoginModalOpen = false;
    this.byondLoginBusy = false;
    this.byondLoginError = null;
    this.quickOpen = true;
    this.quickQuery = '';
    this.renderModal();
    const input = this.modalBackEl.querySelector<HTMLInputElement>('#dm-quick-input');
    input?.focus();
  }

  openStudioModal(
    persona: StudioPersona,
    opts?: { initialUrl?: string; initialToken?: string; error?: string },
  ): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.confirmDiscardModal = null;
    this.byondLoginModalOpen = false;
    this.byondLoginBusy = false;
    this.byondLoginError = null;
    this.studioModalPersona = persona;
    this.studioModalUrl = (opts?.initialUrl || this.remoteStudioUrl || 'http://127.0.0.1:8394').trim();
    this.studioModalToken = opts?.initialToken ?? this.remoteStudioToken;
    this.studioModalBusy = false;
    this.studioModalError = opts?.error
      ? this.t('studioOptRemoteUnreachable')
          .replace('{url}', this.studioModalUrl)
          .replace('{err}', opts.error)
      : null;
    this.renderModal();
  }

  notifyStudioOpened(): void {
    this.showToast(this.t('studioOpened'), 'success');
  }

  closeModals(notifyHost = true): void {
    const wasAuthModal = this.authModalAddress !== null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.confirmDiscardModal = null;
    this.byondLoginModalOpen = false;
    this.byondLoginBusy = false;
    this.byondLoginError = null;
    this.studioModalBusy = false;
    this.studioModalError = null;
    this.hubBindFormOpen = false;
    this.hubBindCode = '';
    this.hubBindPassword = '';
    this.hubSetPasswordOpen = false;
    this.hubSetPasswordDraft = '';
    this.lastAuthSubmitKind = null;
    this.modalBackEl.classList.remove('open');
    this.modalBackEl.setAttribute('aria-hidden', 'true');
    this.modalBackEl.replaceChildren();
    this.refreshQuickList = undefined;
    this.authViewSnapshot = '';
    if (wasAuthModal && notifyHost) {
      this.adapter.closeAuthModal?.();
    }
    const target = this.modalReturnFocus;
    this.modalReturnFocus = null;
    if (target?.isConnected) target.focus({ preventScroll: true });
    else if (target?.id) this.doc.getElementById(target.id)?.focus({ preventScroll: true });
  }

  private hasSessionFor(address: string): boolean {
    const sessions = this.state.sessions ?? {};
    const base = normalizeHttpBase(address);
    if (base && (sessions[base] || sessions[`${base}/`])) return true;
    if (address && sessions[address]) return true;
    if (!base) return false;
    for (const [k, v] of Object.entries(sessions)) {
      if (v && normalizeHttpBase(k) === base) return true;
    }
    return false;
  }

  private hasAnySession(): boolean {
    return Object.values(this.state.sessions ?? {}).some(Boolean);
  }

  private clearLocalSession(address: string): void {
    this.stationCache = undefined;
    const sessions = this.state.sessions ?? {};
    if (!address) {
      this.state.sessions = {};
      return;
    }
    const base = normalizeHttpBase(address);
    const next: Record<string, boolean> = {};
    for (const [k, v] of Object.entries(sessions)) {
      if (!v) continue;
      if (k === address || (base && (k === base || k === `${base}/` || normalizeHttpBase(k) === base))) continue;
      next[k] = v;
    }
    this.state.sessions = next;
  }

  private getProbeFor(address: string): ServerProbeItem | undefined {
    const probes = this.state.probes ?? {};
    const base = normalizeHttpBase(address);
    if (base && probes[base]) return probes[base];
    if (base && probes[`${base}/`]) return probes[`${base}/`];
    if (address && probes[address]) return probes[address];
    if (!base) return undefined;
    for (const [k, v] of Object.entries(probes)) {
      if (normalizeHttpBase(k) === base) return v;
    }
    return undefined;
  }

  private closedEndpoint(address: string): string | undefined {
    if (!address) return;
    const base = normalizeHttpBase(address);
    if (!base) return;
    const station = this.buildUnifiedStations().find(st => st.httpBase === base);
    if (station) return station.closedEndpoint;
    return admissionClosed(this.getProbeFor(address)) ? address : undefined;
  }

  private normalizeLaunchKey(address: string): string {
    return normalizeHttpBase(address) || address.trim();
  }

  private isAddressLaunching(address: string): boolean {
    if (!this.launchingAddress) return false;
    const key = this.normalizeLaunchKey(address);
    return !!key && key === this.launchingAddress;
  }

  private beginLaunchingState(address: string): void {
    if (this.adapter.mode !== 'native') return;
    const key = this.normalizeLaunchKey(address);
    if (!key) return;
    this.launchingAddress = key;
    clearTimeout(this.launchingResetTimer);
    this.launchingResetTimer = setTimeout(() => {
      if (!this.disposed) this.clearLaunchingState();
    }, 8000);
    this.syncLaunchingButtons();
  }

  private clearLaunchingState(): void {
    clearTimeout(this.launchingResetTimer);
    this.launchingResetTimer = undefined;
    if (this.launchingAddress === null) return;
    this.launchingAddress = null;
    this.syncLaunchingButtons();
  }

  private syncLaunchingButtons(): void {
    if (this.adapter.mode !== 'native') return;
    const heroBtn = this.bodyEl.querySelector<HTMLButtonElement>('#dm-hero-play');
    if (heroBtn && heroBtn.dataset.stationAddress && heroBtn.dataset.closedEndpoint !== 'true') {
      const launching = this.isAddressLaunching(heroBtn.dataset.stationAddress);
      const txtEl = heroBtn.querySelector<HTMLElement>('.dm-hero-play-label');
      if (txtEl) {
        txtEl.textContent = launching ? this.t('launching') : this.t('playStation');
      }
      heroBtn.classList.toggle('is-launching', launching);
      heroBtn.dataset.launching = launching ? 'true' : 'false';
      if (launching) heroBtn.setAttribute('aria-busy', 'true');
      else heroBtn.removeAttribute('aria-busy');
    }
    const cardBtns = this.bodyEl.querySelectorAll<HTMLButtonElement>('[data-station-action="play-native"]');
    for (const btn of cardBtns) {
      const addr = btn.dataset.stationAddress;
      if (!addr || btn.dataset.closedEndpoint === 'true') continue;
      const launching = this.isAddressLaunching(addr);
      btn.textContent = this.t(launching ? 'launching' : 'play');
      btn.classList.toggle('is-launching', launching);
      btn.dataset.launching = launching ? 'true' : 'false';
      if (launching) btn.setAttribute('aria-busy', 'true');
      else btn.removeAttribute('aria-busy');
    }
  }

  // Recheck current state even for a focused palette item held across host updates.
  // A refresh must never queue a login, even if the next probe says the server opened.
  private launchOrRefresh(opts: Parameters<LauncherHostAdapter['launchGame']>[0], refresh?: string): void {
    // During IME composition the visible cards can still belong to the previous directory.
    // Leave direct address entry alone and require a new click for a changed station.
    if (this.pendingBodyRender && opts.title !== undefined) {
      const base = normalizeHttpBase(opts.address) || opts.address;
      const current = this.buildUnifiedStations().find(st => st.httpBase === base);
      if (!current || (opts.webUrl !== undefined && current.webUrl !== opts.webUrl)) {
        this.renderBody();
        return;
      }
    }
    const endpoint = refresh || this.closedEndpoint(opts.address);
    if (endpoint) {
      this.showToast(this.t('admissionClosed') + ' · ' + this.t('probing'));
      this.probeToast = { endpoint, previous: this.getProbeFor(endpoint) };
      this.adapter.probeServer(endpoint);
      return;
    }
    this.beginLaunchingState(opts.address);
    this.adapter.launchGame(opts);
  }

  private isHomeTab(): boolean {
    if (this.embeddedStudio || this.tab === 'replays') return false;
    return this.adapter.mode === 'web'
      ? (this.tab !== 'download' && this.tab !== 'features')
      : this.tab === 'home';
  }

  private hasOpenModal(): boolean {
    return (
      this.authModalAddress !== null ||
      this.quickOpen ||
      this.studioModalPersona !== null ||
      this.dossierAddress !== null ||
      this.addStationModalOpen ||
      this.changelogModalOpen ||
      this.confirmDiscardModal !== null
    );
  }

  private isAdultBlocked(): boolean {
    if (this.state.adultServersBlocked === true) return true;
    return this.adapter.mode === 'web' && !this.hasAppliedLauncherState;
  }

  private isMirrorLocked(): boolean {
    if (this.state.directoryMirrorLocked === true) return true;
    return this.adapter.mode === 'web' && !this.hasAppliedLauncherState;
  }

  private getHeroEligibleStations(stations: readonly UnifiedStation[]): UnifiedStation[] {
    return stations.filter((s) => !s.isByondHub && !s.isAdult);
  }

  private getSelectableHeroStations(stations: readonly UnifiedStation[]): UnifiedStation[] {
    const allowAdult = !this.isAdultBlocked() && this.showAdult;
    return stations.filter((s) => {
      if (s.isByondHub && this.sitesFilter !== 'byond' && !(this.sitesFilter === 'saved' && s.isFavorite)) {
        return false;
      }
      if (s.isAdult && !allowAdult && !(this.sitesFilter === 'saved' && s.isFavorite)) {
        return false;
      }
      return true;
    });
  }

  private getHeroRotationStations(stations: UnifiedStation[]): UnifiedStation[] {
    const eligible = this.getHeroEligibleStations(stations);
    if (eligible.length <= 1) return eligible;
    const online = eligible.filter((s) => s.online === true);
    if (online.length >= 2) return online;
    return eligible;
  }

  private syncHeroRotation(shouldRun: boolean): void {
    if (this.disposed || !shouldRun || !this.isHomeTab() || this.heroRotateIntervalMs <= 0) {
      this.stopHeroRotation();
      return;
    }
    if (this.heroRotateTimer !== null) return;
    this.heroRotateTimer = setInterval(() => this.onHeroRotateTick(), this.heroRotateIntervalMs);
  }

  private stopHeroRotation(): void {
    if (this.heroRotateTimer !== null) {
      clearInterval(this.heroRotateTimer);
      this.heroRotateTimer = null;
    }
  }

  private stopHeroBannerInterval(): void {
    if (this.heroBannerTimer !== null) {
      clearInterval(this.heroBannerTimer);
      this.heroBannerTimer = null;
    }
  }

  private syncHeroBannerRotation(shouldRun: boolean): void {
    if (
      this.disposed ||
      !shouldRun ||
      !this.isHomeTab() ||
      this.heroBannerRotateIntervalMs <= 0 ||
      this.reducedMotion
    ) {
      this.stopHeroBannerInterval();
      return;
    }
    if (this.heroBannerTimer !== null) return;
    this.heroBannerTimer = setInterval(() => this.onHeroBannerRotateTick(), this.heroBannerRotateIntervalMs);
  }

  private stopHeroBannerRotation(): void {
    this.stopHeroBannerInterval();
    if (this.heroBannerTransitionTimer !== null) {
      clearTimeout(this.heroBannerTransitionTimer);
      this.heroBannerTransitionTimer = null;
    }
    this.heroBannerFadeGen += 1;
  }

  private resetHeroBannerRotationTimer(): void {
    this.stopHeroBannerInterval();
    const usableCount = this.heroBannerUrls.filter((u) => !this.heroBannerFailed.has(u)).length;
    this.syncHeroBannerRotation(usableCount > 1);
  }

  private findNextUsableHeroBannerIndex(startIdx: number): number {
    const total = this.heroBannerUrls.length;
    if (total === 0) return -1;
    const base = ((startIdx % total) + total) % total;
    for (let offset = 0; offset < total; offset++) {
      const idx = (base + offset) % total;
      if (!this.heroBannerFailed.has(this.heroBannerUrls[idx])) {
        return idx;
      }
    }
    return -1;
  }

  private syncHeroBannerDots(): void {
    const dotsEl = this.heroBannerDotsEl;
    if (!dotsEl) return;
    const usableCount = this.heroBannerUrls.filter((u) => !this.heroBannerFailed.has(u)).length;
    dotsEl.hidden = usableCount <= 1;
    const buttons = dotsEl.querySelectorAll<HTMLButtonElement>('.dm-hero-banner-dot');
    buttons.forEach((btn) => {
      const idx = Number(btn.dataset.bannerIndex ?? '-1');
      const failed = idx >= 0 && idx < this.heroBannerUrls.length && this.heroBannerFailed.has(this.heroBannerUrls[idx]);
      btn.hidden = failed;
      const active = idx === this.heroBannerIndex && !failed;
      btn.classList.toggle('active', active);
      if (active) btn.setAttribute('aria-current', 'true');
      else btn.removeAttribute('aria-current');
    });
  }

  private syncHeroImageFit(img: HTMLImageElement | null, isDefault = false): 'contain' | 'cover' {
    const media = this.heroBannerMediaEl;
    if (!img || !media) return 'cover';
    const rect = typeof media.getBoundingClientRect === 'function'
      ? media.getBoundingClientRect()
      : { width: 0, height: 0 };
    const fit = resolveHeroImageFit({
      naturalWidth: img.naturalWidth || 0,
      naturalHeight: img.naturalHeight || 0,
      boxWidth: rect.width || 0,
      boxHeight: rect.height || 0,
      isDefaultArt: isDefault,
    });
    img.dataset.fit = fit;
    return fit;
  }

  private syncActiveHeroFit(): void {
    const media = this.heroBannerMediaEl;
    const artImg = this.heroBannerImgEl;
    const overlayImg = this.heroBannerOverlayEl;
    if (!media || !artImg) return;
    const baseFit = this.syncHeroImageFit(artImg, this.heroBannerIsDefault);
    if (overlayImg && overlayImg.classList.contains('is-visible')) {
      const overlayFit = this.syncHeroImageFit(overlayImg, false);
      media.dataset.fit = overlayFit;
    } else {
      media.dataset.fit = baseFit;
    }
  }

  private applyHeroBannerFallback(artImg: HTMLImageElement): void {
    const defaultArt = defaultHeroStationArtUrl(this.adapter.mode);
    this.stopHeroBannerRotation();
    this.heroBannerOverlayEl?.classList.remove('is-visible');
    artImg.classList.remove('is-fading-out');
    artImg.dataset.fallbackApplied = 'true';
    this.heroBannerIsDefault = true;
    artImg.src = defaultArt;
    this.root.style.setProperty('--hero-art', `url(${JSON.stringify(artImg.src)})`);
    this.syncActiveHeroFit();
    this.syncHeroBannerDots();
  }

  private transitionHeroBanner(targetIdx: number, immediate: boolean): void {
    const artImg = this.heroBannerImgEl;
    if (!artImg || this.disposed) return;
    const resolvedIdx = this.findNextUsableHeroBannerIndex(targetIdx);
    if (resolvedIdx < 0) {
      this.applyHeroBannerFallback(artImg);
      return;
    }
    const defaultArt = defaultHeroStationArtUrl(this.adapter.mode);
    const nextUrl = this.heroBannerUrls[resolvedIdx];
    const nextIsDefault = nextUrl === defaultArt;
    this.heroBannerIndex = resolvedIdx;
    this.syncHeroBannerDots();

    const overlayImg = this.heroBannerOverlayEl;
    if (immediate || this.reducedMotion || !overlayImg) {
      this.heroBannerFadeGen += 1;
      if (this.heroBannerTransitionTimer !== null) {
        clearTimeout(this.heroBannerTransitionTimer);
        this.heroBannerTransitionTimer = null;
      }
      overlayImg?.classList.remove('is-visible');
      artImg.classList.remove('is-fading-out');
      this.heroBannerIsDefault = nextIsDefault;
      artImg.src = nextUrl;
      this.root.style.setProperty('--hero-art', `url(${JSON.stringify(artImg.src)})`);
      this.syncActiveHeroFit();
      return;
    }

    const gen = ++this.heroBannerFadeGen;
    if (this.heroBannerTransitionTimer !== null) {
      clearTimeout(this.heroBannerTransitionTimer);
      this.heroBannerTransitionTimer = null;
    }
    overlayImg.classList.remove('is-visible');
    artImg.classList.remove('is-fading-out');

    let committed = false;
    const commitFade = (): void => {
      if (committed || gen !== this.heroBannerFadeGen || this.disposed) return;
      committed = true;
      const nextFit = this.syncHeroImageFit(overlayImg, nextIsDefault);
      const artRatio = artImg.naturalWidth > 0 && artImg.naturalHeight > 0
        ? artImg.naturalWidth / artImg.naturalHeight
        : 0;
      const nextRatio = overlayImg.naturalWidth > 0 && overlayImg.naturalHeight > 0
        ? overlayImg.naturalWidth / overlayImg.naturalHeight
        : 0;
      const geometryDiffers = artImg.dataset.fit !== nextFit || (artRatio > 0 && nextRatio > 0 && Math.abs(artRatio - nextRatio) > 0.05);
      if (geometryDiffers) {
        artImg.classList.add('is-fading-out');
      }
      if (this.heroBannerMediaEl) {
        this.heroBannerMediaEl.dataset.fit = nextFit;
      }
      overlayImg.classList.add('is-visible');
      this.root.style.setProperty('--hero-art', `url(${JSON.stringify(overlayImg.src)})`);
      this.heroBannerTransitionTimer = setTimeout(() => {
        if (gen !== this.heroBannerFadeGen || this.disposed) return;
        this.heroBannerTransitionTimer = null;
        this.heroBannerIsDefault = nextIsDefault;
        artImg.src = nextUrl;
        artImg.dataset.fit = nextFit;
        artImg.classList.remove('is-fading-out');
        overlayImg.classList.remove('is-visible');
        this.syncActiveHeroFit();
      }, 760);
    };

    const onError = (): void => {
      if (gen !== this.heroBannerFadeGen || this.disposed) return;
      this.heroBannerFailed.add(nextUrl);
      this.syncHeroBannerDots();
      const nextFallback = this.findNextUsableHeroBannerIndex((resolvedIdx + 1) % this.heroBannerUrls.length);
      if (nextFallback < 0) {
        this.applyHeroBannerFallback(artImg);
        return;
      }
      const usableCount = this.heroBannerUrls.filter((u) => !this.heroBannerFailed.has(u)).length;
      if (usableCount <= 1) this.stopHeroBannerRotation();
      this.transitionHeroBanner(nextFallback, false);
    };

    overlayImg.addEventListener('load', commitFade, { once: true });
    overlayImg.addEventListener('error', onError, { once: true });
    overlayImg.src = nextUrl;
    if (overlayImg.complete && overlayImg.naturalWidth > 0) {
      commitFade();
    }
  }

  private onHeroBannerRotateTick(): void {
    if (this.disposed) {
      this.stopHeroBannerRotation();
      return;
    }
    if (
      !this.isHomeTab() ||
      this.heroRotationPaused ||
      !this.windowFocused ||
      this.hasOpenModal() ||
      this.doc.hidden ||
      (this.adapter.mode === 'native' && this.doc.body.dataset.nativeMode !== 'launcher') ||
      this.addingStation ||
      this.reducedMotion
    ) {
      return;
    }
    const usableCount = this.heroBannerUrls.filter((u) => !this.heroBannerFailed.has(u)).length;
    if (usableCount <= 1) {
      this.stopHeroBannerRotation();
      return;
    }
    this.transitionHeroBanner((this.heroBannerIndex + 1) % this.heroBannerUrls.length, false);
  }

  private resetHeroRotationTimer(): void {
    this.stopHeroRotation();
    const rotationList = this.getHeroRotationStations(this.buildUnifiedStations());
    this.syncHeroRotation(rotationList.length > 1);
  }

  private onHeroRotateTick(): void {
    if (this.disposed) {
      this.stopHeroRotation();
      return;
    }
    if (
      !this.isHomeTab() ||
      this.heroRotationPaused ||
      !this.windowFocused ||
      this.heroUserPinned ||
      this.hasOpenModal() ||
      this.doc.hidden ||
      (this.adapter.mode === 'native' && this.doc.body.dataset.nativeMode !== 'launcher') ||
      this.addingStation
    ) {
      return;
    }
    const activeEl = this.doc.activeElement;
    if (activeEl && this.bodyEl.contains(activeEl) && activeEl.matches('input, textarea, select, :focus-visible')) {
      return;
    }
    const stations = this.buildUnifiedStations();
    const rotationList = this.getHeroRotationStations(stations);
    if (rotationList.length <= 1) {
      this.stopHeroRotation();
      return;
    }
    const curIdx = rotationList.findIndex(
      (s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress,
    );
    const next = rotationList[(curIdx + 1 + rotationList.length) % rotationList.length];
    if (!next) return;
    this.selectedAddress = next.httpBase || next.address;
    this.renderBody();
  }

  private stepHeroStation(delta: number): void {
    const stations = this.buildUnifiedStations();
    const rotationList = this.getHeroRotationStations(stations);
    if (rotationList.length <= 1) return;
    const curIdx = rotationList.findIndex(
      (s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress,
    );
    const nextIdx = curIdx < 0
      ? (delta < 0 ? rotationList.length - 1 : 0)
      : (curIdx + delta + rotationList.length) % rotationList.length;
    const next = rotationList[nextIdx];
    if (!next) return;
    this.selectedAddress = next.httpBase || next.address;
    this.resetHeroRotationTimer();
    this.renderBody();
  }

  private selectHeroRotationIndex(index: number): void {
    const stations = this.buildUnifiedStations();
    const rotationList = this.getHeroRotationStations(stations);
    const target = rotationList[index];
    if (!target) return;
    this.selectedAddress = target.httpBase || target.address;
    this.resetHeroRotationTimer();
    this.renderBody();
  }

  private buildUnifiedStations(): UnifiedStation[] {
    return this.stationCache ??= buildStations(this.state);
  }

  private render(hostUpdate = false): void {
    this.renderTitlebar();
    this.renderUpdateBanner();
    this.renderBody();
    if (this.hasOpenModal()) {
      // Probe broadcasts must not replace an unrelated form or a composing input.
      if (hostUpdate && (this.addStationModalOpen || this.studioModalPersona || this.changelogModalOpen || this.confirmDiscardModal)) return;
      if (hostUpdate && this.quickOpen) {
        if (!this.modalBackEl.querySelector('.dm-palette-list :focus')) this.refreshQuickList?.();
        return;
      }
      if (hostUpdate && this.authModalAddress !== null &&
          this.authViewSnapshot === this.authViewKey(this.authModalAddress)) return;
      this.renderModal();
    }
  }

  private renderUpdateBanner(): void {
    const u = this.updaterState;
    const status: UpdaterStatus | null = u?.status ?? null;
    const active = status === 'available' || status === 'downloading' || status === 'verifying' || status === 'installing';
    if (!u || !active || (status === 'available' && this.updaterBannerDismissed)) {
      this.updaterBannerEl.hidden = true;
      this.updaterBannerEl.replaceChildren();
      return;
    }

    this.updaterBannerEl.hidden = false;
    this.updaterBannerEl.dataset.updaterStatus = status;
    this.updaterBannerEl.replaceChildren();

    const fmtVer = (v: string | null | undefined) => (v ? (v.startsWith('v') ? v : `v${v}`) : '');
    const cur = fmtVer(u.currentVersion);
    const lat = fmtVer(u.latestVersion);
    const verPair = cur && lat ? `${cur} → ${lat}` : (lat || cur);

    const main = this.doc.createElement('div');
    main.className = 'dm-update-banner-main';

    const iconWrap = this.doc.createElement('span');
    iconWrap.className = 'dm-update-banner-icon';
    this.setIcon(iconWrap, ICONS.download);

    const copy = this.doc.createElement('div');
    copy.className = 'dm-update-banner-copy';

    const textRow = this.doc.createElement('div');
    textRow.className = 'dm-update-banner-text';
    const titleSpan = this.doc.createElement('span');
    const metaSpan = this.doc.createElement('span');
    metaSpan.className = 'dm-update-banner-meta';

    const { isDelta, fullTotalBytes } = this.updaterDeltaMeta;

    if (status === 'available') {
      titleSpan.textContent = verPair
        ? `${this.t('updateBannerAvailable')} ${verPair}`
        : this.t('updateBannerAvailable');
      const sz = formatByteSize(u.totalBytes);
      const fullSz = formatByteSize(fullTotalBytes);
      if (isDelta && sz) {
        const deltaSummary = fullSz
          ? `${this.t('updateDeltaTag')} ${sz} (${this.t('updateFullSizeLabel')} ${fullSz})`
          : `${this.t('updateDeltaTag')} ${sz}`;
        metaSpan.textContent = deltaSummary;
      } else {
        const parts = [u.assetName || '', sz].filter(Boolean);
        if (parts.length > 0) metaSpan.textContent = parts.join(' · ');
      }
    } else if (status === 'downloading') {
      const pct = typeof u.progressPct === 'number' ? Math.round(Math.max(0, Math.min(100, u.progressPct))) : null;
      const dlTitle = isDelta ? this.t('updateBannerDownloadingDelta') : this.t('updateBannerDownloading');
      titleSpan.textContent = `${dlTitle}${lat ? ` ${lat}` : ''}`;
      const dl = formatByteSize(u.downloadedBytes);
      const tot = formatByteSize(u.totalBytes);
      const bits = [pct !== null ? `${pct}%` : '', dl && tot ? `${dl} / ${tot}` : tot].filter(Boolean);
      metaSpan.textContent = bits.join(' · ');
    } else if (status === 'verifying') {
      titleSpan.textContent = isDelta ? this.t('updateBannerPatching') : this.t('updateBannerVerifying');
      if (u.assetName) metaSpan.textContent = u.assetName;
    } else {
      titleSpan.textContent = isDelta ? this.t('updateBannerReplacing') : this.t('updateBannerInstalling');
      if (lat) metaSpan.textContent = lat;
    }

    textRow.append(titleSpan);
    if (metaSpan.textContent) textRow.append(metaSpan);
    copy.append(textRow);

    if (status === 'downloading' || status === 'verifying' || status === 'installing') {
      const bar = this.doc.createElement('div');
      bar.className = 'dm-update-progress';
      const fill = this.doc.createElement('div');
      fill.className = 'dm-update-progress-fill';
      if (status === 'downloading' && typeof u.progressPct === 'number') {
        fill.style.width = `${Math.max(0, Math.min(100, u.progressPct))}%`;
      } else {
        fill.classList.add('indeterminate');
      }
      bar.append(fill);
      copy.append(bar);
    }

    main.append(iconWrap, copy);

    const actions = this.doc.createElement('div');
    actions.className = 'dm-update-banner-actions';

    if (status === 'available') {
      const detailsBtn = this.doc.createElement('button');
      detailsBtn.id = 'dm-update-details-btn';
      detailsBtn.type = 'button';
      detailsBtn.className = 'dm-btn dm-btn-sm';
      detailsBtn.textContent = this.t('updateDetailsBtn');
      detailsBtn.addEventListener('click', () => {
        if (u.releaseNotes && u.releaseNotes.trim()) {
          this.openChangelogModal();
        } else if (this.options.onOpenSettings) {
          this.options.onOpenSettings('update');
        } else {
          this.settingsOverlay?.open('update');
        }
      });

      const installBtn = this.doc.createElement('button');
      installBtn.id = 'dm-update-install-btn';
      installBtn.type = 'button';
      installBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      installBtn.textContent = this.t('updateNowBtn');
      installBtn.addEventListener('click', () => {
        this.adapter.installUpdate?.();
      });

      const dismissBtn = this.doc.createElement('button');
      dismissBtn.id = 'dm-update-dismiss-btn';
      dismissBtn.type = 'button';
      dismissBtn.className = 'icon-btn';
      dismissBtn.title = this.t('updateDismissTip');
      dismissBtn.setAttribute('aria-label', this.t('updateDismissTip'));
      this.setIcon(dismissBtn, ICONS.close);
      dismissBtn.addEventListener('click', () => {
        this.updaterBannerDismissed = true;
        this.renderUpdateBanner();
      });

      actions.append(detailsBtn, installBtn, dismissBtn);
    } else {
      const pill = this.doc.createElement('span');
      pill.className = 'dm-pill accent mono';
      pill.textContent = status === 'downloading' && typeof u.progressPct === 'number'
        ? `${Math.round(Math.max(0, Math.min(100, u.progressPct)))}%`
        : status === 'verifying'
          ? 'SHA-256'
          : '…';
      actions.append(pill);
    }

    this.updaterBannerEl.append(main, actions);
  }

  private setIcon(el: HTMLElement, svg: string): void {
    el.innerHTML = svg;
  }

  private closeMenu(restore: boolean): void {
    const current = this.openMenu;
    if (!current) return;
    this.openMenu = null;
    // Removing only the popup keeps the actual pointer-down target alive.
    this.barEl.querySelector('[role=menu]')?.remove();
    const trigger = this.doc.getElementById('dm-lbar-' + current);
    trigger?.setAttribute('aria-expanded', 'false');
    this.titlebarSnapshot = '';
    if (restore) trigger?.focus();
  }

  private focusMenuItem(position: 'first' | 'last' | 'current' = 'current'): void {
    const items = this.barEl.querySelectorAll<HTMLElement>('[role=menuitemradio]');
    const target = position === 'current' ? this.barEl.querySelector<HTMLElement>('[aria-checked=true]')
      : items[position === 'last' ? items.length - 1 : 0];
    target?.focus();
  }

  private renderTitlebar(): void {
    const snapshot = JSON.stringify([this.state.presetBrand?.name, this.state.version, this.releases.version,
      this.locale, this.themeMode, resolveEffectiveTheme(this.themeMode, this.win), this.tab, this.openMenu,
      this.windowMaximized, this.hasAnySession(), this.state.hubAccount, this.state.ssoDomains, this.playerName]);
    if (snapshot === this.titlebarSnapshot) return;
    this.titlebarSnapshot = snapshot;
    const priorFocus = this.barEl.contains(this.doc.activeElement) ? this.doc.activeElement?.id : null;
    this.barEl.replaceChildren();

    const brand = this.doc.createElement('div');
    brand.className = 'dm-lbar-brand';
    const logoWrap = this.doc.createElement('span');
    this.setIcon(logoWrap, ICONS.orbit);
    const brandName = this.doc.createElement('span');
    brandName.textContent = this.state.presetBrand?.name || 'DMRun';
    brandName.title = brandName.textContent;
    brand.append(logoWrap, brandName);
    const displayVersion = this.state.version
      || (this.adapter.mode === 'web' && this.releases.version && this.releases.version !== 'latest' ? this.releases.version : '');
    if (displayVersion) {
      const ver = this.doc.createElement('button');
      ver.id = 'dm-lbar-changelog';
      ver.type = 'button';
      ver.className = 'dm-lbar-ver';
      ver.textContent = displayVersion.startsWith('v') ? displayVersion : `v${displayVersion}`;
      ver.title = this.t('changelogTitle');
      ver.setAttribute('aria-label', this.t('changelogTitle'));
      ver.addEventListener('click', () => this.openChangelogModal());
      brand.append(ver);
    }

    const nav = this.doc.createElement('nav');
    nav.className = 'dm-lbar-nav';
    nav.setAttribute('role', 'tablist');
    const tabs: Array<{ id: LauncherTab; label: CopyKey; icon: string }> = this.adapter.mode === 'web'
      ? [
          { id: 'home', label: 'webTabDirectory', icon: ICONS.sites },
          { id: 'download', label: 'webTabDownload', icon: ICONS.download },
          { id: 'features', label: 'webTabFeatures', icon: ICONS.studio },
        ]
      : [
          { id: 'home', label: 'webTabDirectory', icon: ICONS.sites },
          { id: 'studio', label: 'tabStudio', icon: ICONS.studio },
        ];
    tabs.push({id:'replays',label:'tabReplays',icon:ICONS.play});
    for (const item of tabs) {
      const btn = this.doc.createElement('button');
      btn.type = 'button';
      btn.className = 'dm-nav-tab';
      btn.dataset.launcherTab = item.id;
      btn.setAttribute('role', 'tab');
      btn.id = 'dm-tab-' + item.id;
      btn.tabIndex = this.tab === item.id ? 0 : -1;
      btn.setAttribute('aria-selected', String(this.tab === item.id));
      const ico = this.doc.createElement('span');
      ico.style.display = 'inline-flex';
      this.setIcon(ico, item.icon);
      const txt = this.doc.createElement('span');
      txt.textContent = this.t(item.label);
      btn.append(ico, txt);
      btn.addEventListener('click', () => this.selectTab(item.id));
      nav.append(btn);
    }

    const drag = this.doc.createElement('div');
    drag.className = 'dm-lbar-drag';
    drag.dataset.dragRegion = 'true';
    if (this.adapter.mode === 'native') {
      this.cancelPendingWindowDrag?.();
      const bindDragTarget = (el: HTMLElement) => {
        el.addEventListener('mousedown', (e) => {
          if (e.button !== 0 || this.windowFullscreen || this.windowMaximized || !this.windowFrameless) return;
          if ((e.target as Element | null)?.closest('button, input, select, a')) return;
          this.cancelPendingWindowDrag?.();
          const startX = e.clientX;
          const startY = e.clientY;
          const onMove = (mv: MouseEvent) => {
            if ((mv.buttons & 1) === 0 || this.windowFullscreen || this.windowMaximized || !this.windowFrameless) {
              cleanup();
              return;
            }
            if (Math.hypot(mv.clientX - startX, mv.clientY - startY) < 4) return;
            cleanup();
            this.adapter.windowDrag?.();
          };
          const cleanup = () => {
            this.win.removeEventListener('mousemove', onMove);
            this.win.removeEventListener('mouseup', cleanup);
            this.win.removeEventListener('blur', cleanup);
            if (this.cancelPendingWindowDrag === cleanup) this.cancelPendingWindowDrag = null;
          };
          this.cancelPendingWindowDrag = cleanup;
          this.win.addEventListener('mousemove', onMove);
          this.win.addEventListener('mouseup', cleanup);
          this.win.addEventListener('blur', cleanup);
        });
        el.addEventListener('dblclick', (e) => {
          if ((e.target as Element | null)?.closest('button, input, select, a')) return;
          this.cancelPendingWindowDrag?.();
          this.adapter.windowToggleMaximize?.();
        });
      };
      bindDragTarget(drag);
      bindDragTarget(brand);
    }

    const actions = this.doc.createElement('div');
    actions.className = 'dm-lbar-actions';

    const mkIconBtn = (id: string, tip: string, svg: string, onClick: () => void): HTMLButtonElement => {
      const b = this.doc.createElement('button');
      b.id = id;
      b.type = 'button';
      b.className = 'icon-btn';
      b.title = tip;
      b.setAttribute('aria-label', tip);
      this.setIcon(b, svg);
      b.addEventListener('click', onClick);
      return b;
    };

    const searchBtn = mkIconBtn('dm-lbar-search', this.t('searchTip'), ICONS.search, () => this.openQuickConnect());
    const anySession = this.hasAnySession();
    const hubAccount = this.state.hubAccount ?? null;
    const ssoDomains = this.state.ssoDomains ?? [];
    const anySignedIn = anySession || Boolean(hubAccount) || ssoDomains.length > 0;
    const ssoDomainName = !hubAccount && ssoDomains.length > 0
      ? (ssoDomains[0].key || ssoDomains[0].ckey || '')
      : '';
    const sessionPlayerName = anySignedIn && !hubAccount
      ? (ssoDomainName || (this.playerName && !/^spaceman$/i.test(this.playerName) ? this.playerName : this.t('signedIn')))
      : '';
    const openAccount = () => {
      this.openAuthModal('');
    };
    const accountLabel = hubAccount
      ? (hubAccount.byondVerified
          ? (hubAccount.byondDisplayKey || hubAccount.key)
          : (hubAccount.key.endsWith('@dmrun') ? hubAccount.key : `${hubAccount.key}@dmrun`))
      : (sessionPlayerName || this.t('accountPillLabel'));
    const accountBtn = this.doc.createElement('button');
    accountBtn.id = 'dm-lbar-account';
    accountBtn.type = 'button';
    accountBtn.className = 'dm-btn dm-btn-sm dm-lbar-account dm-lbar-account-pill';
    accountBtn.title = anySignedIn ? `${this.t('accountTip')} · ${accountLabel}` : this.t('accountTip');
    accountBtn.setAttribute('aria-label', accountBtn.title);
    const ico = this.doc.createElement('span');
    ico.style.display = 'inline-flex';
    this.setIcon(ico, ICONS.account);
    const txt = this.doc.createElement('span');
    txt.className = 'dm-lbar-account-label';
    txt.textContent = accountLabel;
    accountBtn.append(ico, txt);
    accountBtn.addEventListener('click', openAccount);
    accountBtn.dataset.signedIn = String(anySignedIn);

    // 7-language picker button with canonical 文/A icon + dropdown popover
    const localeWrap = this.doc.createElement('div');
    localeWrap.className = 'dm-lbar-menu-wrap';

    const localeBtn = this.doc.createElement('button');
    localeBtn.id = 'dm-lbar-locale';
    localeBtn.type = 'button';
    localeBtn.className = 'icon-btn dm-lbar-locale';
    localeBtn.title = this.t('localeTip');
    localeBtn.setAttribute('aria-label', this.t('localeTip'));
    localeBtn.setAttribute('aria-haspopup', 'menu');
    localeBtn.setAttribute('aria-expanded', String(this.openMenu === 'locale'));
    localeBtn.dataset.locale = this.locale;
    this.setIcon(localeBtn, TRANSLATE_ICON_SVG);
    localeBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      this.openMenu = this.openMenu === 'locale' ? null : 'locale';
      this.renderTitlebar();
    });
    localeWrap.append(localeBtn);

    if (this.openMenu === 'locale') {
      const menu = this.doc.createElement('div');
      menu.id = 'dm-locale-menu';
      menu.className = 'dm-lbar-popover';
      menu.setAttribute('role', 'menu');
      menu.setAttribute('aria-label', this.t('localeTip'));
      for (const opt of SUPPORTED_LOCALES) {
        const active = opt.code === this.locale;
        const item = this.doc.createElement('button');
        item.type = 'button';
        item.className = 'dm-popover-item';
        item.setAttribute('role', 'menuitemradio');
        item.setAttribute('aria-checked', String(active));
        item.dataset.localeOption = opt.code;
        const lbl = this.doc.createElement('span');
        lbl.textContent = opt.nativeName;
        item.append(lbl);
        if (active) {
          const chk = this.doc.createElement('span');
          chk.className = 'dm-popover-check';
          this.setIcon(chk, ICONS.check);
          item.append(chk);
        }
        item.addEventListener('click', (e) => {
          e.stopPropagation();
          this.openMenu = null;
          this.setLocale(opt.code);
          this.adapter.updateSettings?.({ locale: opt.code });
          this.options.onLocaleChange?.(opt.code);
          this.renderTitlebar();
          this.doc.getElementById('dm-lbar-locale')?.focus();
        });
        menu.append(item);
      }
      localeWrap.append(menu);
    }

    // 3-state Theme picker (Follow System / Light / Dark) with distinct icons & dropdown popover
    const effectiveTheme = resolveEffectiveTheme(this.themeMode, this.win);
    const themeWrap = this.doc.createElement('div');
    themeWrap.className = 'dm-lbar-menu-wrap';

    const themeIconKey = this.themeMode === 'system' ? 'system' : (this.themeMode === 'light' ? 'sun' : 'moon');
    const themeSvg = this.themeMode === 'system'
      ? ICONS.themeSystem
      : (this.themeMode === 'light' ? ICONS.sun : ICONS.moon);
    const themeTipKey: CopyKey = this.themeMode === 'system'
      ? 'themeTipSystem'
      : (this.themeMode === 'light' ? 'themeTipLight' : 'themeTipDark');

    const themeBtn = mkIconBtn(
      'dm-lbar-theme',
      this.t(themeTipKey),
      themeSvg,
      () => {
        this.openMenu = this.openMenu === 'theme' ? null : 'theme';
        this.renderTitlebar();
      },
    );
    themeBtn.dataset.themeIcon = themeIconKey;
    themeBtn.dataset.themeMode = this.themeMode;
    themeBtn.dataset.effectiveTheme = effectiveTheme;
    themeBtn.setAttribute('aria-haspopup', 'menu');
    themeBtn.setAttribute('aria-expanded', String(this.openMenu === 'theme'));
    themeWrap.append(themeBtn);

    if (this.openMenu === 'theme') {
      const menu = this.doc.createElement('div');
      menu.id = 'dm-theme-menu';
      menu.className = 'dm-lbar-popover';
      menu.setAttribute('role', 'menu');
      menu.setAttribute('aria-label', this.t('themeTip'));
      const themeOpts: Array<{ mode: ThemeMode; label: CopyKey; icon: string }> = [
        { mode: 'system', label: 'themeSystem', icon: ICONS.themeSystem },
        { mode: 'light', label: 'themeLight', icon: ICONS.sun },
        { mode: 'dark', label: 'themeDark', icon: ICONS.moon },
      ];
      for (const opt of themeOpts) {
        const active = opt.mode === this.themeMode;
        const item = this.doc.createElement('button');
        item.type = 'button';
        item.className = 'dm-popover-item';
        item.setAttribute('role', 'menuitemradio');
        item.setAttribute('aria-checked', String(active));
        item.dataset.themeOption = opt.mode;

        const main = this.doc.createElement('span');
        main.className = 'dm-popover-item-main';
        const ico = this.doc.createElement('span');
        ico.className = 'dm-popover-ico';
        this.setIcon(ico, opt.icon);
        const lbl = this.doc.createElement('span');
        lbl.textContent = this.t(opt.label);
        main.append(ico, lbl);
        item.append(main);

        if (active) {
          const chk = this.doc.createElement('span');
          chk.className = 'dm-popover-check';
          this.setIcon(chk, ICONS.check);
          item.append(chk);
        }
        item.addEventListener('click', (e) => {
          e.stopPropagation();
          this.openMenu = null;
          this.setThemeMode(opt.mode);
          this.adapter.updateSettings?.({ themeMode: opt.mode });
          this.options.onThemeChange?.(opt.mode);
          this.doc.getElementById('dm-lbar-theme')?.focus();
        });
        menu.append(item);
      }
      themeWrap.append(menu);
    }

    const githubLink = this.doc.createElement('a');
    githubLink.id = 'dm-lbar-github';
    githubLink.className = 'icon-btn dm-lbar-github';
    githubLink.href = DMRUN_GITHUB_REPO_URL;
    githubLink.target = '_blank';
    githubLink.rel = 'noopener noreferrer';
    const githubTip = this.t('githubTip');
    githubLink.title = githubTip;
    githubLink.setAttribute('aria-label', githubTip);
    this.setIcon(githubLink, ICONS.github);
    githubLink.addEventListener('click', (e) => {
      this.openMenu = null;
      if (this.adapter.mode === 'native') {
        e.preventDefault();
        this.adapter.openExternal(DMRUN_GITHUB_REPO_URL);
      }
    });

    const settingsBtn = mkIconBtn('dm-lbar-settings', this.t('settingsTip'), ICONS.settings, () => {
      this.openMenu = null;
      if (this.options.onOpenSettings) this.options.onOpenSettings('all');
      else this.settingsOverlay?.toggle('all');
    });

    actions.append(searchBtn, accountBtn);
    if (this.adapter.mode === 'native' && anySession) {
      const logoutBtn = this.doc.createElement('button');
      logoutBtn.id = 'dm-lbar-logout';
      logoutBtn.type = 'button';
      logoutBtn.className = 'dm-btn dm-btn-danger dm-btn-sm dm-lbar-logout';
      logoutBtn.textContent = this.t('authSignOut');
      logoutBtn.title = this.t('authSignOut');
      logoutBtn.addEventListener('click', () => {
        const currentTarget = this.selectedAddress || this.directAddress || '';
        const target = currentTarget && this.hasSessionFor(currentTarget)
          ? (normalizeHttpBase(currentTarget) || currentTarget)
          : '';
        this.clearLocalSession(target);
        this.adapter.logoutSso(target);
        this.render();
      });
      actions.append(logoutBtn);
    }
    actions.append(localeWrap, themeWrap, githubLink, settingsBtn);

    if (this.adapter.mode === 'native') {
      const sep = this.doc.createElement('span');
      sep.className = 'dm-lbar-sep';
      const ctrls = this.doc.createElement('div');
      ctrls.className = 'dm-win-ctrls';

      const minBtn = this.doc.createElement('button');
      minBtn.id = 'dm-win-min';
      minBtn.type = 'button';
      minBtn.className = 'dm-win-btn';
      minBtn.title = this.t('winMin');
      minBtn.setAttribute('aria-label', this.t('winMin'));
      this.setIcon(minBtn, ICONS.min);
      minBtn.addEventListener('click', () => this.adapter.windowMinimize?.());

      const maxBtn = this.doc.createElement('button');
      maxBtn.id = 'dm-win-max';
      maxBtn.type = 'button';
      maxBtn.className = 'dm-win-btn';
      const maxTip = this.t(this.windowMaximized ? 'winRestore' : 'winMax');
      maxBtn.title = maxTip;
      maxBtn.setAttribute('aria-label', maxTip);
      this.setIcon(maxBtn, this.windowMaximized ? ICONS.restore : ICONS.max);
      maxBtn.addEventListener('click', () => this.adapter.windowToggleMaximize?.());

      const closeBtn = this.doc.createElement('button');
      closeBtn.id = 'dm-win-close';
      closeBtn.type = 'button';
      closeBtn.className = 'dm-win-btn close';
      closeBtn.title = this.t('winClose');
      closeBtn.setAttribute('aria-label', this.t('winClose'));
      this.setIcon(closeBtn, ICONS.close);
      closeBtn.addEventListener('click', () => this.adapter.windowClose?.());

      ctrls.append(minBtn, maxBtn, closeBtn);
      actions.append(sep, ctrls);
    }

    this.barEl.append(brand, nav, drag, actions);
    if (this.openMenu) this.focusMenuItem();
    else if (priorFocus) this.doc.getElementById(priorFocus)?.focus({ preventScroll: true });
  }

  private renderBody(): void {
    if (this.composingInput && this.composingInput === this.doc.activeElement) {
      this.pendingBodyRender = true;
      return;
    }
    this.pendingBodyRender = false;
    const active = this.doc.activeElement;
    const focused = active && active.id && this.bodyEl.contains(active) ? active : null;
    const field = focused?.tagName === 'INPUT' ? focused as HTMLInputElement : null;
    const previousTab = this.bodyEl.dataset.tab;
    if (this.isAdultBlocked() && this.showAdult) {
      this.showAdult = false;
    }
    const isLanding = this.isHomeTab();
    const layout = isLanding ? JSON.stringify([this.tab, this.locale, this.addingStation, this.isAdultBlocked(),
      this.directoryMirrors, this.state.directory.discoveredMirrors?.map(m => m.url),
      this.state.directory.activeMirror]) : '';
    if (layout && this.landingLayout === layout) {
      const stations = this.buildUnifiedStations();
      const home = this.bodyEl.querySelector<HTMLElement>('.dm-home-stage-shell');
      if (home) {
        this.syncHero(home, stations);
      }
      const direct = this.bodyEl.querySelector<HTMLElement>('#dm-direct-connect');
      if (direct) this.syncDirectStatus(direct, stations);
      const byondHost = this.bodyEl.querySelector<HTMLElement>('#dm-byond-account-host');
      if (byondHost) this.syncByondAccountHost(byondHost);
      const grid = this.bodyEl.querySelector<HTMLElement>('#dm-sites-grid-host');
      if (grid) this.populateSitesGrid(grid, stations);
      for (const filter of this.bodyEl.querySelectorAll<HTMLElement>('[data-sites-filter]')) {
        filter.setAttribute('aria-pressed', String(this.sitesFilter === filter.dataset.sitesFilter));
      }
      const adultToggle = this.bodyEl.querySelector<HTMLButtonElement>('#dm-sites-show-adult');
      if (adultToggle) {
        adultToggle.setAttribute('aria-pressed', String(this.showAdult));
        adultToggle.classList.toggle('active', this.showAdult);
      }
    } else if (
      this.tab === 'replays' &&
      previousTab === 'replays' &&
      this.replayBrowserHandle &&
      this.replayBrowserLocale === this.locale
    ) {
      this.replayBrowserHandle.updateSources(this.buildReplaySources());
    } else {
      this.landingLayout = layout;
      this.heroSnapshot = '';
      this.directSnapshot = '';
      this.renderPage();
    }
    if (previousTab !== this.bodyEl.dataset.tab) return;
    if (!focused) return;
    const replacement = this.doc.getElementById(focused.id);
    if (!replacement || !this.bodyEl.contains(replacement)) return;
    if (replacement === focused) return;
    replacement.focus({ preventScroll: true });
    if (field && field.selectionStart !== null && replacement.tagName === 'INPUT') {
      (replacement as HTMLInputElement).setSelectionRange(
        field.selectionStart, field.selectionEnd, field.selectionDirection ?? undefined,
      );
    }
  }

  private buildReplaySources(): ReplaySourceOption[] {
    const seen = new Set<string>();
    const out: ReplaySourceOption[] = [];
    for (const st of this.buildUnifiedStations()) {
      const rawUrl = st.webUrl || resolveServerWebUrl(st.address, st.webUrl);
      if (!rawUrl) continue;
      const base = normalizeHttpBase(rawUrl);
      if (!base || !/^https?:\/\//i.test(base) || seen.has(base)) continue;
      seen.add(base);
      const label = st.liveName || st.name || base.replace(/^https?:\/\//i, '');
      out.push({
        id: base,
        label,
        url: base,
        online: st.online === true,
      });
    }
    out.sort((a, b) => Number(Boolean(b.online)) - Number(Boolean(a.online)));
    return out;
  }

  private renderPage(): void {
    this.replayBrowserHandle = null;
    this.replayBrowserLocale = null;
    this.bodyEl.replaceChildren();
    const isHome = this.isHomeTab();
    this.bodyEl.dataset.tab = isHome ? 'home' : this.tab;

    if (isHome) {
      const shell = this.doc.createElement('div');
      shell.className = 'dm-home-stage-shell';
      this.renderHomeTab(shell);
      this.bodyEl.append(shell);
      return;
    }

    this.stopHeroRotation();
    this.stopHeroBannerRotation();
    this.heroRotationPaused = false;

    const wrap = this.doc.createElement('div');
    wrap.className = 'dm-lwrap';
    if (this.tab === 'replays') {
      this.replayBrowserLocale = this.locale;
      this.replayBrowserHandle = replayBrowser(wrap, this.adapter, this.locale, this.buildReplaySources());
    }
    else if (this.adapter.mode === 'web') {
      if (this.tab === 'download') this.renderWebDownloadTab(wrap);
      else this.renderWebFeaturesTab(wrap);
    } else {
      this.renderStudioTab(wrap);
    }
    this.bodyEl.append(wrap);
  }

  /* ==================== TAB 1: HOME (Full-Bleed Editorial Hero Stage + Unified Directory) ==================== */
  private renderHomeTab(shell: HTMLElement): void {
    const stations = this.buildUnifiedStations();
    this.syncHero(shell, stations);

    const below = this.doc.createElement('div');
    below.className = 'dm-home-below';
    const homeWrap = this.doc.createElement('div');
    homeWrap.className = 'dm-lwrap';
    const connect = this.doc.createElement('div');
    connect.className = 'dm-home-connect';
    this.appendDirectConnectBar(connect);
    homeWrap.append(connect);
    this.appendSitesDirectorySection(homeWrap);
    below.append(homeWrap);
    shell.append(below);
  }

  private readCachedWebHeroBanner(): string {
    if (this.adapter.mode !== 'web') return '';
    try {
      const raw = this.win.localStorage?.getItem('dmrun-web-launcher:lastHeroBanner');
      return safeImageUrl(raw);
    } catch {
      return '';
    }
  }

  private writeCachedWebHeroBanner(url: string | null): void {
    if (this.adapter.mode !== 'web') return;
    try {
      const store = this.win.localStorage;
      if (!store) return;
      if (url) store.setItem('dmrun-web-launcher:lastHeroBanner', url);
      else store.removeItem('dmrun-web-launcher:lastHeroBanner');
    } catch {
      /* ignore storage restrictions */
    }
  }

  private syncHero(shell: HTMLElement, stations: UnifiedStation[]): void {
    const heroEligible = this.getHeroEligibleStations(stations);
    const rotationList = this.getHeroRotationStations(heroEligible);
    this.syncHeroRotation(rotationList.length > 1);
    const selectableForHero = this.getSelectableHeroStations(stations);
    const heroStation = selectableForHero.find((s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress)
      ?? heroEligible[0]
      ?? null;

    const presetBanner = safeImageUrl(this.state.presetBrand?.heroBanner);
    const heroPending = !heroStation && !presetBanner && (
      this.state.directory.loading ||
      (this.adapter.mode === 'web' && !this.hasAppliedLauncherState)
    );
    const snapshot = JSON.stringify([heroStation, this.heroUserPinned, this.state.presetBrand,
      rotationList.map(st => [st.httpBase, st.name]), this.state.directory.error, heroPending]);
    if (snapshot === this.heroSnapshot) return;
    this.heroSnapshot = snapshot;
    const defaultArt = defaultHeroStationArtUrl(this.adapter.mode);
    const cachedBanner = heroPending ? this.readCachedWebHeroBanner() : '';
    const artUrls = heroPending
      ? (cachedBanner ? [cachedBanner] : [])
      : resolveHeroArtUrls({
          bannerUrl: heroStation?.bannerUrl,
          bannerUrls: heroStation?.bannerUrls,
          presetBanner: this.state.presetBrand?.heroBanner,
          mode: this.adapter.mode,
        });
    if (!heroPending && this.adapter.mode === 'web') {
      const serverBanners = heroStation ? normalizeBannerUrls(heroStation.bannerUrl, heroStation.bannerUrls) : [];
      if (serverBanners.length > 0) {
        this.writeCachedWebHeroBanner(serverBanners[0]);
      } else if (!this.state.directory.loading && !this.state.directory.error) {
        this.writeCachedWebHeroBanner(null);
      }
    }
    const stationKey = heroStation ? (heroStation.httpBase || heroStation.address) : '';
    const urlsChanged =
      stationKey !== this.heroBannerStationKey ||
      artUrls.length !== this.heroBannerUrls.length ||
      artUrls.some((u, idx) => u !== this.heroBannerUrls[idx]);
    if (urlsChanged) {
      this.heroBannerStationKey = stationKey;
      this.heroBannerUrls = artUrls;
      this.heroBannerIndex = 0;
      this.heroBannerFailed.clear();
    }
    if (this.heroBannerTransitionTimer !== null) {
      clearTimeout(this.heroBannerTransitionTimer);
      this.heroBannerTransitionTimer = null;
    }
    this.heroBannerFadeGen += 1;

    const initialIdx = this.findNextUsableHeroBannerIndex(this.heroBannerIndex);
    const artUrl = heroPending
      ? (initialIdx >= 0 ? this.heroBannerUrls[initialIdx] : '')
      : (initialIdx >= 0 ? this.heroBannerUrls[initialIdx] : defaultArt);
    if (initialIdx >= 0) {
      this.heroBannerIndex = initialIdx;
    }

    // 1. Full-Bleed Edge-to-Edge Hero Stage
    const hero = this.doc.createElement('section');
    hero.className = 'dm-hero-stage';
    hero.id = 'dm-home-hero';
    hero.dataset.featured = String(Boolean(heroStation?.featured));
    hero.addEventListener('mouseenter', () => {
      this.heroRotationPaused = true;
    });
    hero.addEventListener('mouseleave', () => {
      this.heroRotationPaused = false;
    });

    const media = this.doc.createElement('div');
    media.className = 'dm-hero-stage-media';
    const artImg = this.doc.createElement('img');
    artImg.id = 'dm-hero-art-img';
    artImg.className = 'dm-hero-stage-img';
    artImg.alt = '';
    const overlayImg = this.doc.createElement('img');
    overlayImg.className = 'dm-hero-stage-img dm-hero-stage-img-next';
    overlayImg.alt = '';
    overlayImg.setAttribute('aria-hidden', 'true');
    this.heroBannerMediaEl = media;
    this.heroBannerImgEl = artImg;
    this.heroBannerOverlayEl = overlayImg;
    const showArt = (url: string): void => {
      if (!url) {
        this.heroBannerIsDefault = false;
        artImg.hidden = true;
        artImg.dataset.fit = 'cover';
        media.dataset.fit = 'cover';
        if (typeof artImg.removeAttribute === 'function') artImg.removeAttribute('src');
        this.root.style.removeProperty('--hero-art');
        return;
      }
      this.heroBannerIsDefault = url === defaultArt || artImg.dataset.fallbackApplied === 'true';
      artImg.hidden = false;
      artImg.src = url;
      this.root.style.setProperty('--hero-art', `url(${JSON.stringify(artImg.src)})`);
      this.syncActiveHeroFit();
    };
    artImg.addEventListener('load', () => {
      this.syncActiveHeroFit();
    });
    showArt(artUrl);
    artImg.addEventListener('error', () => {
      if (heroPending) {
        this.writeCachedWebHeroBanner(null);
        showArt('');
        return;
      }
      if (this.heroBannerUrls.length > 1) {
        const failedUrl = this.heroBannerUrls[this.heroBannerIndex];
        if (failedUrl) this.heroBannerFailed.add(failedUrl);
        this.syncHeroBannerDots();
        const nextIdx = this.findNextUsableHeroBannerIndex((this.heroBannerIndex + 1) % this.heroBannerUrls.length);
        if (nextIdx >= 0) {
          this.heroBannerIndex = nextIdx;
          this.syncHeroBannerDots();
          showArt(this.heroBannerUrls[nextIdx]);
          const usableCount = this.heroBannerUrls.filter((u) => !this.heroBannerFailed.has(u)).length;
          if (usableCount <= 1) this.stopHeroBannerRotation();
          return;
        }
        this.applyHeroBannerFallback(artImg);
        return;
      }
      if (artImg.dataset.fallbackApplied === 'true') return;
      artImg.dataset.fallbackApplied = 'true';
      showArt(defaultArt);
    });
    const scrim = this.doc.createElement('div');
    scrim.className = 'dm-hero-stage-scrim';
    scrim.setAttribute('aria-hidden', 'true');
    media.append(artImg, overlayImg, scrim);

    const viewfinder = this.doc.createElement('div');
    viewfinder.className = 'dm-hero-viewfinder';
    viewfinder.setAttribute('aria-hidden', 'true');
    for (const pos of ['tl', 'tr', 'bl', 'br'] as const) {
      const corner = this.doc.createElement('span');
      corner.className = `dm-vf-corner ${pos}`;
      viewfinder.append(corner);
    }

    const content = this.doc.createElement('div');
    content.className = 'dm-hero-content';

    // Editorial Eyebrow: warm amber bar + Featured / Selected station
    const eyebrow = this.doc.createElement('div');
    eyebrow.className = 'dm-hero-eyebrow';
    const eyebrowBar = this.doc.createElement('span');
    eyebrowBar.className = 'dm-hero-eyebrow-bar';
    eyebrowBar.setAttribute('aria-hidden', 'true');
    const eyebrowTxt = this.doc.createElement('span');
    eyebrowTxt.className = 'dm-hero-eyebrow-text';
    const showFeaturedEyebrow = Boolean(
      heroStation && (heroStation.featured || (rotationList.length > 1 && !this.heroUserPinned)),
    );
    eyebrowTxt.textContent = this.t(!heroStation ? 'communityDirectory' : showFeaturedEyebrow ? 'featuredStation' : 'selectedStation');
    eyebrow.append(eyebrowBar, eyebrowTxt);
    if (heroStation) {
      const host = this.doc.createElement('span');
      host.className = 'dm-hero-endpoint';
      host.textContent = displayHostWithPort(heroStation.address);
      eyebrow.append(host);
    }

    if (heroStation) {
      const normalizeDisplayName = (raw?: string | null): string =>
        typeof raw === 'string' ? raw.trim().replace(/\s*·\s*DMRun$/i, '').trim() : '';
      const normalizedHeroName = normalizeDisplayName(heroStation.name);
      const normalizedLiveName = normalizeDisplayName(heroStation.liveName);
      const normalizedDesc = (heroStation.description || '').trim();

      const headline = this.doc.createElement('h1');
      headline.className = 'dm-hero-headline';
      headline.textContent = normalizedHeroName || heroStation.name;

      const liveSub = normalizedLiveName && normalizedLiveName !== normalizedHeroName
        ? (normalizedDesc && normalizedDesc !== normalizedLiveName && normalizedDesc !== (heroStation.liveName ?? '').trim()
          ? `${normalizedLiveName} · ${normalizedDesc}`
          : normalizedLiveName)
        : (normalizedDesc || this.state.presetBrand?.tagline || '');

      const subtitle = this.doc.createElement('p');
      subtitle.className = 'dm-hero-subtitle';
      subtitle.textContent = liveSub;

      // Live colored status dot + slash-separated metadata row
      const metaRow = this.doc.createElement('div');
      metaRow.className = 'dm-hero-meta';
      const dot = this.doc.createElement('span');
      dot.className = `dm-status-dot ${heroStation.online === true ? 'online' : heroStation.online === false ? 'offline' : ''}`;
      dot.setAttribute('aria-hidden', 'true');

      const metaParts: string[] = [
        this.t(heroStation.closedLabel ?? (this.state.directory.error && heroStation.inDirectory ? 'lastKnown'
          : heroStation.online === true ? 'online' : heroStation.online === false ? 'offline' : 'unknownStatus')),
      ];
      if (heroStation.players !== null) {
        metaParts.push(this.formatPlayersCount(heroStation.players));
      }
      if (heroStation.rttMs !== null) {
        metaParts.push(`${Math.round(heroStation.rttMs)} ms`);
      }
      if (heroStation.codebase) {
        metaParts.push(heroStation.codebase);
      }
      for (const tag of heroStation.tags.slice(0, 3)) {
        if (tag && tag !== heroStation.codebase && !metaParts.includes(tag)) {
          metaParts.push(tag);
        }
      }

      const metaItems = this.doc.createElement('div');
      metaItems.className = 'dm-hero-meta-items';
      metaParts.forEach((part, idx) => {
        if (idx > 0) {
          const slash = this.doc.createElement('span');
          slash.className = 'dm-hero-meta-slash';
          slash.setAttribute('aria-hidden', 'true');
          slash.textContent = '/';
          metaItems.append(slash);
        }
        const span = this.doc.createElement('span');
        span.className = 'dm-hero-meta-val';
        span.textContent = part;
        metaItems.append(span);
      });
      metaRow.append(dot, metaItems);

      // Action buttons: Primary CTA + Dossier + Secondary (Launch Native on Web, Auth/Signed-in pill on Native)
      const actions = this.doc.createElement('div');
      actions.className = 'dm-hero-actions';

      const playBtn = this.doc.createElement('button');
      playBtn.id = 'dm-hero-play';
      playBtn.type = 'button';
      playBtn.className = 'dm-btn dm-btn-primary dm-hero-cta';
      playBtn.dataset.stationAddress = heroStation.httpBase || heroStation.address;
      playBtn.dataset.closedEndpoint = heroStation.closedEndpoint ? 'true' : 'false';
      const heroLaunching =
        this.adapter.mode === 'native' &&
        !heroStation.closedEndpoint &&
        this.isAddressLaunching(heroStation.httpBase || heroStation.address);
      const playIco = this.doc.createElement('span');
      playIco.style.display = 'inline-flex';
      this.setIcon(playIco, heroStation.closedEndpoint ? ICONS.refresh : ICONS.play);
      const playTxt = this.doc.createElement('span');
      playTxt.className = 'dm-hero-play-label';
      playTxt.textContent = heroStation.closedEndpoint
        ? this.t('refresh')
        : this.adapter.mode === 'web'
          ? this.t('playBrowser')
          : heroLaunching
            ? this.t('launching')
            : this.t('playStation');
      playBtn.classList.toggle('is-launching', heroLaunching);
      playBtn.dataset.launching = heroLaunching ? 'true' : 'false';
      if (heroLaunching) playBtn.setAttribute('aria-busy', 'true');
      playBtn.append(playIco, playTxt);
      if (this.adapter.mode === 'web' && !heroStation.webUrl && !heroStation.closedEndpoint) {
        playBtn.disabled = true;
        playBtn.title = this.t('playBrowserDisabled');
      }
      playBtn.addEventListener('click', () => {
        if (this.adapter.mode === 'web' && !heroStation.webUrl && !heroStation.closedEndpoint) return;
        this.launchOrRefresh({ address: heroStation.address, webUrl: heroStation.webUrl, title: heroStation.name }, heroStation.closedEndpoint);
      });

      const dossierBtn = this.doc.createElement('button');
      dossierBtn.id = 'dm-hero-dossier';
      dossierBtn.type = 'button';
      dossierBtn.className = 'dm-btn dm-hero-btn-outline';
      dossierBtn.textContent = this.t('stationDossier');
      dossierBtn.addEventListener('click', () => this.openDossierModal(heroStation.httpBase || heroStation.address));

      actions.append(playBtn, dossierBtn);

      if (this.adapter.mode === 'web') {
        const nativeBtn = this.doc.createElement('button');
        nativeBtn.id = 'dm-hero-native';
        nativeBtn.type = 'button';
        nativeBtn.className = 'dm-btn dm-hero-btn-outline';
        nativeBtn.disabled = !!heroStation.closedEndpoint;
        nativeBtn.title = this.t(heroStation.closedLabel ?? 'launchNativeTip');
        const natIco = this.doc.createElement('span');
        natIco.style.display = 'inline-flex';
        this.setIcon(natIco, ICONS.desktop);
        const natTxt = this.doc.createElement('span');
        natTxt.textContent = this.t('launchNative');
        nativeBtn.append(natIco, natTxt);
        nativeBtn.addEventListener('click', () => {
          this.launchOrRefresh({ address: heroStation.address, title: heroStation.name, viaProtocol: true });
        });
        actions.append(nativeBtn);
      } else if (heroStation.hasOwnAuth) {
        const authBtn = this.doc.createElement('button');
        authBtn.id = 'dm-hero-auth';
        authBtn.type = 'button';
        authBtn.className = `dm-btn dm-hero-auth-pill${heroStation.signedIn ? ' signed-in' : ''}`;
        const kIco = this.doc.createElement('span');
        kIco.style.display = 'inline-flex';
        this.setIcon(kIco, ICONS.key);
        const kTxt = this.doc.createElement('span');
        kTxt.textContent = heroStation.signedIn ? this.t('signedIn') : this.t('auth');
        authBtn.append(kIco, kTxt);
        authBtn.addEventListener('click', () => this.openAuthModal(heroStation.httpBase));
        actions.append(authBtn);
      }

      content.append(eyebrow, headline);
      if (liveSub) content.append(subtitle);
      content.append(metaRow, actions);
    } else {
      const headline = this.doc.createElement('h1');
      headline.className = 'dm-hero-headline';
      headline.textContent = this.state.presetBrand?.name || this.t('emptyHeroTitle');
      const subtitle = this.doc.createElement('p');
      subtitle.className = 'dm-hero-subtitle';
      subtitle.textContent = this.state.presetBrand?.tagline || this.t('emptyHeroDesc');
      const actions = this.doc.createElement('div');
      actions.className = 'dm-hero-actions';
      const browseBtn = this.doc.createElement('button');
      browseBtn.id = 'dm-hero-play';
      browseBtn.type = 'button';
      browseBtn.className = 'dm-btn dm-btn-primary dm-hero-cta';
      browseBtn.textContent = this.t('directConnectTitle');
      browseBtn.addEventListener('click', () => this.doc.getElementById('dm-direct-input')?.focus());
      const more = this.doc.createElement('button');
      more.type = 'button';
      more.className = 'dm-btn dm-hero-btn-outline';
      more.textContent = this.t(this.adapter.mode === 'web' ? 'featuresDownloadCta' : 'tabStudio');
      more.addEventListener('click', () => this.selectTab(this.adapter.mode === 'web' ? 'download' : 'studio'));
      actions.append(browseBtn, more);
      content.append(eyebrow, headline, subtitle, actions);
    }

    hero.append(media, viewfinder, content);

    if (this.heroBannerUrls.length > 1) {
      const bannerDots = this.doc.createElement('div');
      bannerDots.id = 'dm-hero-banner-dots';
      bannerDots.className = 'dm-hero-banner-dots';
      bannerDots.setAttribute('role', 'group');
      bannerDots.setAttribute('aria-label', `${heroStation?.name ?? 'Station'} banners`);
      for (let i = 0; i < this.heroBannerUrls.length; i++) {
        const pip = this.doc.createElement('button');
        pip.type = 'button';
        pip.className = i === this.heroBannerIndex ? 'dm-hero-banner-dot active' : 'dm-hero-banner-dot';
        pip.dataset.bannerIndex = String(i);
        pip.setAttribute('aria-label', `${i + 1} / ${this.heroBannerUrls.length}`);
        pip.title = `${i + 1} / ${this.heroBannerUrls.length}`;
        if (i === this.heroBannerIndex) pip.setAttribute('aria-current', 'true');
        pip.addEventListener('click', () => {
          this.transitionHeroBanner(i, false);
          this.resetHeroBannerRotationTimer();
        });
        bannerDots.append(pip);
      }
      hero.append(bannerDots);
      this.heroBannerDotsEl = bannerDots;
      this.syncHeroBannerDots();
      const usableCount = this.heroBannerUrls.filter((u) => !this.heroBannerFailed.has(u)).length;
      this.syncHeroBannerRotation(usableCount > 1);
    } else {
      this.heroBannerDotsEl = null;
      this.stopHeroBannerRotation();
    }

    if (rotationList.length > 1) {
      const activeIdx = heroStation
        ? rotationList.findIndex((s) => s.httpBase === heroStation.httpBase || s.address === heroStation.address)
        : -1;
      const carousel = this.doc.createElement('div');
      carousel.id = 'dm-hero-carousel-controls';
      carousel.className = 'dm-hero-carousel';
      carousel.setAttribute('role', 'group');
      carousel.setAttribute('aria-label', this.t('featuredStation'));

      const prevBtn = this.doc.createElement('button');
      prevBtn.id = 'dm-hero-prev';
      prevBtn.type = 'button';
      prevBtn.className = 'dm-hero-carousel-btn';
      prevBtn.title = this.t('heroPrevStation');
      prevBtn.setAttribute('aria-label', this.t('heroPrevStation'));
      this.setIcon(prevBtn, ICONS.chevLeft);
      prevBtn.addEventListener('click', () => this.stepHeroStation(-1));

      const dotsWrap = this.doc.createElement('div');
      dotsWrap.className = 'dm-hero-dots';
      const maxDots = 10;
      let startIdx = 0;
      let endIdx = rotationList.length;
      if (rotationList.length > maxDots) {
        const windowSize = 7;
        const center = activeIdx >= 0 ? activeIdx : 0;
        startIdx = Math.max(0, Math.min(rotationList.length - windowSize, center - Math.floor(windowSize / 2)));
        endIdx = startIdx + windowSize;
      }
      for (let i = startIdx; i < endIdx; i++) {
        const item = rotationList[i];
        const dotBtn = this.doc.createElement('button');
        dotBtn.type = 'button';
        dotBtn.className = i === activeIdx ? 'dm-hero-dot active' : 'dm-hero-dot';
        dotBtn.dataset.heroDotIndex = String(i);
        dotBtn.id = 'dm-dot-' + i;
        dotBtn.title = item.name;
        dotBtn.setAttribute('aria-label', item.name);
        if (i === activeIdx) dotBtn.setAttribute('aria-current', 'true');
        dotBtn.addEventListener('click', () => this.selectHeroRotationIndex(i));
        dotsWrap.append(dotBtn);
      }

      const countEl = this.doc.createElement('span');
      countEl.className = 'dm-hero-carousel-count';
      countEl.textContent = `${activeIdx >= 0 ? activeIdx + 1 : '—'} / ${rotationList.length}`;

      const nextBtn = this.doc.createElement('button');
      nextBtn.id = 'dm-hero-next';
      nextBtn.type = 'button';
      nextBtn.className = 'dm-hero-carousel-btn';
      nextBtn.title = this.t('heroNextStation');
      nextBtn.setAttribute('aria-label', this.t('heroNextStation'));
      this.setIcon(nextBtn, ICONS.chevRight);
      nextBtn.addEventListener('click', () => this.stepHeroStation(1));

      const toggleBtn = this.doc.createElement('button');
      toggleBtn.id = 'dm-hero-rotate-toggle';
      toggleBtn.type = 'button';
      toggleBtn.className = 'dm-hero-carousel-btn dm-hero-rotate-toggle';
      const isRotating = !this.heroUserPinned;
      const toggleTip = this.t(isRotating ? 'heroPauseRotate' : 'heroResumeRotate');
      toggleBtn.title = toggleTip;
      toggleBtn.setAttribute('aria-label', toggleTip);
      toggleBtn.setAttribute('aria-pressed', String(isRotating));
      this.setIcon(toggleBtn, isRotating ? ICONS.pause : ICONS.play);
      toggleBtn.addEventListener('click', () => {
        this.heroUserPinned = !this.heroUserPinned;
        if (!this.heroUserPinned) this.resetHeroRotationTimer();
        this.renderBody();
      });

      carousel.append(prevBtn, dotsWrap, countEl, nextBtn, toggleBtn);
      hero.append(carousel);
    }

    const current = shell.querySelector('#dm-home-hero');
    if (current) current.replaceWith(hero);
    else shell.prepend(hero);
  }

  private detectedOsLabel(os: DetectedOs): string {
    switch (os) {
      case 'linux-deb': return this.t('osLinuxDeb');
      case 'linux-rpm': return this.t('osLinuxRpm');
      case 'linux': return this.t('osLinux');
      case 'macos': return 'macOS';
      case 'unknown': return '—';
      default: return this.t('osWindows');
    }
  }

  private buildWebDownloadCard(): HTMLElement {
    const card = this.doc.createElement('section');
    card.id = 'dm-web-download-card';
    card.className = 'dm-download-card';
    card.dataset.detectedOs = this.detectedOs;

    // Top header row: Title + version pill + detected OS chip on left, China Mirror / Global toggle on right
    const headRow = this.doc.createElement('div');
    headRow.className = 'dm-download-head';

    const titleGroup = this.doc.createElement('div');
    titleGroup.className = 'dm-download-title-group';
    const title = this.doc.createElement('h2');
    title.className = 'dm-sec-title';
    title.textContent = this.t('downloadTitle');
    const ver = this.doc.createElement('span');
    ver.className = 'dm-pill accent mono';
    ver.textContent = this.releases.version && this.releases.version !== 'latest' && !this.releases.version.startsWith('v')
      ? `v${this.releases.version}`
      : this.releases.version;
    const osBadge = this.doc.createElement('span');
    osBadge.id = 'dm-download-detected-os';
    osBadge.className = 'dm-pill';
    osBadge.textContent = `${this.t('detectedOsLabel')}${this.detectedOsLabel(this.detectedOs)}`;
    titleGroup.append(title, ver, osBadge);
    if (this.releases.releaseNotes) {
      const notesBtn = this.doc.createElement('button');
      notesBtn.id = 'dm-download-changelog-btn';
      notesBtn.type = 'button';
      notesBtn.className = 'dm-btn dm-btn-sm dm-changelog-pill-btn';
      notesBtn.textContent = this.t('changelogBtn');
      notesBtn.addEventListener('click', () => this.openChangelogModal());
      titleGroup.append(notesBtn);
    }

    const mirrorSeg = this.doc.createElement('div');
    mirrorSeg.className = 'dm-seg';
    mirrorSeg.id = 'dm-download-mirror-seg';

    const mirrorOpts: DownloadMirrorId[] = ['cn', 'global'];
    for (const mid of mirrorOpts) {
      const mBtn = this.doc.createElement('button');
      mBtn.type = 'button';
      mBtn.dataset.downloadMirror = mid;
      mBtn.setAttribute('aria-pressed', String(this.releases.mirror === mid));
      mBtn.textContent = (this.locale === 'zh-Hans' || this.locale === 'zh-Hant')
        ? this.releases.mirrors[mid].label
        : this.releases.mirrors[mid].labelEn;
      mBtn.addEventListener('click', () => {
        this.releases.mirror = mid;
        this.renderBody();
      });
      mirrorSeg.append(mBtn);
    }

    headRow.append(titleGroup, mirrorSeg);

    // Full-width subtitle description
    const desc = this.doc.createElement('p');
    desc.className = 'dm-download-desc';
    desc.textContent = this.t('downloadDesc');

    // Ordered download grid: detected OS primary card FIRST with warm copper accent + crisp OS SVG icons!
    const links = this.doc.createElement('div');
    links.className = 'dm-download-links';
    const rawArtifacts = this.releases.artifacts[this.releases.mirror] ?? [];
    const ordered = orderReleaseArtifacts(rawArtifacts, this.detectedOs);
    ordered.forEach((art, idx) => {
      const isPrimary = art.recommended || (idx === 0 && !ordered.some((a) => a.recommended));
      const a = this.doc.createElement('a');
      a.className = isPrimary ? 'dm-btn dm-btn-primary dm-download-btn' : 'dm-btn dm-download-btn';
      a.href = art.url;
      a.target = '_blank';
      a.rel = 'noopener noreferrer';
      a.dataset.artifactOs = art.os;
      a.dataset.artifactKind = art.kind;
      a.dataset.recommended = String(art.recommended);
      if (art.filename) a.title = art.filename;

      const { icon, name } = artifactOsIconSvg(art.kind);
      const ico = this.doc.createElement('span');
      ico.className = 'dm-download-os-ico';
      ico.dataset.osIcon = name;
      this.setIcon(ico, icon);

      const textWrap = this.doc.createElement('span');
      textWrap.className = 'dm-download-btn-text';

      const topLine = this.doc.createElement('span');
      topLine.className = 'dm-download-btn-top';
      const lbl = this.doc.createElement('span');
      lbl.className = 'dm-download-btn-label';
      const canonical = CANONICAL_ARTIFACT_LABELS[art.kind];
      lbl.textContent = (this.locale === 'zh-Hans' || this.locale === 'zh-Hant')
        ? (art.labelZh || canonical?.zh || art.label)
        : (canonical?.en || art.label);
      topLine.append(lbl);
      if (art.recommended) {
        const recTag = this.doc.createElement('span');
        recTag.className = 'dm-download-rec-tag';
        recTag.textContent = this.t('recommended');
        topLine.append(recTag);
      }
      textWrap.append(topLine);

      const sizeStr = formatByteSize(art.sizeBytes);
      if (sizeStr) {
        const meta = this.doc.createElement('span');
        meta.className = 'dm-download-btn-meta';
        meta.textContent = sizeStr;
        textWrap.append(meta);
      }
      a.append(ico, textWrap);
      links.append(a);
    });

    card.append(headRow, desc, links);
    return card;
  }

  private buildWebReleaseHistoryCard(): HTMLElement | null {
    const items = this.releases.history;
    if (!items || items.length <= 1) return null;

    const card = this.doc.createElement('section');
    card.id = 'dm-web-history-card';
    card.className = 'dm-card dm-history-card';

    const head = this.doc.createElement('div');
    head.className = 'dm-sec-head dm-history-head';
    const left = this.doc.createElement('div');
    left.className = 'dm-download-title-group';
    const title = this.doc.createElement('h2');
    title.className = 'dm-sec-title';
    title.textContent = this.t('historyTitle');
    const countPill = this.doc.createElement('span');
    countPill.className = 'dm-pill mono';
    countPill.textContent = `${items.length}`;
    left.append(title, countPill);
    head.append(left);

    const sub = this.doc.createElement('p');
    sub.className = 'dm-history-sub';
    sub.textContent = this.t('historySubtitle');

    const list = this.doc.createElement('div');
    list.className = 'dm-history-list';

    const firstPreviousIdx = items.findIndex((entry) => !entry.isLatest);

    items.forEach((entry, idx) => {
      const details = this.doc.createElement('details');
      details.className = 'dm-history-item';
      details.dataset.historyTag = entry.tag;
      details.dataset.historyVersion = entry.version;
      if (idx === firstPreviousIdx) details.open = true;

      const summary = this.doc.createElement('summary');
      summary.className = 'dm-history-summary';

      const sumLeft = this.doc.createElement('span');
      sumLeft.className = 'dm-history-sum-left';
      const verPill = this.doc.createElement('span');
      verPill.className = entry.isLatest ? 'dm-pill accent mono' : 'dm-pill mono';
      verPill.textContent = entry.tag.startsWith('v') ? entry.tag : `v${entry.version}`;
      sumLeft.append(verPill);
      if (entry.isLatest) {
        const latestBadge = this.doc.createElement('span');
        latestBadge.className = 'dm-history-latest-tag';
        latestBadge.textContent = this.t('historyLatestBadge');
        sumLeft.append(latestBadge);
      }

      const sumRight = this.doc.createElement('span');
      sumRight.className = 'dm-history-sum-right';
      if (entry.publishedAt) {
        const dateEl = this.doc.createElement('span');
        dateEl.className = 'dm-changelog-date';
        dateEl.textContent = entry.publishedAt.slice(0, 10);
        sumRight.append(dateEl);
      }
      const chev = this.doc.createElement('span');
      chev.className = 'dm-history-chev';
      chev.setAttribute('aria-hidden', 'true');
      chev.textContent = '▾';
      sumRight.append(chev);

      summary.append(sumLeft, sumRight);

      const body = this.doc.createElement('div');
      body.className = 'dm-history-body';

      const links = this.doc.createElement('div');
      links.className = 'dm-history-links';
      const rawArtifacts = entry.artifacts[this.releases.mirror] ?? [];
      const ordered = orderReleaseArtifacts(rawArtifacts, this.detectedOs);
      for (const art of ordered) {
        const a = this.doc.createElement('a');
        a.className = art.recommended ? 'dm-btn dm-btn-sm dm-history-btn is-rec' : 'dm-btn dm-btn-sm dm-history-btn';
        a.href = art.url;
        a.target = '_blank';
        a.rel = 'noopener noreferrer';
        a.dataset.artifactOs = art.os;
        a.dataset.artifactKind = art.kind;
        a.dataset.historyArtifact = entry.tag;
        const shaHint = art.sha256 ? ` · SHA256 ${art.sha256.slice(0, 12)}` : '';
        a.title = `${art.filename || art.label}${shaHint}`;

        const { icon, name } = artifactOsIconSvg(art.kind);
        const ico = this.doc.createElement('span');
        ico.className = 'dm-download-os-ico dm-history-os-ico';
        ico.dataset.osIcon = name;
        this.setIcon(ico, icon);

        const lbl = this.doc.createElement('span');
        lbl.className = 'dm-history-btn-label';
        const canonical = CANONICAL_ARTIFACT_LABELS[art.kind];
        lbl.textContent = (this.locale === 'zh-Hans' || this.locale === 'zh-Hant')
          ? (art.labelZh || canonical?.zh || art.label)
          : (canonical?.en || art.label);

        a.append(ico, lbl);
        const sizeStr = formatByteSize(art.sizeBytes);
        if (sizeStr) {
          const sz = this.doc.createElement('span');
          sz.className = 'dm-history-btn-size';
          sz.textContent = sizeStr;
          a.append(sz);
        }
        links.append(a);
      }
      body.append(links);

      if (entry.releaseNotes) {
        const notesWrap = this.doc.createElement('details');
        notesWrap.className = 'dm-history-notes';
        const notesSum = this.doc.createElement('summary');
        notesSum.className = 'dm-history-notes-summary';
        notesSum.textContent = this.t('historyNotesToggle');
        const notesBody = this.doc.createElement('div');
        notesBody.className = 'dm-history-notes-body dm-md-body';
        renderMarkdownInto(this.doc, notesBody, selectLocalizedReleaseNotes(entry.releaseNotes, this.locale));
        notesWrap.append(notesSum, notesBody);
        body.append(notesWrap);
      }

      details.append(summary, body);
      list.append(details);
    });

    card.append(head, sub, list);
    return card;
  }

  /* ==================== WEB TAB 2: DOWNLOAD ==================== */
  private renderWebDownloadTab(wrap: HTMLElement): void {
    wrap.append(this.buildWebDownloadCard());

    if (this.releases.releaseNotes) {
      const clCard = this.doc.createElement('section');
      clCard.id = 'dm-web-changelog-card';
      clCard.className = 'dm-card dm-changelog-card';

      const clHead = this.doc.createElement('div');
      clHead.className = 'dm-sec-head dm-changelog-head';
      const clLeft = this.doc.createElement('div');
      clLeft.className = 'dm-download-title-group';
      const clTitle = this.doc.createElement('h2');
      clTitle.className = 'dm-sec-title';
      clTitle.textContent = this.t('changelogTitle');
      clLeft.append(clTitle);
      if (this.releases.version && this.releases.version !== 'latest') {
        const vPill = this.doc.createElement('span');
        vPill.className = 'dm-pill accent mono';
        vPill.textContent = this.releases.version.startsWith('v') ? this.releases.version : `v${this.releases.version}`;
        clLeft.append(vPill);
      }
      clHead.append(clLeft);
      if (this.releases.publishedAt) {
        const pub = this.doc.createElement('span');
        pub.className = 'dm-changelog-date';
        pub.textContent = `${this.t('changelogPublishedAt')}${this.releases.publishedAt.slice(0, 10)}`;
        clHead.append(pub);
      }

      const clBody = this.doc.createElement('div');
      clBody.id = 'dm-web-changelog-body';
      clBody.className = 'dm-changelog-body dm-md-body';
      renderMarkdownInto(this.doc, clBody, selectLocalizedReleaseNotes(this.releases.releaseNotes, this.locale));

      clCard.append(clHead, clBody);
      wrap.append(clCard);
    }

    const historyCard = this.buildWebReleaseHistoryCard();
    if (historyCard) wrap.append(historyCard);

    const head = this.doc.createElement('div');
    head.className = 'dm-sec-head';
    const hTitle = this.doc.createElement('h2');
    hTitle.className = 'dm-sec-title';
    hTitle.textContent = this.t('downloadHighlightsTitle');
    head.append(hTitle);
    wrap.append(head);

    const highlights: Array<{ title: CopyKey; desc: CopyKey; icon: string }> = [
      { title: 'hlGpuTitle', desc: 'hlGpuDesc', icon: ICONS.gpu },
      { title: 'hlTguiTitle', desc: 'hlTguiDesc', icon: ICONS.desktop },
      { title: 'hlAudioTitle', desc: 'hlAudioDesc', icon: ICONS.audio },
      { title: 'hlStudioTitle', desc: 'hlStudioDesc', icon: ICONS.studio },
    ];
    const grid = this.doc.createElement('div');
    grid.className = 'dm-feature-grid';
    for (const hl of highlights) {
      const card = this.doc.createElement('article');
      card.className = 'dm-feature-card';
      const ico = this.doc.createElement('div');
      ico.className = 'dm-atelier-icon';
      this.setIcon(ico, hl.icon);
      const h = this.doc.createElement('h3');
      h.textContent = this.t(hl.title);
      const p = this.doc.createElement('p');
      p.textContent = this.t(hl.desc);
      card.append(ico, h, p);
      grid.append(card);
    }
    wrap.append(grid);
  }

  /* ==================== WEB TAB 3: DESKTOP FEATURES (Workshop Cards & 1-Click Hosting Showcase) ==================== */
  private renderWebFeaturesTab(wrap: HTMLElement): void {
    if (this.studioSubView === 'local') {
      wrap.append(this.buildStudioSubViewBar(this.t('localCardTitle')));
      const guide = this.doc.createElement('section');
      guide.className = 'dm-card';
      guide.id = 'dm-web-local-guide';
      guide.style.display = 'flex';
      guide.style.flexDirection = 'column';
      guide.style.gap = '12px';

      const head = this.doc.createElement('div');
      head.className = 'dm-sec-head';
      const headText = this.doc.createElement('div');
      const title = this.doc.createElement('h2');
      title.className = 'dm-sec-title';
      title.textContent = this.t('localTitle');
      const sub = this.doc.createElement('p');
      sub.className = 'dm-sec-sub';
      sub.textContent = this.t('localWebHint');
      headText.append(title, sub);
      const actRow = this.doc.createElement('div');
      actRow.className = 'dm-atelier-actions';
      const connLocal = this.doc.createElement('button');
      connLocal.type = 'button';
      connLocal.className = 'dm-btn dm-btn-sm';
      connLocal.textContent = this.t('localhostConnect');
      connLocal.addEventListener('click', () => {
        this.adapter.launchGame({ address: `http://127.0.0.1:${this.localPort}`, title: 'Localhost' });
      });
      const dlBtn = this.doc.createElement('button');
      dlBtn.type = 'button';
      dlBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      dlBtn.textContent = this.t('featuresDownloadCta');
      dlBtn.addEventListener('click', () => this.selectTab('download'));
      actRow.append(connLocal, dlBtn);
      head.append(headText, actRow);

      const cmdText = 'dmrun run path/to/world.dme --lenient --http 8380';
      const codeBox = this.doc.createElement('div');
      codeBox.className = 'dm-code-box';
      const codeHead = this.doc.createElement('div');
      codeHead.className = 'dm-code-head';
      const codeLbl = this.doc.createElement('span');
      codeLbl.textContent = 'CLI';
      const copyBtn = this.doc.createElement('button');
      copyBtn.type = 'button';
      copyBtn.className = 'dm-btn dm-btn-sm';
      copyBtn.textContent = this.t('copySnippet');
      copyBtn.addEventListener('click', () => {
        void this.win.navigator?.clipboard?.writeText?.(cmdText).catch(() => {});
        this.showToast(this.t('copied'), 'success');
      });
      codeHead.append(codeLbl, copyBtn);
      const pre = this.doc.createElement('pre');
      pre.className = 'dm-code-pre';
      pre.textContent = cmdText;
      codeBox.append(codeHead, pre);

      guide.append(head, codeBox);
      wrap.append(guide);
      return;
    }

    if (this.studioSubView === 'host') {
      wrap.append(this.buildStudioSubViewBar(this.t('hostCardTitle')));
      wrap.append(this.buildHostFleetCard());
      wrap.append(this.buildWebHostingShowcaseCard());
      return;
    }

    // Showcase 1: Unified Workshop Cards (Local Worlds / Operator Console / DMI / GAGS / DMM / Dev)
    const studioIntro = this.doc.createElement('section');
    studioIntro.className = 'dm-card';
    studioIntro.id = 'dm-web-features-studio';
    studioIntro.style.display = 'flex';
    studioIntro.style.flexDirection = 'column';
    studioIntro.style.gap = '12px';

    const sHead = this.doc.createElement('div');
    sHead.className = 'dm-sec-head';
    const sLeft = this.doc.createElement('div');
    const sTitle = this.doc.createElement('h2');
    sTitle.className = 'dm-sec-title';
    sTitle.textContent = this.t('featuresStudioTitle');
    const sSub = this.doc.createElement('p');
    sSub.className = 'dm-sec-sub';
    sSub.textContent = this.t('featuresStudioDesc');
    sLeft.append(sTitle, sSub);

    const sActions = this.doc.createElement('div');
    sActions.className = 'dm-atelier-actions';
    const wakeStudioBtn = this.doc.createElement('button');
    wakeStudioBtn.id = 'dm-features-wake-studio';
    wakeStudioBtn.type = 'button';
    wakeStudioBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    wakeStudioBtn.textContent = `${this.t('featuresStudioLaunch')} (dmrun://studio)`;
    wakeStudioBtn.addEventListener('click', () => {
      if (this.adapter.openStudioProtocol) this.adapter.openStudioProtocol('developer');
      else this.adapter.openExternal(buildDmrunStudioProtocolUrl('developer'));
      this.showToast(this.t('studioOptDesktopToast'), 'info');
    });
    const remoteStudioBtn = this.doc.createElement('button');
    remoteStudioBtn.id = 'dm-features-remote-studio';
    remoteStudioBtn.type = 'button';
    remoteStudioBtn.className = 'dm-btn dm-btn-sm';
    remoteStudioBtn.textContent = this.t('featuresStudioConnectRemote');
    remoteStudioBtn.addEventListener('click', () => this.openStudioModal('developer'));

    const dlDesktopBtn = this.doc.createElement('button');
    dlDesktopBtn.id = 'dm-features-download-btn';
    dlDesktopBtn.type = 'button';
    dlDesktopBtn.className = 'dm-btn dm-btn-sm';
    dlDesktopBtn.textContent = this.t('featuresDownloadCta');
    dlDesktopBtn.addEventListener('click', () => this.selectTab('download'));

    sActions.append(wakeStudioBtn, remoteStudioBtn, dlDesktopBtn);
    sHead.append(sLeft, sActions);
    studioIntro.append(sHead);

    const atelierGrid = this.doc.createElement('div');
    atelierGrid.className = 'dm-atelier-grid';

    // First-class Workshop cards: Local Worlds & Operator Console (mirrors desktop Workshop)
    const builtInCards: Array<{ key: 'local' | 'host'; title: CopyKey; desc: CopyKey; icon: string }> = [
      { key: 'local', title: 'localCardTitle', desc: 'localDesc', icon: ICONS.folder },
      { key: 'host', title: 'hostCardTitle', desc: 'hostFleetDesc', icon: ICONS.host },
    ];
    for (const item of builtInCards) {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = item.key;
      const ico = this.doc.createElement('div');
      ico.className = 'dm-atelier-icon';
      this.setIcon(ico, item.icon);
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t(item.title);
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t(item.desc);
      const actRow = this.doc.createElement('div');
      actRow.className = 'dm-atelier-actions';
      const openBtn = this.doc.createElement('button');
      openBtn.type = 'button';
      openBtn.dataset.studioOpenCard = item.key;
      openBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      openBtn.textContent = this.t('openTool');
      openBtn.addEventListener('click', () => this.openStudioSubView(item.key));
      actRow.append(openBtn);
      card.append(ico, title, desc, actRow);
      atelierGrid.append(card);
    }

    const ateliers: Array<{ persona: StudioPersona; title: CopyKey; desc: CopyKey; icon: string }> = [
      { persona: 'world', title: 'toolWorldTitle', desc: 'toolWorldDesc', icon: ICONS.world },
      { persona: 'dmi', title: 'toolDmiTitle', desc: 'toolDmiDesc', icon: ICONS.sprite },
      { persona: 'gags', title: 'toolGagsTitle', desc: 'toolGagsDesc', icon: ICONS.palette },
      { persona: 'dmm', title: 'toolDmmTitle', desc: 'toolDmmDesc', icon: ICONS.map },
      { persona: 'developer', title: 'toolDevTitle', desc: 'toolDevDesc', icon: ICONS.studio },
    ];
    for (const item of ateliers) {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = item.persona;
      const ico = this.doc.createElement('div');
      ico.className = 'dm-atelier-icon';
      this.setIcon(ico, item.icon);
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t(item.title);
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t(item.desc);

      const actRow = this.doc.createElement('div');
      actRow.className = 'dm-atelier-actions';

      const launch = this.doc.createElement('button');
      launch.type = 'button';
      launch.dataset.studioPersona = item.persona;
      launch.className = 'dm-btn dm-btn-primary dm-btn-sm';
      launch.textContent = this.t('featuresStudioLaunch');
      launch.title = buildDmrunStudioProtocolUrl(item.persona);
      launch.addEventListener('click', () => {
        if (this.adapter.openStudioProtocol) this.adapter.openStudioProtocol(item.persona);
        else this.adapter.openExternal(buildDmrunStudioProtocolUrl(item.persona));
        this.showToast(this.t('studioOptDesktopToast'), 'info');
      });

      const remoteB = this.doc.createElement('button');
      remoteB.type = 'button';
      remoteB.dataset.studioRemote = item.persona;
      remoteB.className = 'dm-btn dm-btn-sm';
      remoteB.textContent = this.t('featuresStudioRemote');
      remoteB.addEventListener('click', () => {
        this.adapter.openStudio({
          persona: item.persona,
          remote: true,
          remoteUrl: this.remoteStudioUrl,
          remoteToken: this.remoteStudioToken || undefined,
        });
      });

      actRow.append(launch, remoteB);
      if (item.persona === 'world') {
        launch.textContent = this.t('toolWorldDesktop');
        launch.setAttribute('aria-label', title.textContent + ' · ' + launch.textContent);
        remoteB.setAttribute('aria-label', title.textContent + ' · ' + remoteB.textContent);
      }
      card.append(ico, title, desc, actRow);
      if (item.persona === 'world') atelierGrid.prepend(card);
      else atelierGrid.append(card);
    }
    studioIntro.append(atelierGrid);
    wrap.append(studioIntro);
    wrap.append(this.buildWebHostingShowcaseCard());
  }

  private buildWebHostingShowcaseCard(): HTMLElement {
    // Showcase 2: 1-Click Hosting (`dmrun init` & `dmrun.toml`) — NO fake local-filesystem inputs!
    const hostCard = this.doc.createElement('section');
    hostCard.className = 'dm-card';
    hostCard.id = 'dm-web-features-hosting';
    hostCard.style.display = 'flex';
    hostCard.style.flexDirection = 'column';
    hostCard.style.gap = '14px';

    const hHead = this.doc.createElement('div');
    hHead.className = 'dm-sec-head';
    const hLeft = this.doc.createElement('div');
    const hTitle = this.doc.createElement('h2');
    hTitle.className = 'dm-sec-title';
    hTitle.textContent = this.t('featuresHostTitle');
    const hSub = this.doc.createElement('p');
    hSub.className = 'dm-sec-sub';
    hSub.textContent = this.t('featuresHostDesc');
    hLeft.append(hTitle, hSub);

    const hActions = this.doc.createElement('div');
    hActions.className = 'dm-atelier-actions';
    const openOpBtn = this.doc.createElement('button');
    openOpBtn.id = 'dm-features-open-operator';
    openOpBtn.type = 'button';
    openOpBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    openOpBtn.textContent = this.t('featuresOpenOperator');
    openOpBtn.title = buildDmrunStudioProtocolUrl('operator');
    openOpBtn.addEventListener('click', () => {
      if (this.adapter.openStudioProtocol) this.adapter.openStudioProtocol('operator');
      else this.adapter.openExternal(buildDmrunStudioProtocolUrl('operator'));
      this.showToast(this.t('studioOptDesktopToast'), 'info');
    });
    const hostDlBtn = this.doc.createElement('button');
    hostDlBtn.type = 'button';
    hostDlBtn.className = 'dm-btn dm-btn-sm';
    hostDlBtn.textContent = this.t('featuresDownloadCta');
    hostDlBtn.addEventListener('click', () => this.selectTab('download'));
    hActions.append(openOpBtn, hostDlBtn);
    hHead.append(hLeft, hActions);

    const showcaseBody = this.doc.createElement('div');
    showcaseBody.className = 'dm-host-showcase';

    const bullets = this.doc.createElement('div');
    bullets.style.display = 'flex';
    bullets.style.flexDirection = 'column';
    bullets.style.gap = '8px';
    for (const key of ['featuresHostBullet1', 'featuresHostBullet2', 'featuresHostBullet3'] as const) {
      const box = this.doc.createElement('div');
      box.className = 'dm-feedback-box';
      box.textContent = `• ${this.t(key)}`;
      bullets.append(box);
    }

    const snippetText = [
      '# 1. Initialize declarative dmrun.toml',
      'dmrun init',
      '',
      '# 2. Launch server & auto-claim Hub listing',
      'dmrun run',
      '',
      '# dmrun.toml',
      '[server]',
      'name = "My Station"',
      'web_url = "https://play.example.org"',
      '[hub]',
      'urls = ["https://dmrun.org", "https://mirror.example.org"]',
    ].join('\n');

    const codeBox = this.doc.createElement('div');
    codeBox.className = 'dm-code-box';
    const codeHead = this.doc.createElement('div');
    codeHead.className = 'dm-code-head';
    const codeLabel = this.doc.createElement('span');
    codeLabel.textContent = 'dmrun init · dmrun.toml';
    const copyBtn = this.doc.createElement('button');
    copyBtn.id = 'dm-features-copy-snippet';
    copyBtn.type = 'button';
    copyBtn.className = 'dm-btn dm-btn-sm';
    const copyIco = this.doc.createElement('span');
    copyIco.style.display = 'inline-flex';
    this.setIcon(copyIco, ICONS.copy);
    const copyTxt = this.doc.createElement('span');
    copyTxt.textContent = this.t('copySnippet');
    copyBtn.append(copyIco, copyTxt);
    copyBtn.addEventListener('click', () => {
      void this.win.navigator?.clipboard?.writeText?.('dmrun init && dmrun run').catch(() => {});
      this.showToast(this.t('copied'), 'success');
    });
    codeHead.append(codeLabel, copyBtn);

    const pre = this.doc.createElement('pre');
    pre.className = 'dm-code-pre';
    pre.textContent = snippetText;
    codeBox.append(codeHead, pre);

    showcaseBody.append(bullets, codeBox);
    hostCard.append(hHead, showcaseBody, this.buildHostCkeyNotice());
    return hostCard;
  }

  private buildHostCkeyNotice(): HTMLElement {
    const notice = this.doc.createElement('aside');
    notice.id = 'dm-host-ckey-notice';
    notice.className = 'dm-host-ckey-notice';
    notice.setAttribute('role', 'note');

    const head = this.doc.createElement('div');
    head.className = 'dm-host-ckey-notice-head';
    const ico = this.doc.createElement('span');
    ico.className = 'dm-host-ckey-notice-ico';
    this.setIcon(ico, ICONS.warn);
    const title = this.doc.createElement('strong');
    title.textContent = this.t('hostCkeyNoticeTitle');
    head.append(ico, title);

    const body = this.doc.createElement('p');
    body.className = 'dm-host-ckey-notice-body';
    body.textContent = this.t('hostCkeyNoticeBody');

    const example = this.doc.createElement('code');
    example.className = 'dm-host-ckey-notice-code selectable';
    example.textContent = 'admins.txt:  alice@dmrun = Host  |  alice = Host (BYOND)';

    notice.append(head, body, example);
    return notice;
  }

  /* ==================== DIRECT CONNECT & COMMUNITY DIRECTORY ==================== */
  private appendDirectConnectBar(wrap: HTMLElement): void {
    // 1. Integrated Direct Connect Bar at top (NO modal popup!)
    const directCard = this.doc.createElement('section');
    directCard.className = 'dm-direct-bar';
    directCard.id = 'dm-direct-connect';

    const row = this.doc.createElement('form');
    row.className = 'dm-direct-row';
    const label = this.doc.createElement('label');
    label.className = 'dm-direct-label';
    label.htmlFor = 'dm-direct-input';
    this.setIcon(label, ICONS.terminal);
    label.append(this.t('directConnectTitle'));
    const input = this.doc.createElement('input');
    input.id = 'dm-direct-input';
    input.type = 'text';
    input.className = 'dm-input dm-direct-input';
    input.placeholder = this.t('stationAddrPh');
    input.title = this.t('directPlaceholder');
    input.setAttribute('aria-description', input.title);
    input.spellcheck = false;
    input.autocomplete = 'off';
    input.autocapitalize = 'none';
    input.required = true;
    input.value = this.directAddress;
    input.addEventListener('input', () => {
      this.directAddress = input.value;
      this.directProbePending = '';
      this.directSnapshot = '';
      if (connectBtn.disabled || this.closedEndpoint(this.directAddress)) {
        this.syncDirectStatus(directCard, this.buildUnifiedStations());
      } else {
        directCard.querySelector('.dm-probe-strip')?.remove();
      }
    });
    const readAddress = () => {
      const addr = input.value.trim();
      if (!addr) input.focus();
      return addr;
    };

    const probeBtn = this.doc.createElement('button');
    probeBtn.id = 'dm-direct-probe';
    probeBtn.type = 'button';
    probeBtn.className = 'dm-btn';
    probeBtn.textContent = this.t('probe');
    probeBtn.addEventListener('click', () => {
      const addr = readAddress();
      if (!addr) return;
      this.directAddress = addr;
      this.directProbePending = this.closedEndpoint(addr) ?? addr;
      this.syncDirectStatus(directCard, this.buildUnifiedStations());
      this.adapter.probeServer(this.directProbePending);
    });

    const connectBtn = this.doc.createElement('button');
    connectBtn.id = 'dm-direct-go';
    connectBtn.type = 'submit';
    connectBtn.className = 'dm-btn dm-btn-primary';
    const goIco = this.doc.createElement('span');
    goIco.style.display = 'inline-flex';
    this.setIcon(goIco, ICONS.play);
    const goTxt = this.doc.createElement('span');
    goTxt.textContent = this.adapter.mode === 'web' ? this.t('playBrowser') : this.t('connect');
    connectBtn.append(goIco, goTxt);

    row.append(label, input, probeBtn);
    if (this.adapter.mode === 'native') {
      row.append(connectBtn);
    } else {
      const nativeDirectBtn = this.doc.createElement('button');
      nativeDirectBtn.id = 'dm-direct-native';
      nativeDirectBtn.type = 'button';
      nativeDirectBtn.className = 'dm-btn';
      nativeDirectBtn.title = this.t('launchNativeTip');
      nativeDirectBtn.textContent = this.t('launchNative');
      nativeDirectBtn.addEventListener('click', () => {
        const addr = readAddress();
        if (!addr) return;
        this.directAddress = addr;
        this.launchOrRefresh({ address: addr, viaProtocol: true });
      });
      row.append(connectBtn, nativeDirectBtn);
    }

    row.addEventListener('submit', (e) => {
      e.preventDefault();
      const addr = readAddress();
      if (!addr) return;
      this.directAddress = addr;
      this.launchOrRefresh({ address: addr });
    });
    directCard.append(row);

    this.syncDirectStatus(directCard, this.buildUnifiedStations());
    wrap.append(directCard);
  }

  private syncDirectStatus(directCard: HTMLElement, stations: UnifiedStation[]): void {
    const directNorm = normalizeHttpBase(this.directAddress);
    const closed = this.closedEndpoint(this.directAddress);
    const directProbe = directNorm ? this.getProbeFor(closed ?? this.directAddress) : undefined;
    const recents = this.state.recentAddresses?.slice(0, 6) ?? [];
    const byAddress = new Map(stations.map(st => [st.httpBase, st]));
    const directory = this.state.directory;
    const refresh = this.closedEndpoint(recents[0] ?? '');
    const snapshot = JSON.stringify([this.directAddress, directProbe, closed, this.directProbePending, refresh,
      recents.map(addr => [addr, byAddress.get(normalizeHttpBase(addr))?.name, byAddress.get(normalizeHttpBase(addr))?.webUrl]),
      directory.loading, directory.error, directory.servers.length, directory.activeMirror]);
    if (this.directSnapshot === snapshot) return;
    this.directSnapshot = snapshot;
    for (const button of directCard.querySelectorAll<HTMLButtonElement>('#dm-direct-go, #dm-direct-native')) {
      button.disabled = !!closed;
      button.title = closed ? this.t(admissionLabel(directProbe)) : button.id === 'dm-direct-native' ? this.t('launchNativeTip') : '';
    }
    for (const child of directCard.querySelectorAll(':scope > :not(form)')) child.remove();
    if (this.directProbePending && this.directProbePending === (closed ?? this.directAddress)) {
      const pending = this.doc.createElement('div');
      pending.className = 'dm-probe-strip';
      pending.setAttribute('role', 'status');
      pending.textContent = this.t('probing');
      directCard.append(pending);
    } else if (directProbe) {
      const strip = this.doc.createElement('div');
      strip.className = 'dm-probe-strip';
      strip.setAttribute('role', 'status');
      const left = this.doc.createElement('div');
      left.style.display = 'flex';
      left.style.alignItems = 'center';
      left.style.gap = '8px';
      left.append(this.makeStatusPill(directProbe.online, closed ? admissionLabel(directProbe) : undefined));
      const label = this.doc.createElement('span');
      if (directProbe.online) {
        const bits = [
          directProbe.name || directNorm,
          directProbe.players !== null && directProbe.players !== undefined ? `${directProbe.players} ${this.t('players')}` : '',
          directProbe.rttMs ? `${Math.round(directProbe.rttMs)}ms` : '',
          directProbe.authConfig?.mode ? `auth:${directProbe.authConfig.mode}` : '',
        ].filter(Boolean);
        label.textContent = bits.join(' · ');
      } else {
        label.textContent = directProbe.error || this.t('offline');
        label.style.color = 'var(--bad)';
      }
      left.append(label);
      strip.append(left);
      directCard.append(strip);
    }

    // Recent chips
    if (recents.length > 0) {
      const recentRow = this.doc.createElement('div');
      recentRow.className = 'dm-recent-chips';
      const lbl = this.doc.createElement('span');
      lbl.className = 'muted';
      lbl.style.fontSize = '11.5px';
      lbl.textContent = this.t('recentLabel');
      recentRow.append(lbl);
      const latest = recents[0];
      const lastStation = byAddress.get(normalizeHttpBase(latest));
      const resume = this.doc.createElement('button');
      resume.type = 'button';
      resume.id = 'dm-resume';
      resume.className = 'dm-chip-btn dm-resume';
      resume.textContent = (refresh ? this.t('admissionClosed') + ' · ' + this.t('refresh') : this.t('resume')) + ' · ' + (lastStation?.name || displayHostWithPort(latest));
      resume.title = latest;
      resume.addEventListener('click', () => this.launchOrRefresh({
        address: latest, webUrl: lastStation?.webUrl, title: lastStation?.name,
      }, refresh));
      recentRow.append(resume);
      const input = directCard.querySelector<HTMLInputElement>('#dm-direct-input')!;
      for (const addr of recents) {
        const chip = this.doc.createElement('button');
        chip.type = 'button';
        chip.className = 'dm-chip-btn';
        chip.textContent = addr.replace(/^https?:\/\//i, '');
        chip.title = addr;
        chip.addEventListener('click', () => {
          this.directAddress = input.value = addr;
          input.focus();
          input.select();
          this.directProbePending = this.closedEndpoint(addr) ?? addr;
          this.syncDirectStatus(directCard, this.buildUnifiedStations());
          this.adapter.probeServer(this.directProbePending);
        });
        recentRow.append(chip);
      }
      directCard.append(recentRow);
    }

    if (directory.loading || directory.error) {
      const notice = this.doc.createElement('div');
      notice.className = 'dm-directory-notice';
      notice.setAttribute('role', 'status');
      notice.dataset.state = directory.loading ? 'loading' : directory.servers.length ? 'stale' : 'error';
      const message = this.doc.createElement('span');
      message.textContent = this.t(directory.loading ? 'dirLoading' : directory.servers.length ? 'dirStale' : 'dirFailed');
      notice.append(message);
      if (!directory.loading) {
        const retry = this.doc.createElement('button');
        retry.type = 'button';
        retry.id = 'dm-directory-retry';
        retry.className = 'dm-btn dm-btn-sm';
        retry.textContent = this.t('refresh');
        if (directory.activeMirror) retry.title = hostOf(directory.activeMirror);
        retry.addEventListener('click', () => this.adapter.refreshDirectory(directory.activeMirror ?? undefined));
        notice.append(retry);
      }
      directCard.append(notice);
    }
  }

  private appendSitesDirectorySection(wrap: HTMLElement): void {

    // 2. Filter, Search, Mirror Selector & Add Station Toolbar
    const toolbar = this.doc.createElement('div');
    toolbar.className = 'dm-sites-toolbar';

    const seg = this.doc.createElement('div');
    seg.className = 'dm-seg';
    const filters: Array<{ id: SitesFilter; label: CopyKey }> = [
      { id: 'all', label: 'filterAll' },
      { id: 'saved', label: 'filterSaved' },
      { id: 'directory', label: 'filterDirectory' },
      { id: 'byond', label: 'filterByond' },
    ];
    for (const f of filters) {
      const b = this.doc.createElement('button');
      b.type = 'button';
      b.dataset.sitesFilter = f.id;
      b.id = `dm-sites-filter-${f.id}`;
      b.setAttribute('aria-pressed', String(this.sitesFilter === f.id));
      b.textContent = this.t(f.label);
      b.addEventListener('click', () => {
        this.sitesFilter = f.id;
        if (this.selectedAddress) {
          const selectable = this.getSelectableHeroStations(this.buildUnifiedStations());
          if (!selectable.some((s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress)) {
            this.selectedAddress = '';
            this.heroUserPinned = this.reducedMotion;
          }
        }
        this.renderBody();
      });
      seg.append(b);
    }

    const showAdultControl = !this.isAdultBlocked();
    if (showAdultControl) toolbar.classList.add('has-adult-toggle');

    let adultBtn: HTMLButtonElement | null = null;
    if (showAdultControl) {
      adultBtn = this.doc.createElement('button');
      adultBtn.id = 'dm-sites-show-adult';
      adultBtn.type = 'button';
      adultBtn.className = `dm-btn dm-adult-toggle${this.showAdult ? ' active' : ''}`;
      adultBtn.setAttribute('aria-pressed', String(this.showAdult));
      adultBtn.title = this.t('showAdultTip');
      adultBtn.textContent = this.t('showAdultToggle');
      adultBtn.addEventListener('click', () => {
        if (this.isAdultBlocked()) return;
        this.showAdult = !this.showAdult;
        if (!this.showAdult && this.selectedAddress) {
          const selectable = this.getSelectableHeroStations(this.buildUnifiedStations());
          if (!selectable.some((s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress)) {
            this.selectedAddress = '';
            this.heroUserPinned = this.reducedMotion;
          }
        }
        this.renderBody();
      });
    }

    const search = this.doc.createElement('input');
    search.id = 'dm-sites-search';
    search.type = 'search';
    search.className = 'dm-input dm-search-box';
    search.placeholder = this.t('searchPlaceholder');
    search.setAttribute('aria-label', search.placeholder);
    search.value = this.sitesSearch;
    search.addEventListener('input', () => {
      this.sitesSearch = search.value;
      this.renderSitesGridOnly();
    });

    const showMirrorSelect = !this.isMirrorLocked();
    let mirrorSelect: HTMLSelectElement | null = null;
    if (showMirrorSelect) {
      mirrorSelect = this.doc.createElement('select');
      mirrorSelect.id = 'dm-mirror-select';
      mirrorSelect.className = 'dm-select';
      mirrorSelect.title = this.t('mirrorLabel');
      mirrorSelect.setAttribute('aria-label', this.t('mirrorLabel'));
      const allMirrors = new Set<string>([
        ...this.directoryMirrors,
        ...(this.state.directory.discoveredMirrors ?? []).map((m) => m.url),
        ...(this.state.directory.activeMirror ? [this.state.directory.activeMirror] : []),
      ]);
      for (const url of allMirrors) {
        const opt = this.doc.createElement('option');
        opt.value = url;
        opt.textContent = hostOf(url);
        if (url === this.state.directory.activeMirror) opt.selected = true;
        mirrorSelect.append(opt);
      }
      mirrorSelect.addEventListener('change', () => {
        if (mirrorSelect) this.adapter.refreshDirectory(mirrorSelect.value);
      });
    } else {
      toolbar.classList.add('no-mirror-select');
    }

    const refreshBtn = this.doc.createElement('button');
    refreshBtn.id = 'dm-dir-refresh';
    refreshBtn.type = 'button';
    refreshBtn.className = 'icon-btn icon-btn-bordered';
    refreshBtn.title = this.t('refresh');
    refreshBtn.setAttribute('aria-label', this.t('refresh'));
    this.setIcon(refreshBtn, ICONS.refresh);
    refreshBtn.addEventListener('click', () => {
      this.adapter.refreshDirectory(
        mirrorSelect ? mirrorSelect.value : (this.state.directory.activeMirror ?? undefined),
      );
    });

    const addBtn = this.doc.createElement('button');
    addBtn.id = 'dm-add-station-toggle';
    addBtn.type = 'button';
    addBtn.className = 'dm-btn';
    addBtn.textContent = `+ ${this.t('addStation')}`;
    addBtn.setAttribute('aria-expanded', String(this.addingStation));
    addBtn.addEventListener('click', () => {
      this.addingStation = !this.addingStation;
      this.renderBody();
      if (this.addingStation) this.doc.getElementById('dm-add-name')?.focus();
    });

    toolbar.append(seg, search);
    if (adultBtn) toolbar.append(adultBtn);
    if (mirrorSelect) toolbar.append(mirrorSelect);
    toolbar.append(refreshBtn, addBtn);
    wrap.append(toolbar);

    const byondHost = this.doc.createElement('div');
    byondHost.id = 'dm-byond-account-host';
    this.syncByondAccountHost(byondHost);
    wrap.append(byondHost);

    if (this.addingStation) {
      const form = this.doc.createElement('form');
      form.className = 'dm-add-form';
      const nameIn = this.doc.createElement('input');
      nameIn.className = 'dm-input';
      nameIn.placeholder = this.t('stationNamePh');
      nameIn.required = true;
      const addrIn = this.doc.createElement('input');
      addrIn.className = 'dm-input';
      addrIn.placeholder = this.t('stationAddrPh');
      addrIn.required = true;
      const descIn = this.doc.createElement('input');
      descIn.className = 'dm-input';
      descIn.placeholder = this.t('stationDescPh');
      for (const [key, field] of [['name', nameIn], ['address', addrIn], ['description', descIn]] as const) {
        field.id = `dm-add-${key}`;
        field.setAttribute('aria-label', field.placeholder);
        field.value = this.stationDraft[key];
        field.addEventListener('input', () => { this.stationDraft[key] = field.value; });
      }
      const closeForm = () => {
        this.stationDraft = { name: '', address: '', description: '' };
        this.addingStation = false;
        this.renderBody();
        this.doc.getElementById('dm-add-station-toggle')?.focus({ preventScroll: true });
      };
      const btns = this.doc.createElement('div');
      btns.style.display = 'flex';
      btns.style.gap = '6px';
      const saveB = this.doc.createElement('button');
      saveB.type = 'submit';
      saveB.className = 'dm-btn dm-btn-primary';
      saveB.textContent = this.t('save');
      const cancelB = this.doc.createElement('button');
      cancelB.type = 'button';
      cancelB.className = 'dm-btn';
      cancelB.textContent = this.t('cancel');
      cancelB.addEventListener('click', closeForm);
      btns.append(saveB, cancelB);
      form.append(nameIn, addrIn, descIn, btns);
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        if (!addrIn.value.trim()) return;
        this.adapter.saveFavorite({
          name: nameIn.value.trim() || addrIn.value.trim(),
          address: addrIn.value.trim(),
          description: descIn.value.trim(),
        });
        closeForm();
      });
      wrap.append(form);
    }

    const gridHost = this.doc.createElement('div');
    gridHost.id = 'dm-sites-grid-host';
    wrap.append(gridHost);
    this.populateSitesGrid(gridHost);
  }

  private renderSitesGridOnly(): void {
    const host = this.bodyEl.querySelector<HTMLElement>('#dm-sites-grid-host');
    if (host) this.populateSitesGrid(host);
  }

  private cardContext(): CardContext {
    return {
      doc: this.doc, adapter: this.adapter,
      t: key => this.t(key), makePill: (label, kind) => this.makePill(label, kind),
      formatPlayersCount: count => this.formatPlayersCount(count),
      setIcon: (el, svg) => this.setIcon(el, svg),
      openAuthModal: address => this.openAuthModal(address),
      launch: (opts, refresh) => this.launchOrRefresh(opts, refresh),
      isLaunching: station => this.isAddressLaunching(station.httpBase || station.address),
      select: (station, pin) => {
        this.selectedAddress = station.httpBase || station.address;
        if (pin) {
          this.heroUserPinned = true;
          this.renderBody();
        }
      },
    };
  }

  private populateSitesGrid(host: HTMLElement, stations = this.buildUnifiedStations()): void {
    const q = this.sitesSearch.trim().toLowerCase();
    const filtered = filterStations(stations, this.sitesFilter, q, { showAdult: !this.isAdultBlocked() && this.showAdult });

    if (filtered.length === 0) {
      host.replaceChildren();
      if (!q && this.sitesFilter === 'all' && (this.state.directory.loading || this.state.directory.error)) return;
      const empty = this.doc.createElement('div');
      empty.className = 'dm-empty';
      if (this.sitesFilter === 'byond' && !q) {
        empty.textContent = this.t(this.state.byondHub?.loading ? 'byondHubLoading' : 'byondHubEmpty');
      } else {
        empty.textContent = this.t('noStations');
      }
      host.append(empty);
      return;
    }

    let grid = host.querySelector<HTMLElement>('.dm-station-grid');
    if (!grid) {
      grid = this.doc.createElement('div');
      grid.className = 'dm-station-grid';
      host.replaceChildren(grid);
    }
    syncStationCards(grid, filtered, this.selectedAddress, this.cardContext());
  }

  /* ==================== WORKSHOP SUB-VIEW PANELS (Local World + Operator Fleet) ==================== */
  private buildStudioSubViewBar(title: string, statusPill?: HTMLElement | null): HTMLElement {
    const bar = this.doc.createElement('div');
    bar.className = 'dm-studio-subview-bar';
    bar.id = 'dm-studio-subview-bar';

    const backBtn = this.doc.createElement('button');
    backBtn.id = 'dm-studio-subview-back';
    backBtn.type = 'button';
    backBtn.className = 'dm-btn dm-btn-sm';
    backBtn.textContent = this.t('embedBackStudio');
    backBtn.addEventListener('click', () => {
      this.studioSubView = 'hub';
      this.renderBody();
    });

    const sep = this.doc.createElement('span');
    sep.className = 'dm-crumb-sep';
    sep.setAttribute('aria-hidden', 'true');
    sep.textContent = '/';

    const titleEl = this.doc.createElement('span');
    titleEl.className = 'dm-studio-subview-title';
    titleEl.textContent = title;

    bar.append(backBtn, sep, titleEl);
    if (statusPill) bar.append(statusPill);
    return bar;
  }

  private buildLocalWorldCard(): HTMLElement {
    // Panel A: Local Worlds & .dme Runner
    const localCard = this.doc.createElement('section');
    localCard.className = 'dm-card';
    localCard.id = 'dm-host-local';
    localCard.style.display = 'flex';
    localCard.style.flexDirection = 'column';
    localCard.style.gap = '12px';

    const lHead = this.doc.createElement('div');
    lHead.className = 'dm-sec-head';
    const lHeadText = this.doc.createElement('div');
    const lTitle = this.doc.createElement('h2');
    lTitle.className = 'dm-sec-title';
    lTitle.textContent = this.t('localTitle');
    const lSub = this.doc.createElement('p');
    lSub.className = 'dm-sec-sub';
    lSub.textContent = this.t('localDesc');
    lHeadText.append(lTitle, lSub);
    const localQuickBtn = this.doc.createElement('button');
    localQuickBtn.type = 'button';
    localQuickBtn.className = 'dm-btn dm-btn-sm';
    localQuickBtn.textContent = this.t('localhostConnect');
    localQuickBtn.addEventListener('click', () => {
      this.adapter.launchGame({ address: `http://127.0.0.1:${this.localPort}`, title: 'Localhost' });
    });
    lHead.append(lHeadText, localQuickBtn);
    localCard.append(lHead);

    if (this.adapter.mode === 'native') {
      if (this.state.local.runningDme) {
        const running = this.state.local.runningDme;
        const banner = this.doc.createElement('div');
        banner.className = 'dm-running-banner';
        const info = this.doc.createElement('div');
        const bTitle = this.doc.createElement('strong');
        bTitle.textContent = this.t('runningLocal');
        const bMeta = this.doc.createElement('div');
        bMeta.className = 'muted selectable';
        bMeta.style.fontSize = '11.5px';
        bMeta.style.fontFamily = 'var(--mono)';
        bMeta.textContent = `${running.path} · ${running.httpUrl}`;
        info.append(bTitle, bMeta);
        const rBtns = this.doc.createElement('div');
        rBtns.style.display = 'flex';
        rBtns.style.gap = '6px';
        const connB = this.doc.createElement('button');
        connB.type = 'button';
        connB.className = 'dm-btn dm-btn-primary dm-btn-sm';
        connB.textContent = this.t('play');
        connB.addEventListener('click', () => this.adapter.launchGame({ address: running.httpUrl, title: running.path }));
        const stopB = this.doc.createElement('button');
        stopB.type = 'button';
        stopB.className = 'dm-btn dm-btn-danger dm-btn-sm';
        stopB.textContent = this.t('stopServer');
        stopB.addEventListener('click', () => this.adapter.stopLocalDme());
        rBtns.append(connB, stopB);
        banner.append(info, rBtns);
        localCard.append(banner);
      }

      const dirRow = this.doc.createElement('div');
      dirRow.style.display = 'flex';
      dirRow.style.gap = '6px';
      dirRow.style.flexWrap = 'wrap';
      const dirInput = this.doc.createElement('input');
      dirInput.id = 'dm-local-dir-input';
      dirInput.className = 'dm-input';
      dirInput.style.flex = '1 1 200px';
      dirInput.placeholder = this.t('folderPh');
      dirInput.value = this.state.local.dir || '';
      dirInput.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') this.adapter.scanLocal({ dir: dirInput.value });
      });
      const browseDirBtn = this.doc.createElement('button');
      browseDirBtn.id = 'dm-local-dir-browse';
      browseDirBtn.type = 'button';
      browseDirBtn.className = 'dm-btn dm-btn-sm';
      const browseDirIco = this.doc.createElement('span');
      browseDirIco.style.display = 'inline-flex';
      this.setIcon(browseDirIco, ICONS.folder);
      const browseDirTxt = this.doc.createElement('span');
      browseDirTxt.textContent = this.t('browseFolder');
      browseDirBtn.append(browseDirIco, browseDirTxt);
      browseDirBtn.addEventListener('click', () => {
        this.adapter.pickPath?.({
          target: 'local_dir',
          kind: 'folder',
          initialDir: dirInput.value.trim() || this.state.local.dir || undefined,
        });
      });
      const localOptions = () => {
        const defines = this.localDefines.split(/\s+/).filter(Boolean);
        return {
          port: this.localPort,
          lenient: this.localLenient,
          ...(defines.length ? { defines } : {}),
        };
      };
      const pickDmeBtn = this.doc.createElement('button');
      pickDmeBtn.id = 'dm-local-dme-pick';
      pickDmeBtn.type = 'button';
      pickDmeBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      const pickDmeIco = this.doc.createElement('span');
      pickDmeIco.style.display = 'inline-flex';
      this.setIcon(pickDmeIco, ICONS.file);
      const pickDmeTxt = this.doc.createElement('span');
      pickDmeTxt.textContent = this.t('pickDmeFile');
      pickDmeBtn.append(pickDmeIco, pickDmeTxt);
      pickDmeBtn.addEventListener('click', () => {
        this.adapter.pickPath?.({
          target: 'local_dme',
          kind: 'dme',
          initialDir: dirInput.value.trim() || this.state.local.dir || undefined,
          ...localOptions(),
        });
      });
      const upBtn = this.doc.createElement('button');
      upBtn.type = 'button';
      upBtn.className = 'dm-btn dm-btn-sm';
      upBtn.textContent = '↑';
      upBtn.title = this.t('upDir');
      upBtn.addEventListener('click', () => this.adapter.scanLocal({ dir: dirInput.value, parent: true }));
      const scanBtn = this.doc.createElement('button');
      scanBtn.type = 'button';
      scanBtn.className = 'dm-btn dm-btn-sm';
      scanBtn.textContent = this.t('scanDir');
      scanBtn.addEventListener('click', () => this.adapter.scanLocal({ dir: dirInput.value }));
      dirRow.append(dirInput, browseDirBtn, pickDmeBtn, upBtn, scanBtn);

      const optRow = this.doc.createElement('div');
      optRow.style.display = 'flex';
      optRow.style.flexWrap = 'wrap';
      optRow.style.alignItems = 'center';
      optRow.style.gap = '10px';
      optRow.style.fontSize = '12px';
      const portLbl = this.doc.createElement('label');
      portLbl.style.display = 'inline-flex';
      portLbl.style.alignItems = 'center';
      portLbl.style.gap = '6px';
      portLbl.textContent = 'HTTP Port';
      const portIn = this.doc.createElement('input');
      portIn.type = 'number';
      portIn.className = 'dm-input';
      portIn.style.width = '84px';
      portIn.style.height = '26px';
      portIn.value = String(this.localPort);
      portIn.addEventListener('change', () => {
        const n = Number(portIn.value);
        if (Number.isFinite(n) && n >= 1024 && n <= 65535) this.localPort = n;
      });
      portLbl.append(portIn);

      const lenLbl = this.doc.createElement('label');
      lenLbl.style.display = 'inline-flex';
      lenLbl.style.alignItems = 'center';
      lenLbl.style.gap = '5px';
      const lenChk = this.doc.createElement('input');
      lenChk.type = 'checkbox';
      lenChk.checked = this.localLenient;
      lenChk.addEventListener('change', () => { this.localLenient = lenChk.checked; });
      lenLbl.append(lenChk, this.t('lenientFlag'));
      const definesLbl = this.doc.createElement('label');
      definesLbl.style.display = 'inline-flex';
      definesLbl.style.alignItems = 'center';
      definesLbl.style.gap = '6px';
      definesLbl.title = this.t('localDefinesHint');
      const definesIn = this.doc.createElement('input');
      definesIn.id = 'dm-local-defines';
      definesIn.type = 'text';
      definesIn.className = 'dm-input';
      definesIn.style.width = '160px';
      definesIn.style.height = '26px';
      definesIn.spellcheck = false;
      definesIn.placeholder = 'CBT DEBUG=1';
      definesIn.value = this.localDefines;
      definesIn.addEventListener('input', () => { this.localDefines = definesIn.value; });
      definesLbl.append('-D', definesIn);
      optRow.append(portLbl, lenLbl, definesLbl);

      localCard.append(dirRow, optRow);

      if (this.state.local.error) {
        const err = this.doc.createElement('div');
        err.className = 'dm-feedback-box err';
        err.textContent = this.state.local.error;
        localCard.append(err);
      }

      const fileList = this.doc.createElement('div');
      fileList.className = 'dm-file-list';
      if ((this.state.local.entries ?? []).length === 0) {
        const e = this.doc.createElement('div');
        e.className = 'dm-empty';
        e.textContent = this.t('scanDir');
        fileList.append(e);
      } else {
        for (const entry of this.state.local.entries) {
          const row = this.doc.createElement('div');
          row.className = 'dm-file-row';
          if (entry.isDir) {
            const btn = this.doc.createElement('button');
            btn.type = 'button';
            btn.className = 'dm-file-dir-btn';
            const ico = this.doc.createElement('span');
            ico.style.display = 'inline-flex';
            this.setIcon(ico, ICONS.folder);
            const txt = this.doc.createElement('span');
            txt.textContent = entry.name;
            btn.append(ico, txt);
            btn.addEventListener('click', () => this.adapter.scanLocal({ dir: entry.path }));
            row.append(btn);
          } else {
            const nameWrap = this.doc.createElement('span');
            nameWrap.className = 'dm-file-name';
            const ico = this.doc.createElement('span');
            ico.style.display = 'inline-flex';
            this.setIcon(ico, ICONS.file);
            const txt = this.doc.createElement('span');
            txt.textContent = entry.name;
            nameWrap.append(ico, txt);
            const runB = this.doc.createElement('button');
            runB.type = 'button';
            runB.className = 'dm-btn dm-btn-primary dm-btn-sm';
            runB.textContent = this.t('runDme');
            runB.addEventListener('click', () => this.adapter.runLocalDme({
              dmePath: entry.path,
              ...localOptions(),
            }));
            row.append(nameWrap, runB);
          }
          fileList.append(row);
        }
      }
      localCard.append(fileList);
    } else {
      const hint = this.doc.createElement('p');
      hint.className = 'muted';
      hint.style.margin = '0';
      hint.textContent = this.t('localWebHint');
      const code = this.doc.createElement('code');
      code.className = 'dm-feedback-box selectable';
      code.style.fontFamily = 'var(--mono)';
      code.textContent = 'dmrun run path/to/world.dme --lenient --http 8380';
      localCard.append(hint, code);
    }
    return localCard;
  }

  private buildHostFleetCard(): HTMLElement {
    // Panel B: Operator Console & Fleet (Local / Remote VPS)
    const fleetCard = this.doc.createElement('section');
    fleetCard.className = 'dm-card';
    fleetCard.id = 'dm-host-fleet';
    fleetCard.style.display = 'flex';
    fleetCard.style.flexDirection = 'column';
    fleetCard.style.gap = '12px';

    const fHead = this.doc.createElement('div');
    fHead.className = 'dm-sec-head';
    const fHeadText = this.doc.createElement('div');
    const fTitle = this.doc.createElement('h2');
    fTitle.className = 'dm-sec-title';
    fTitle.textContent = this.t('hostFleetTitle');
    const fSub = this.doc.createElement('p');
    fSub.className = 'dm-sec-sub';
    fSub.textContent = this.t('hostFleetDesc');
    fHeadText.append(fTitle, fSub);

    const openOpBtn = this.doc.createElement('button');
    openOpBtn.id = 'dm-open-operator';
    openOpBtn.type = 'button';
    openOpBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    openOpBtn.textContent = this.t('openConsole');
    openOpBtn.addEventListener('click', () => {
      this.launchStudioFromWorkshop('operator');
    });
    fHead.append(fHeadText, openOpBtn);
    fleetCard.append(fHead);

    const isRemote = this.adapter.mode === 'web' || this.hostFleetRemote;
    if (this.adapter.mode === 'native') {
      const modeSeg = this.doc.createElement('div');
      modeSeg.className = 'dm-seg';
      modeSeg.style.alignSelf = 'flex-start';
      const localBtn = this.doc.createElement('button');
      localBtn.type = 'button';
      localBtn.setAttribute('aria-pressed', String(!this.hostFleetRemote));
      localBtn.textContent = this.t('fleetLocal');
      localBtn.addEventListener('click', () => {
        this.hostFleetRemote = false;
        this.adapter.refreshStudio({ workspace: this.workspaceInput || this.state.studio.workspace, remote: false });
        this.renderBody();
      });
      const remoteBtn = this.doc.createElement('button');
      remoteBtn.type = 'button';
      remoteBtn.setAttribute('aria-pressed', String(this.hostFleetRemote));
      remoteBtn.textContent = this.t('fleetRemote');
      remoteBtn.addEventListener('click', () => {
        this.hostFleetRemote = true;
        this.renderBody();
      });
      modeSeg.append(localBtn, remoteBtn);
      fleetCard.append(modeSeg);
    }

    if (isRemote) {
      const triggerRemoteRefresh = () => {
        const rawUrl = this.remoteStudioUrl.trim();
        let cleanUrl = rawUrl;
        let cleanToken = this.remoteStudioToken.trim();
        if (rawUrl) {
          try {
            const candidate = /^[a-z][a-z0-9+.-]*:\/\//i.test(rawUrl)
              ? rawUrl
              : (/^(localhost|127\.0\.0\.1|\[::1\]|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/i.test(rawUrl)
                ? `http://${rawUrl}` : `https://${rawUrl}`);
            const parsed = new URL(candidate);
            if (!cleanToken) {
              const qTok = parsed.searchParams.get('token')?.trim();
              if (qTok) {
                cleanToken = qTok;
                this.remoteStudioToken = qTok;
                tokIn.value = qTok;
              }
            }
            const normalized = normalizeHttpBase(candidate);
            if (normalized) {
              cleanUrl = normalized;
              this.remoteStudioUrl = normalized;
              urlIn.value = normalized;
            }
          } catch { /* let host surface parse error */ }
        }
        this.adapter.refreshStudio({
          remote: true,
          remoteUrl: cleanUrl,
          remoteToken: cleanToken || undefined,
        });
      };
      const rRow = this.doc.createElement('div');
      rRow.style.display = 'flex';
      rRow.style.gap = '6px';
      rRow.style.flexWrap = 'wrap';
      const urlIn = this.doc.createElement('input');
      urlIn.className = 'dm-input';
      urlIn.style.flex = '1 1 220px';
      urlIn.placeholder = this.t('remoteUrlPh');
      urlIn.value = this.remoteStudioUrl;
      urlIn.addEventListener('input', () => { this.remoteStudioUrl = urlIn.value; });
      urlIn.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') { e.preventDefault(); triggerRemoteRefresh(); }
      });
      const tokIn = this.doc.createElement('input');
      tokIn.type = 'password';
      tokIn.className = 'dm-input';
      tokIn.style.flex = '1 1 160px';
      tokIn.placeholder = this.t('remoteTokenPh');
      tokIn.value = this.remoteStudioToken;
      tokIn.addEventListener('input', () => { this.remoteStudioToken = tokIn.value; });
      tokIn.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') { e.preventDefault(); triggerRemoteRefresh(); }
      });
      const refB = this.doc.createElement('button');
      refB.type = 'button';
      refB.className = 'dm-btn dm-btn-sm';
      refB.textContent = this.t('refresh');
      refB.addEventListener('click', triggerRemoteRefresh);
      rRow.append(urlIn, tokIn, refB);
      const hintEl = this.doc.createElement('div');
      hintEl.className = 'muted';
      hintEl.style.fontSize = '12px';
      hintEl.style.lineHeight = '1.45';
      hintEl.textContent = this.t('remoteStudioHint');
      fleetCard.append(rRow, hintEl);
    }

    if (this.state.studio.fleet.error) {
      const err = this.doc.createElement('div');
      err.className = 'dm-feedback-box err';
      err.textContent = this.state.studio.fleet.error;
      fleetCard.append(err);
    }

    const fleetList = this.doc.createElement('div');
    fleetList.className = 'dm-fleet-list';
    const instances = this.state.studio.fleet.instances ?? [];
    if (instances.length === 0) {
      const empty = this.doc.createElement('div');
      empty.className = 'dm-empty';
      empty.textContent = this.t('noFleet');
      fleetList.append(empty);
    } else {
      for (const inst of instances) {
        const item = this.doc.createElement('div');
        item.className = 'dm-fleet-item';
        const left = this.doc.createElement('div');
        left.style.display = 'flex';
        left.style.flexDirection = 'column';
        left.style.gap = '4px';
        const row1 = this.doc.createElement('div');
        row1.style.display = 'flex';
        row1.style.alignItems = 'center';
        row1.style.gap = '7px';
        const nm = this.doc.createElement('strong');
        nm.textContent = inst.name;
        row1.append(this.makeStatusPill(inst.online), nm);
        if (inst.branch) row1.append(this.makePill(`${inst.branch}${inst.commit ? `@${inst.commit.slice(0, 7)}` : ''}`, 'mono'));
        if (inst.activeTestMerges && inst.activeTestMerges > 0) {
          row1.append(this.makePill(`PR×${inst.activeTestMerges}`, 'accent'));
        }
        const row2 = this.doc.createElement('div');
        row2.className = 'muted mono';
        row2.style.fontSize = '11.5px';
        row2.textContent = `:${inst.httpPort} · ${inst.players} ${this.t('players')} · ${inst.state}`;
        left.append(row1, row2);

        const acts = this.doc.createElement('div');
        acts.style.display = 'flex';
        acts.style.alignItems = 'center';
        acts.style.gap = '6px';
        acts.style.flexWrap = 'wrap';

        const isRunning = Boolean(inst.online || String(inst.state || '').toLowerCase() === 'running');
        if (isRunning) {
          const buildB = this.doc.createElement('button');
          buildB.type = 'button';
          buildB.className = 'dm-btn dm-btn-sm';
          buildB.dataset.fleetWorldBuilder = inst.id || inst.name;
          buildB.textContent = this.t('fleetWorldBuilder');
          buildB.addEventListener('click', () => {
            this.launchStudioFromWorkshop('world', {
              targetView: 'atelier',
              instanceId: inst.id,
            });
          });
          acts.append(buildB);
        }

        const playB = this.doc.createElement('button');
        playB.type = 'button';
        playB.className = 'dm-btn dm-btn-primary dm-btn-sm';
        playB.textContent = this.t('play');
        playB.addEventListener('click', () => this.adapter.launchGame({ address: inst.connectUrl, title: inst.name }));
        acts.append(playB);
        item.append(left, acts);
        fleetList.append(item);
      }
    }
    fleetCard.append(fleetList);
    if (this.adapter.mode === 'native') {
      fleetCard.append(this.buildHostCkeyNotice());
    }
    return fleetCard;
  }

  /* ==================== TAB 3: WORKSHOP (Local World + Operator + DMI / GAGS / DMM / Dev Cards) ==================== */
  private renderStudioTab(wrap: HTMLElement): void {
    if (this.studioSubView === 'local') {
      const runningPill = this.state.local.runningDme ? this.makePill(this.t('runningShort'), 'ok') : null;
      wrap.append(this.buildStudioSubViewBar(this.t('localCardTitle'), runningPill));
      wrap.append(this.buildLocalWorldCard());
      return;
    }

    if (this.studioSubView === 'host') {
      const count = (this.state.studio.fleet.instances ?? []).length;
      const countPill = count > 0
        ? this.makePill(this.t('fleetCountLabel').replace('{n}', String(count)), 'accent mono')
        : null;
      wrap.append(this.buildStudioSubViewBar(this.t('hostCardTitle'), countPill));
      wrap.append(this.buildHostFleetCard());
      return;
    }

    const st = this.state.studio;

    const topCard = this.doc.createElement('section');
    topCard.className = 'dm-card';
    topCard.id = 'dm-studio-header';
    topCard.style.display = 'flex';
    topCard.style.flexDirection = 'column';
    topCard.style.gap = '12px';

    const head = this.doc.createElement('div');
    head.className = 'dm-sec-head';
    const hLeft = this.doc.createElement('div');
    const hTitle = this.doc.createElement('h2');
    hTitle.className = 'dm-sec-title';
    hTitle.textContent = this.t('studioTitle');
    const hSub = this.doc.createElement('p');
    hSub.className = 'dm-sec-sub';
    hSub.textContent = this.t('studioDesc');
    hLeft.append(hTitle, hSub);

    const badge = this.doc.createElement('span');
    if (this.adapter.mode === 'native') {
      if (this.hostFleetRemote) {
        badge.className = this.remoteStudioUrl.trim() ? 'dm-pill accent mono' : 'dm-pill warn';
        badge.textContent = this.remoteStudioUrl.trim() ? hostOf(this.remoteStudioUrl) : this.t('studioRemoteNotConfigured');
      } else {
        const ready = st.engineAvailable && st.studioDistAvailable;
        badge.className = ready ? 'dm-pill ok' : 'dm-pill warn';
        badge.textContent = this.t(ready ? 'engineReady' : 'engineMissing');
        if (st.enginePath) badge.title = st.enginePath;
      }
    } else {
      badge.className = 'dm-pill accent';
      badge.textContent = this.t('fleetRemote');
    }
    head.append(hLeft, badge);
    topCard.append(head);

    if (this.adapter.mode === 'native') {
      // Unified Local / Remote Studio Target Bar (synced 1:1 with Operator Console's hostFleetRemote)
      const targetBar = this.doc.createElement('div');
      targetBar.id = 'dm-studio-target-bar';
      targetBar.style.display = 'flex';
      targetBar.style.alignItems = 'center';
      targetBar.style.justifyContent = 'space-between';
      targetBar.style.gap = '10px';
      targetBar.style.flexWrap = 'wrap';

      const targetLeft = this.doc.createElement('div');
      targetLeft.style.display = 'flex';
      targetLeft.style.alignItems = 'center';
      targetLeft.style.gap = '8px';
      targetLeft.style.flexWrap = 'wrap';

      const modeSeg = this.doc.createElement('div');
      modeSeg.id = 'dm-studio-mode-seg';
      modeSeg.className = 'dm-seg';

      const localModeBtn = this.doc.createElement('button');
      localModeBtn.type = 'button';
      localModeBtn.dataset.studioMode = 'local';
      localModeBtn.setAttribute('aria-pressed', String(!this.hostFleetRemote));
      localModeBtn.textContent = this.t('studioModeLocal');
      localModeBtn.addEventListener('click', () => {
        this.hostFleetRemote = false;
        this.studioRemoteConfigOpen = false;
        this.adapter.refreshStudio({ workspace: this.workspaceInput || st.workspace, remote: false });
        this.renderBody();
      });

      const remoteModeBtn = this.doc.createElement('button');
      remoteModeBtn.type = 'button';
      remoteModeBtn.dataset.studioMode = 'remote';
      remoteModeBtn.setAttribute('aria-pressed', String(this.hostFleetRemote));
      remoteModeBtn.textContent = this.t('studioModeRemote');
      remoteModeBtn.addEventListener('click', () => {
        this.hostFleetRemote = true;
        if (!this.remoteStudioUrl.trim()) {
          this.studioRemoteConfigOpen = true;
        } else {
          const { cleanUrl, cleanToken } = this.resolveNormalizedRemoteStudio();
          this.adapter.refreshStudio({
            remote: true,
            remoteUrl: cleanUrl,
            remoteToken: cleanToken || undefined,
          });
        }
        this.renderBody();
      });
      modeSeg.append(localModeBtn, remoteModeBtn);
      targetLeft.append(modeSeg);

      if (this.hostFleetRemote) {
        const hasRemoteUrl = Boolean(this.remoteStudioUrl.trim());
        const hostPill = this.makePill(
          hasRemoteUrl ? hostOf(this.remoteStudioUrl) : this.t('studioRemoteNotConfigured'),
          hasRemoteUrl ? 'mono accent' : 'warn',
        );
        hostPill.id = 'dm-studio-remote-host';
        targetLeft.append(hostPill);

        if (hasRemoteUrl) {
          let statusLabel: string;
          let statusKind: 'ok' | 'warn' | 'bad';
          if (st.fleet.loading && st.fleet.remote) {
            statusLabel = this.t('studioRemoteConnecting');
            statusKind = 'warn';
          } else if (st.fleet.error && st.fleet.remote) {
            statusLabel = this.t('studioRemoteError');
            statusKind = 'bad';
          } else if (st.fleet.remote) {
            statusLabel = this.t('studioRemoteConnected').replace('{n}', String((st.fleet.instances ?? []).length));
            statusKind = 'ok';
          } else {
            statusLabel = this.t('studioRemoteReady');
            statusKind = 'ok';
          }
          const statusPill = this.makePill(statusLabel, statusKind);
          statusPill.id = 'dm-studio-remote-status';
          if (st.fleet.error && st.fleet.remote) statusPill.title = st.fleet.error;
          targetLeft.append(statusPill);
        }

        const cfgBtn = this.doc.createElement('button');
        cfgBtn.id = 'dm-studio-remote-edit';
        cfgBtn.type = 'button';
        cfgBtn.className = 'dm-btn dm-btn-sm';
        cfgBtn.textContent = this.t('studioRemoteConfigure');
        cfgBtn.addEventListener('click', () => {
          this.studioRemoteConfigOpen = !this.studioRemoteConfigOpen;
          this.renderBody();
        });
        targetLeft.append(cfgBtn);

        if (!hasRemoteUrl) {
          const jumpHostBtn = this.doc.createElement('button');
          jumpHostBtn.id = 'dm-studio-remote-host-cfg';
          jumpHostBtn.type = 'button';
          jumpHostBtn.className = 'dm-btn dm-btn-sm';
          jumpHostBtn.textContent = this.t('studioRemoteOpenHostCfg');
          jumpHostBtn.addEventListener('click', () => this.openStudioSubView('host'));
          targetLeft.append(jumpHostBtn);
        }
      }

      const quickViews = this.doc.createElement('div');
      quickViews.style.display = 'flex';
      quickViews.style.alignItems = 'center';
      quickViews.style.gap = '6px';
      quickViews.style.flexWrap = 'wrap';
      for (const qv of [
        { view: 'overview' as const, key: 'studioNavOverview' as CopyKey },
        { view: 'access' as const, key: 'studioNavAccess' as CopyKey },
      ]) {
        const qb = this.doc.createElement('button');
        qb.type = 'button';
        qb.className = 'dm-btn dm-btn-sm';
        qb.dataset.studioQuickView = qv.view;
        qb.textContent = this.t(qv.key);
        qb.addEventListener('click', () => this.launchStudioFromWorkshop('developer', { targetView: qv.view }));
        quickViews.append(qb);
      }

      targetBar.append(targetLeft, quickViews);
      topCard.append(targetBar);

      if (this.hostFleetRemote) {
        if (this.studioRemoteConfigOpen || !this.remoteStudioUrl.trim()) {
          const triggerWorkshopRemoteConnect = () => {
            const { cleanUrl, cleanToken } = this.resolveNormalizedRemoteStudio();
            urlIn.value = cleanUrl;
            if (cleanToken) tokIn.value = cleanToken;
            this.adapter.refreshStudio({
              remote: true,
              remoteUrl: cleanUrl,
              remoteToken: cleanToken || undefined,
            });
            if (cleanUrl) this.studioRemoteConfigOpen = false;
            this.renderBody();
          };
          const rRow = this.doc.createElement('div');
          rRow.style.display = 'flex';
          rRow.style.gap = '6px';
          rRow.style.flexWrap = 'wrap';
          const urlIn = this.doc.createElement('input');
          urlIn.id = 'dm-studio-remote-url';
          urlIn.className = 'dm-input';
          urlIn.style.flex = '1 1 220px';
          urlIn.placeholder = this.t('remoteUrlPh');
          urlIn.value = this.remoteStudioUrl;
          urlIn.addEventListener('input', () => { this.remoteStudioUrl = urlIn.value; });
          urlIn.addEventListener('keydown', (e) => {
            if (e.key === 'Enter') { e.preventDefault(); triggerWorkshopRemoteConnect(); }
          });
          const tokIn = this.doc.createElement('input');
          tokIn.id = 'dm-studio-remote-token';
          tokIn.type = 'password';
          tokIn.className = 'dm-input';
          tokIn.style.flex = '1 1 160px';
          tokIn.placeholder = this.t('remoteTokenPh');
          tokIn.value = this.remoteStudioToken;
          tokIn.addEventListener('input', () => { this.remoteStudioToken = tokIn.value; });
          tokIn.addEventListener('keydown', (e) => {
            if (e.key === 'Enter') { e.preventDefault(); triggerWorkshopRemoteConnect(); }
          });
          const connB = this.doc.createElement('button');
          connB.id = 'dm-studio-remote-connect';
          connB.type = 'button';
          connB.className = 'dm-btn dm-btn-primary dm-btn-sm';
          connB.textContent = this.t('studioRemoteConnect');
          connB.addEventListener('click', triggerWorkshopRemoteConnect);
          rRow.append(urlIn, tokIn, connB);
          const hintEl = this.doc.createElement('div');
          hintEl.className = 'muted';
          hintEl.style.fontSize = '12px';
          hintEl.style.lineHeight = '1.45';
          hintEl.textContent = this.t('remoteStudioHint');
          topCard.append(rRow, hintEl);
        }
        if (st.fleet.remote && st.fleet.error) {
          const err = this.doc.createElement('div');
          err.className = 'dm-feedback-box err';
          err.textContent = st.fleet.error;
          topCard.append(err);
        }
      } else {
        if (!st.engineAvailable || !st.studioDistAvailable) {
          const hint = this.doc.createElement('div');
          hint.className = 'dm-feedback-box';
          hint.textContent = this.t('engineMissingHint');
          topCard.append(hint);
        }

        const wsRow = this.doc.createElement('div');
        wsRow.style.display = 'flex';
        wsRow.style.gap = '8px';
        wsRow.style.flexWrap = 'wrap';
        const wsIn = this.doc.createElement('input');
        wsIn.id = 'dm-studio-workspace';
        wsIn.className = 'dm-input';
        wsIn.style.flex = '1 1 260px';
        wsIn.placeholder = this.t('workspacePh');
        wsIn.value = this.workspaceInput || st.workspace || '';
        wsIn.addEventListener('input', () => { this.workspaceInput = wsIn.value; });
        const browseWsBtn = this.doc.createElement('button');
        browseWsBtn.id = 'dm-studio-workspace-browse';
        browseWsBtn.type = 'button';
        browseWsBtn.className = 'dm-btn';
        const browseWsIco = this.doc.createElement('span');
        browseWsIco.style.display = 'inline-flex';
        this.setIcon(browseWsIco, ICONS.folder);
        const browseWsTxt = this.doc.createElement('span');
        browseWsTxt.textContent = this.t('browseFolder');
        browseWsBtn.append(browseWsIco, browseWsTxt);
        browseWsBtn.addEventListener('click', () => {
          this.adapter.pickPath?.({
            target: 'studio_workspace',
            kind: 'folder',
            initialDir: wsIn.value.trim() || st.workspace || undefined,
          });
        });
        const scanB = this.doc.createElement('button');
        scanB.type = 'button';
        scanB.className = 'dm-btn';
        scanB.textContent = this.t('scanDir');
        scanB.addEventListener('click', () => this.adapter.refreshStudio({ workspace: wsIn.value }));
        wsRow.append(wsIn, browseWsBtn, scanB);
        topCard.append(wsRow);

        if ((st.detectedWorkspaces ?? []).length > 0) {
          const chips = this.doc.createElement('div');
          chips.className = 'dm-recent-chips';
          for (const ws of st.detectedWorkspaces) {
            const b = this.doc.createElement('button');
            b.type = 'button';
            b.className = 'dm-chip-btn';
            b.textContent = ws.label;
            b.title = ws.path;
            b.addEventListener('click', () => {
              this.workspaceInput = ws.path;
              this.adapter.refreshStudio({ workspace: ws.path });
              this.renderBody();
            });
            chips.append(b);
          }
          topCard.append(chips);
        }

        if (st.assetCounts) {
          const counts = st.assetCounts;
          const plus = counts.truncated ? '+' : '';
          const pills = this.doc.createElement('div');
          pills.className = 'dm-station-tags';
          pills.append(
            this.makePill(`.dmi ${counts.dmi}${plus}`, 'mono'),
            this.makePill(`.dmm ${counts.dmm}${plus}`, 'mono'),
            this.makePill(`.dme ${counts.dme}${plus}`, 'mono'),
            this.makePill(`GAGS ${counts.gags}${plus}`, 'mono'),
          );
          topCard.append(pills);
        }
      }
    } else {
      const rRow = this.doc.createElement('div');
      rRow.style.display = 'flex';
      rRow.style.gap = '8px';
      rRow.style.flexWrap = 'wrap';
      const urlIn = this.doc.createElement('input');
      urlIn.className = 'dm-input';
      urlIn.style.flex = '1 1 260px';
      urlIn.placeholder = this.t('remoteUrlPh');
      urlIn.value = this.remoteStudioUrl;
      urlIn.addEventListener('input', () => { this.remoteStudioUrl = urlIn.value; });
      rRow.append(urlIn);
      topCard.append(rRow);
    }

    wrap.append(topCard);

    // Workshop tools: World Builder + Local Worlds + Operator Console + DMI + GAGS + DMM + Developer
    const grid = this.doc.createElement('div');
    grid.className = 'dm-atelier-grid';

    const counts = st.assetCounts;
    const plus = counts?.truncated ? '+' : '';
    const fleetCount = (st.fleet.instances ?? []).length;

    const makeCardHead = (iconSvg: string, pill?: HTMLElement | null): HTMLElement => {
      const row = this.doc.createElement('div');
      row.className = 'dm-atelier-card-head';
      const ico = this.doc.createElement('div');
      ico.className = 'dm-atelier-icon';
      this.setIcon(ico, iconSvg);
      row.append(ico);
      if (pill) row.append(pill);
      return row;
    };

    // Card 1: Local Worlds (in-app native runner)
    {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = 'local';
      const pill = this.state.local.runningDme
        ? this.makePill(this.t('runningShort'), 'ok')
        : counts
          ? this.makePill(`.dme ${counts.dme}${plus}`, 'mono')
          : null;
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t('localCardTitle');
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t('localDesc');
      const launch = this.doc.createElement('button');
      launch.type = 'button';
      launch.dataset.studioOpenCard = 'local';
      launch.className = 'dm-btn dm-btn-primary dm-btn-sm';
      launch.style.alignSelf = 'flex-start';
      launch.textContent = this.t('openTool');
      launch.addEventListener('click', () => this.openStudioSubView('local'));
      card.append(makeCardHead(ICONS.folder, pill), title, desc, launch);
      grid.append(card);
    }

    // Card 2: Operator Console (in-app native fleet console + Studio #operator)
    {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = 'host';
      const pill = fleetCount > 0
        ? this.makePill(this.t('fleetCountLabel').replace('{n}', String(fleetCount)), 'accent mono')
        : null;
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t('hostCardTitle');
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t('hostFleetDesc');
      const launch = this.doc.createElement('button');
      launch.type = 'button';
      launch.dataset.studioOpenCard = 'host';
      launch.className = 'dm-btn dm-btn-primary dm-btn-sm';
      launch.style.alignSelf = 'flex-start';
      launch.textContent = this.t('openTool');
      launch.addEventListener('click', () => this.openStudioSubView('host'));
      card.append(makeCardHead(ICONS.host, pill), title, desc, launch);
      grid.append(card);
    }

    // Built-in Studio Ateliers & Developer Workbench
    const ateliers: Array<{ persona: StudioPersona; title: CopyKey; desc: CopyKey; icon: string; pill?: HTMLElement | null }> = [
      { persona: 'world', title: 'toolWorldTitle', desc: 'toolWorldDesc', icon: ICONS.world },
      { persona: 'dmi', title: 'toolDmiTitle', desc: 'toolDmiDesc', icon: ICONS.sprite, pill: counts ? this.makePill(`.dmi ${counts.dmi}${plus}`, 'mono') : null },
      { persona: 'gags', title: 'toolGagsTitle', desc: 'toolGagsDesc', icon: ICONS.palette, pill: counts ? this.makePill(`GAGS ${counts.gags}${plus}`, 'mono') : null },
      { persona: 'dmm', title: 'toolDmmTitle', desc: 'toolDmmDesc', icon: ICONS.map, pill: counts ? this.makePill(`.dmm ${counts.dmm}${plus}`, 'mono') : null },
      { persona: 'developer', title: 'toolDevTitle', desc: 'toolDevDesc', icon: ICONS.studio },
    ];
    for (const item of ateliers) {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = item.persona;
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t(item.title);
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t(item.desc);
      const launch = this.doc.createElement('button');
      launch.type = 'button';
      launch.dataset.studioPersona = item.persona;
      launch.className = 'dm-btn dm-btn-primary dm-btn-sm';
      if (item.persona !== 'world') launch.style.alignSelf = 'flex-start';
      launch.textContent = this.t('openTool');
      launch.addEventListener('click', () => {
        this.launchStudioFromWorkshop(item.persona);
      });
      card.append(makeCardHead(item.icon, item.pill), title, desc, launch);
      if (item.persona === 'world') {
        launch.textContent = this.t('toolWorldOpen');
        grid.prepend(card);
      } else grid.append(card);
    }
    wrap.append(grid);

    if (st.vscodeExtPath) {
      const ext = this.doc.createElement('div');
      ext.className = 'dm-feedback-box selectable';
      ext.style.fontFamily = 'var(--mono)';
      ext.textContent = `${this.t('vscodeExt')}: ${st.vscodeExtPath}`;
      wrap.append(ext);
    }
  }

  /* ==================== MODALS (Station Dossier + Add Station + Auth + Quick Connect + Web Studio Launch) ==================== */
  private renderModal(): void {
    const active = this.doc.activeElement as HTMLElement | null;
    if (!this.modalBackEl.classList.contains('open')) {
      this.modalReturnFocus = active && this.root.contains(active) ? active : null;
    }
    const focused = active && this.modalBackEl.contains(active) ? active.id : '';
    this.modalBackEl.replaceChildren();
    this.refreshQuickList = undefined;
    if (this.confirmDiscardModal) this.renderConfirmDiscardModal(this.confirmDiscardModal);
    else if (this.quickOpen) this.renderQuickConnectModal();
    else if (this.dossierAddress !== null) this.renderDossierModal(this.dossierAddress);
    else if (this.addStationModalOpen) this.renderAddStationModal();
    else if (this.changelogModalOpen) this.renderChangelogModal();
    else if (this.byondLoginModalOpen) this.renderByondLoginModal();
    else if (this.studioModalPersona !== null) this.renderStudioModal(this.studioModalPersona);
    else if (this.authModalAddress !== null) this.renderAuthModal(this.authModalAddress);
    else return this.closeModals();
    this.modalBackEl.classList.add('open');
    this.modalBackEl.setAttribute('aria-hidden', 'false');
    const title = this.modalBackEl.querySelector('h3');
    if (title) {
      title.id ||= 'dm-dialog-title';
      this.modalBackEl.querySelector('[role=dialog]')?.setAttribute('aria-labelledby', title.id);
    }
    const focus = (focused ? this.doc.getElementById(focused) : null)
      ?? this.modalBackEl.querySelector<HTMLElement>('#dm-confirm-discard-cancel, #dm-hub-setup-key, #dm-auth-email, #dm-auth-modal .dm-btn-primary')
      ?? this.modalBackEl.querySelector<HTMLElement>('input:not([type=hidden]):enabled')
      ?? this.modalBackEl.querySelector<HTMLElement>('button:enabled');
    focus?.focus({ preventScroll: true });
  }

  private syncByondAccountHost(host: HTMLElement): void {
    host.replaceChildren();
    if (this.sitesFilter === 'byond') {
      host.hidden = false;
      host.append(this.buildByondAccountBar());
    } else {
      host.hidden = true;
    }
  }

  private buildByondAccountBar(): HTMLElement {
    const bar = this.doc.createElement('div');
    bar.id = 'dm-byond-account-bar';
    bar.className = 'dm-byond-account-bar';

    if (this.adapter.mode !== 'native') {
      const hint = this.doc.createElement('span');
      hint.className = 'dm-byond-account-status';
      hint.textContent = this.t('byondWebAccountHint');
      bar.append(hint);
      return bar;
    }

    const acct = this.state.byondAccount ?? { loggedIn: false, key: null, ckey: null, isMember: false };
    const statusWrap = this.doc.createElement('div');
    statusWrap.className = 'dm-byond-account-status-wrap';

    const statusText = this.doc.createElement('span');
    statusText.id = 'dm-byond-account-status';
    statusText.className = 'dm-byond-account-status';
    if (!acct.loggedIn || !acct.key) {
      statusText.textContent = this.t('byondAccountGuest');
    } else if (acct.isMember) {
      statusText.textContent = this.t('byondAccountMember').replace('{key}', acct.key);
      statusWrap.append(this.makePill('Member', 'ok'));
    } else {
      statusText.textContent = this.t('byondAccountNonMember').replace('{key}', acct.key);
    }
    statusWrap.prepend(statusText);

    const actions = this.doc.createElement('div');
    actions.className = 'dm-byond-account-actions';

    if (!acct.loggedIn || !acct.key) {
      const loginBtn = this.doc.createElement('button');
      loginBtn.id = 'dm-byond-login-open';
      loginBtn.type = 'button';
      loginBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      loginBtn.textContent = this.t('byondSignInBtn');
      loginBtn.addEventListener('click', () => {
        this.openByondLoginModal();
      });
      actions.append(loginBtn);
    } else {
      if (!acct.isMember) {
        const memBtn = this.doc.createElement('button');
        memBtn.id = 'dm-byond-become-member';
        memBtn.type = 'button';
        memBtn.className = 'dm-btn dm-btn-sm';
        memBtn.textContent = this.t('byondBecomeMemberBtn');
        memBtn.addEventListener('click', () => {
          this.adapter.openExternal('https://www.byond.com/membership');
        });
        actions.append(memBtn);
      }
      const refreshBtn = this.doc.createElement('button');
      refreshBtn.id = 'dm-byond-refresh-member';
      refreshBtn.type = 'button';
      refreshBtn.className = 'dm-btn dm-btn-sm';
      refreshBtn.textContent = this.t('byondRefreshMemberBtn');
      refreshBtn.addEventListener('click', () => {
        if (this.adapter.byondHubRefreshMember) {
          this.adapter.byondHubRefreshMember();
        } else {
          this.adapter.submitAuth({ kind: 'byond_hub_refresh_member' });
        }
      });
      const logoutBtn = this.doc.createElement('button');
      logoutBtn.id = 'dm-byond-logout';
      logoutBtn.type = 'button';
      logoutBtn.className = 'dm-btn dm-btn-sm';
      logoutBtn.textContent = this.t('byondSignOutBtn');
      logoutBtn.addEventListener('click', () => {
        if (this.adapter.byondHubLogout) {
          this.adapter.byondHubLogout();
        } else {
          this.adapter.submitAuth({ kind: 'byond_hub_logout' });
        }
      });
      actions.append(refreshBtn, logoutBtn);
    }

    bar.append(statusWrap, actions);
    return bar;
  }

  private renderByondLoginModal(): void {
    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card dm-byond-login-modal';
    card.id = 'dm-byond-login-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.id = 'dm-byond-login-title';
    h.textContent = this.t('byondLoginTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('form');
    body.className = 'dm-modal-body dm-byond-login-form';

    const note = this.doc.createElement('p');
    note.className = 'dm-byond-login-note';
    note.textContent = this.t('byondLoginPrivacy');

    const keyLabel = this.doc.createElement('label');
    keyLabel.className = 'dm-field-label';
    keyLabel.htmlFor = 'dm-byond-login-key';
    keyLabel.textContent = this.t('byondLoginKeyLabel');
    const keyInput = this.doc.createElement('input');
    keyInput.id = 'dm-byond-login-key';
    keyInput.type = 'text';
    keyInput.className = 'dm-input';
    keyInput.autocomplete = 'username';
    keyInput.placeholder = this.t('byondLoginKeyPh');
    keyInput.value = this.byondLoginKeyDraft;
    keyInput.disabled = this.byondLoginBusy;
    keyInput.addEventListener('input', () => {
      this.byondLoginKeyDraft = keyInput.value;
    });

    const pwLabel = this.doc.createElement('label');
    pwLabel.className = 'dm-field-label';
    pwLabel.htmlFor = 'dm-byond-login-password';
    pwLabel.textContent = this.t('byondLoginPasswordLabel');
    const pwInput = this.doc.createElement('input');
    pwInput.id = 'dm-byond-login-password';
    pwInput.type = 'password';
    pwInput.className = 'dm-input';
    pwInput.autocomplete = 'current-password';
    pwInput.placeholder = this.t('byondLoginPasswordPh');
    pwInput.disabled = this.byondLoginBusy;

    body.append(note, keyLabel, keyInput, pwLabel, pwInput);

    if (this.byondLoginError) {
      const errEl = this.doc.createElement('div');
      errEl.id = 'dm-byond-login-error';
      errEl.className = 'dm-auth-feedback is-error';
      errEl.setAttribute('role', 'alert');
      errEl.textContent = this.byondLoginError;
      body.append(errEl);
    } else if (this.byondLoginBusy) {
      const busyEl = this.doc.createElement('div');
      busyEl.id = 'dm-byond-login-status';
      busyEl.className = 'dm-auth-feedback';
      busyEl.setAttribute('role', 'status');
      busyEl.textContent = this.t('byondLoginWorking');
      body.append(busyEl);
    }

    const actions = this.doc.createElement('div');
    actions.className = 'dm-modal-actions';

    const cancelB = this.doc.createElement('button');
    cancelB.type = 'button';
    cancelB.className = 'dm-btn';
    cancelB.textContent = this.t('cancel');
    cancelB.disabled = this.byondLoginBusy;
    cancelB.addEventListener('click', () => this.closeModals());

    const submitB = this.doc.createElement('button');
    submitB.id = 'dm-byond-login-submit';
    submitB.type = 'submit';
    submitB.className = 'dm-btn dm-btn-primary';
    submitB.textContent = this.t(this.byondLoginBusy ? 'byondLoginWorking' : 'byondLoginSubmit');
    submitB.disabled = this.byondLoginBusy;
    actions.append(cancelB, submitB);
    body.append(actions);

    body.addEventListener('submit', (e) => {
      e.preventDefault();
      if (this.byondLoginBusy) return;
      const key = keyInput.value.trim();
      const password = pwInput.value;
      if (!key || !password) {
        this.byondLoginError = this.t('byondLoginEmptyErr');
        this.renderModal();
        return;
      }
      this.byondLoginKeyDraft = key;
      this.byondLoginBusy = true;
      this.byondLoginError = null;
      this.renderModal();
      if (this.adapter.byondHubLogin) {
        this.adapter.byondHubLogin({ key, password });
      } else {
        this.adapter.submitAuth({ kind: 'byond_hub_login', key, password });
      }
    });

    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderConfirmDiscardModal(modal: { message: string; onConfirm: () => void }): void {
    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card dm-confirm-modal';
    card.id = 'dm-confirm-discard-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');
    card.setAttribute('aria-describedby', 'dm-confirm-discard-message');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.id = 'dm-confirm-discard-title';
    h.textContent = this.t('toolWorldDiscardTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';

    const desc = this.doc.createElement('p');
    desc.id = 'dm-confirm-discard-message';
    desc.className = 'dm-confirm-modal-desc';
    desc.textContent = this.studioDiscardPrompt() || modal.message;

    const actions = this.doc.createElement('div');
    actions.className = 'dm-modal-actions';

    const cancelB = this.doc.createElement('button');
    cancelB.id = 'dm-confirm-discard-cancel';
    cancelB.type = 'button';
    cancelB.className = 'dm-btn';
    cancelB.textContent = this.t('toolWorldDiscardKeep');
    cancelB.addEventListener('click', () => this.closeModals());

    const confirmB = this.doc.createElement('button');
    confirmB.id = 'dm-confirm-discard-confirm';
    confirmB.type = 'button';
    confirmB.className = 'dm-btn dm-btn-danger';
    confirmB.textContent = this.t('toolWorldDiscardLeave');
    confirmB.addEventListener('click', () => {
      const action = modal.onConfirm;
      this.modalReturnFocus = null;
      this.closeModals(false);
      this.closeEmbeddedStudio({ force: true });
      action();
    });

    actions.append(cancelB, confirmB);
    body.append(desc, actions);
    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderChangelogModal(): void {
    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card dm-changelog-modal';
    card.id = 'dm-changelog-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const u = this.updaterState;
    const versionRaw = u?.latestVersion || this.releases.version || this.state.version || '';
    const verText = versionRaw && versionRaw !== 'latest'
      ? (versionRaw.startsWith('v') ? versionRaw : `v${versionRaw}`)
      : '';
    const notesMd = (u?.releaseNotes && u.releaseNotes.trim())
      || (this.releases.releaseNotes && this.releases.releaseNotes.trim())
      || '';

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const titleWrap = this.doc.createElement('div');
    titleWrap.className = 'dm-download-title-group';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('changelogTitle');
    titleWrap.append(h);
    if (verText) {
      const vp = this.doc.createElement('span');
      vp.className = 'dm-pill accent mono';
      vp.textContent = verText;
      titleWrap.append(vp);
    }
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(titleWrap, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';
    if (this.releases.publishedAt) {
      const pub = this.doc.createElement('div');
      pub.className = 'dm-changelog-date';
      pub.textContent = `${this.t('changelogPublishedAt')}${this.releases.publishedAt.slice(0, 10)}`;
      body.append(pub);
    }

    const mdWrap = this.doc.createElement('div');
    mdWrap.id = 'dm-changelog-modal-body';
    mdWrap.className = 'dm-changelog-body dm-changelog-modal-scroll dm-md-body';
    if (notesMd) {
      renderMarkdownInto(this.doc, mdWrap, selectLocalizedReleaseNotes(notesMd, this.locale));
    } else {
      const empty = this.doc.createElement('p');
      empty.className = 'dm-md-p';
      empty.textContent = this.t('changelogEmpty');
      mdWrap.append(empty);
    }
    body.append(mdWrap);

    const footer = this.doc.createElement('div');
    footer.className = 'dm-modal-actions';
    if (this.adapter.mode === 'native' && u?.status === 'available') {
      const installBtn = this.doc.createElement('button');
      installBtn.type = 'button';
      installBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      installBtn.textContent = this.t('updateNowBtn');
      installBtn.addEventListener('click', () => {
        this.closeModals();
        this.adapter.installUpdate?.();
      });
      footer.append(installBtn);
    }
    if (this.adapter.mode === 'native') {
      const settingsBtn = this.doc.createElement('button');
      settingsBtn.type = 'button';
      settingsBtn.className = 'dm-btn dm-btn-sm';
      settingsBtn.textContent = this.t('changelogOpenSettings');
      settingsBtn.addEventListener('click', () => {
        this.closeModals();
        if (this.options.onOpenSettings) this.options.onOpenSettings('update');
        else this.settingsOverlay?.open('update');
      });
      footer.append(settingsBtn);
    }
    const okBtn = this.doc.createElement('button');
    okBtn.type = 'button';
    okBtn.className = 'dm-btn dm-btn-sm';
    okBtn.textContent = this.t('winClose');
    okBtn.addEventListener('click', () => this.closeModals());
    footer.append(okBtn);
    body.append(footer);

    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderDossierModal(address: string): void {
    const stations = this.buildUnifiedStations();
    const norm = normalizeHttpBase(address) || address;
    const st = stations.find((s) => s.httpBase === norm || s.address === address) ?? null;
    if (!st) {
      this.closeModals();
      return;
    }

    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.id = 'dm-dossier-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('dossierTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';

    // Banner preview strip
    const bannerWrap = this.doc.createElement('div');
    bannerWrap.className = 'dm-dossier-banner';
    const defaultArt = defaultHeroStationArtUrl(this.adapter.mode);
    const artUrl = resolveHeroArtUrl({
      bannerUrl: st.bannerUrl,
      presetBanner: this.state.presetBrand?.heroBanner,
      mode: this.adapter.mode,
    });
    const img = this.doc.createElement('img');
    img.src = artUrl;
    img.alt = '';
    img.addEventListener('error', () => {
      if (img.dataset.fallbackApplied === 'true') return;
      img.dataset.fallbackApplied = 'true';
      img.src = defaultArt;
    });
    const overlay = this.doc.createElement('div');
    overlay.className = 'dm-dossier-banner-overlay';
    const titleEl = this.doc.createElement('h4');
    titleEl.className = 'dm-dossier-banner-title';
    titleEl.textContent = st.name;
    overlay.append(titleEl, this.makeStatusPill(st.online, st.closedLabel));
    bannerWrap.append(img, overlay);
    body.append(bannerWrap);

    // Description / live name
    const normalizeDisplayName = (raw?: string | null): string =>
      typeof raw === 'string' ? raw.trim().replace(/\s*·\s*DMRun$/i, '').trim() : '';
    const normalizedDossierName = normalizeDisplayName(st.name);
    const normalizedDossierLive = normalizeDisplayName(st.liveName);
    if (normalizedDossierLive && normalizedDossierLive !== normalizedDossierName) {
      const liveEl = this.doc.createElement('div');
      liveEl.style.fontWeight = '620';
      liveEl.style.fontSize = '13px';
      liveEl.textContent = normalizedDossierLive;
      body.append(liveEl);
    }
    if (st.description) {
      const descEl = this.doc.createElement('p');
      descEl.className = 'muted';
      descEl.style.margin = '0';
      descEl.style.fontSize = '12.5px';
      descEl.textContent = st.description;
      body.append(descEl);
    }

    // Metadata key-value grid
    const grid = this.doc.createElement('div');
    grid.className = 'dm-dossier-grid';

    const addKv = (label: string, value: string, opts?: { full?: boolean; mono?: boolean; copyValue?: string }) => {
      const kv = this.doc.createElement('div');
      kv.className = opts?.full ? 'dm-dossier-kv full' : 'dm-dossier-kv';
      const k = this.doc.createElement('span');
      k.className = 'dm-dossier-k';
      k.textContent = label;
      kv.append(k);
      if (opts?.copyValue) {
        const row = this.doc.createElement('div');
        row.className = 'dm-dossier-addr-row';
        const v = this.doc.createElement('span');
        v.className = `dm-dossier-v selectable${opts.mono ? ' mono' : ''}`;
        v.textContent = value;
        const copyB = this.doc.createElement('button');
        copyB.type = 'button';
        copyB.className = 'icon-btn';
        copyB.title = this.t('copySnippet');
        copyB.setAttribute('aria-label', this.t('copySnippet'));
        this.setIcon(copyB, ICONS.copy);
        copyB.addEventListener('click', () => {
          void this.win.navigator?.clipboard?.writeText?.(opts.copyValue!).catch(() => {});
          this.showToast(this.t('copied'), 'success');
        });
        row.append(v, copyB);
        kv.append(row);
      } else {
        const v = this.doc.createElement('span');
        v.className = `dm-dossier-v selectable${opts?.mono ? ' mono' : ''}`;
        v.textContent = value;
        kv.append(v);
      }
      grid.append(kv);
    };

    addKv(this.t('dossierAddress'), st.address, { full: true, mono: true, copyValue: st.address });

    const playerVal = st.players !== null
      ? (st.maxPlayers ? `${st.players} / ${st.maxPlayers}` : this.formatPlayersCount(st.players))
      : '—';
    addKv(this.t('players'), playerVal, { mono: true });
    addKv(this.t('dossierLatency'), st.rttMs !== null ? `${Math.round(st.rttMs)} ms` : '—', { mono: true });
    if (st.codebase) addKv(this.t('dossierCodebase'), st.codebase);
    if (st.language) addKv(this.t('dossierLanguage'), st.language);

    const authBits: string[] = [];
    if (st.signedIn) authBits.push(this.t('signedIn'));
    if (st.ssoLabel) authBits.push(`SSO · ${st.ssoLabel}`);
    if (st.authMode) authBits.push(st.authMode);
    if (st.pubkeyAuth) authBits.push('Ed25519');
    if (authBits.length > 0) {
      addKv(this.t('dossierAuth'), authBits.join(' · '), { full: !st.codebase || !st.language });
    }
    body.append(grid);

    if (st.tags.length > 0) {
      const tags = this.doc.createElement('div');
      tags.className = 'dm-station-tags';
      for (const tag of st.tags) tags.append(this.makePill(tag, 'accent'));
      body.append(tags);
    }

    // Dossier actions
    const actions = this.doc.createElement('div');
    actions.className = 'dm-dossier-actions';

    const playB = this.doc.createElement('button');
    playB.id = 'dm-dossier-play';
    playB.type = 'button';
    playB.className = 'dm-btn dm-btn-primary';
    const playIco = this.doc.createElement('span');
    playIco.style.display = 'inline-flex';
    this.setIcon(playIco, ICONS.play);
    const playTxt = this.doc.createElement('span');
    playTxt.textContent = this.adapter.mode === 'web' ? this.t('playBrowser') : this.t('playStation');
    playB.append(playIco, playTxt);
    if (st.closedEndpoint) {
      playB.disabled = true;
      playB.title = this.t(st.closedLabel ?? 'admissionClosed');
    } else if (this.adapter.mode === 'web' && !st.webUrl) {
      playB.disabled = true;
      playB.title = this.t('playBrowserDisabled');
    }
    playB.addEventListener('click', () => {
      if (this.adapter.mode === 'web' && !st.webUrl) return;
      this.closeModals();
      this.launchOrRefresh({ address: st.address, webUrl: st.webUrl, title: st.name });
    });

    const probeB = this.doc.createElement('button');
    probeB.id = 'dm-dossier-probe';
    probeB.type = 'button';
    probeB.className = 'dm-btn';
    const probeIco = this.doc.createElement('span');
    probeIco.style.display = 'inline-flex';
    this.setIcon(probeIco, ICONS.refresh);
    const probeTxt = this.doc.createElement('span');
    probeTxt.textContent = this.t('probe');
    probeB.append(probeIco, probeTxt);
    probeB.addEventListener('click', () => {
      this.adapter.probeServer(st.closedEndpoint ?? st.address);
    });

    const favB = this.doc.createElement('button');
    favB.id = 'dm-dossier-fav';
    favB.type = 'button';
    favB.className = 'dm-btn';
    const favIco = this.doc.createElement('span');
    favIco.style.display = 'inline-flex';
    this.setIcon(favIco, st.isFavorite ? ICONS.starFill : ICONS.star);
    const favTxt = this.doc.createElement('span');
    favTxt.textContent = this.t(st.isFavorite ? 'favoriteRemove' : 'favoriteAdd');
    favB.append(favIco, favTxt);
    favB.addEventListener('click', () => {
      if (st.isFavorite) this.adapter.removeFavorite(st.address);
      else this.adapter.saveFavorite({ name: st.name, address: st.address, description: st.description });
    });

    actions.append(playB, probeB, favB);

    if (this.adapter.mode === 'native') {
      if (st.hasOwnAuth) {
        const authB = this.doc.createElement('button');
        authB.id = 'dm-dossier-auth';
        authB.type = 'button';
        authB.className = 'dm-btn';
        const kIco = this.doc.createElement('span');
        kIco.style.display = 'inline-flex';
        this.setIcon(kIco, ICONS.key);
        const kTxt = this.doc.createElement('span');
        kTxt.textContent = st.signedIn ? `${this.t('auth')} (${this.t('signedIn')})` : this.t('auth');
        authB.append(kIco, kTxt);
        authB.addEventListener('click', () => this.openAuthModal(st.httpBase));
        actions.append(authB);
      }
    } else {
      const natB = this.doc.createElement('button');
      natB.id = 'dm-dossier-native';
      natB.type = 'button';
      natB.className = 'dm-btn';
      natB.disabled = !!st.closedEndpoint;
      natB.textContent = this.t('launchNative');
      natB.addEventListener('click', () => {
        this.closeModals();
        this.launchOrRefresh({ address: st.address, title: st.name, viaProtocol: true });
      });
      actions.append(natB);
    }

    body.append(actions);
    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderAddStationModal(): void {
    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.id = 'dm-add-station-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('addStationModalTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const form = this.doc.createElement('form');
    form.id = 'dm-add-station-form';
    form.className = 'dm-modal-body';

    const nameField = this.doc.createElement('div');
    nameField.className = 'dm-field';
    const nameLbl = this.doc.createElement('label');
    nameLbl.htmlFor = 'dm-add-station-name';
    nameLbl.textContent = this.t('stationNamePh');
    const nameIn = this.doc.createElement('input');
    nameIn.id = 'dm-add-station-name';
    nameIn.type = 'text';
    nameIn.className = 'dm-input';
    nameIn.placeholder = this.t('stationNamePh');
    nameField.append(nameLbl, nameIn);

    const addrField = this.doc.createElement('div');
    addrField.className = 'dm-field';
    const addrLbl = this.doc.createElement('label');
    addrLbl.htmlFor = 'dm-add-station-addr';
    addrLbl.textContent = this.t('dossierAddress');
    const addrIn = this.doc.createElement('input');
    addrIn.id = 'dm-add-station-addr';
    addrIn.type = 'text';
    addrIn.className = 'dm-input';
    addrIn.placeholder = this.t('stationAddrPh');
    addrIn.required = true;
    addrField.append(addrLbl, addrIn);

    const descField = this.doc.createElement('div');
    descField.className = 'dm-field';
    const descLbl = this.doc.createElement('label');
    descLbl.htmlFor = 'dm-add-station-desc';
    descLbl.textContent = this.t('stationDescPh');
    const descIn = this.doc.createElement('input');
    descIn.id = 'dm-add-station-desc';
    descIn.type = 'text';
    descIn.className = 'dm-input';
    descIn.placeholder = this.t('stationDescPh');
    descField.append(descLbl, descIn);

    const btnRow = this.doc.createElement('div');
    btnRow.className = 'dm-dossier-actions';
    btnRow.style.justifyContent = 'flex-end';
    const cancelB = this.doc.createElement('button');
    cancelB.type = 'button';
    cancelB.className = 'dm-btn';
    cancelB.textContent = this.t('cancel');
    cancelB.addEventListener('click', () => this.closeModals());
    const saveB = this.doc.createElement('button');
    saveB.id = 'dm-add-station-submit';
    saveB.type = 'submit';
    saveB.className = 'dm-btn dm-btn-primary';
    saveB.textContent = this.t('save');
    btnRow.append(cancelB, saveB);

    form.append(nameField, addrField, descField, btnRow);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const addr = addrIn.value.trim();
      if (!addr) return;
      const name = nameIn.value.trim() || displayHostWithPort(addr) || addr;
      const desc = descIn.value.trim();
      this.selectedAddress = normalizeHttpBase(addr) || addr;
      this.adapter.saveFavorite({ name, address: addr, description: desc });
      this.adapter.probeServer(addr);
      this.closeModals();
      this.renderBody();
    });

    card.append(head, form);
    this.modalBackEl.append(card);
  }

  private studioPersonaTitle(persona: StudioPersona): string {
    switch (persona) {
      case 'dmi': return this.t('toolDmiTitle');
      case 'gags': return this.t('toolGagsTitle');
      case 'world': return this.t('toolWorldTitle');
      case 'dmm': return this.t('toolDmmTitle');
      case 'operator': return this.t('hostFleetTitle');
      default: return this.t('toolDevTitle');
    }
  }

  private renderStudioModal(persona: StudioPersona): void {
    const toolLabel = this.studioPersonaTitle(persona);
    const protocolUrl = buildDmrunStudioProtocolUrl(persona);

    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.id = 'dm-studio-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = `${toolLabel} · ${this.t('studioModalTitle')}`;
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';

    const sub = this.doc.createElement('p');
    sub.className = 'dm-studio-option-desc';
    sub.textContent = this.t('studioModalSub').replace('{tool}', toolLabel);
    body.append(sub);

    // Action 1: Wake installed Desktop Client Studio via dmrun://studio?tool=<tool>
    const opt1 = this.doc.createElement('div');
    opt1.className = 'dm-studio-option';
    const opt1Head = this.doc.createElement('div');
    opt1Head.className = 'dm-studio-option-head';
    opt1Head.append(
      this.doc.createTextNode(this.t('studioOptDesktopTitle')),
      this.makePill(protocolUrl, 'mono accent'),
    );
    const opt1Desc = this.doc.createElement('p');
    opt1Desc.className = 'dm-studio-option-desc';
    opt1Desc.textContent = this.t('studioOptDesktopDesc');
    const protoBtn = this.doc.createElement('button');
    protoBtn.id = 'dm-studio-modal-protocol';
    protoBtn.type = 'button';
    protoBtn.className = 'dm-btn dm-btn-primary';
    protoBtn.textContent = this.t('studioOptDesktopBtn');
    protoBtn.addEventListener('click', () => {
      if (this.adapter.openStudioProtocol) this.adapter.openStudioProtocol(persona);
      else this.adapter.openExternal(protocolUrl);
      this.showToast(this.t('studioOptDesktopToast'), 'info');
    });
    opt1.append(opt1Head, opt1Desc, protoBtn);

    // Action 2: Connect Local / Remote DMRun Studio service (probes /api/v1/instances)
    const opt2 = this.doc.createElement('form');
    opt2.className = 'dm-studio-option';
    const opt2Head = this.doc.createElement('div');
    opt2Head.className = 'dm-studio-option-head';
    opt2Head.textContent = this.t('studioOptRemoteTitle');
    const opt2Desc = this.doc.createElement('p');
    opt2Desc.className = 'dm-studio-option-desc';
    opt2Desc.textContent = this.t('studioOptRemoteDesc');

    const urlField = this.doc.createElement('div');
    urlField.className = 'dm-field';
    const urlLbl = this.doc.createElement('label');
    urlLbl.htmlFor = 'dm-studio-modal-url';
    urlLbl.textContent = this.t('studioOptRemoteUrlLabel');
    const urlIn = this.doc.createElement('input');
    urlIn.id = 'dm-studio-modal-url';
    urlIn.type = 'text';
    urlIn.className = 'dm-input';
    urlIn.placeholder = 'http://127.0.0.1:8394';
    urlIn.value = this.studioModalUrl;
    urlIn.addEventListener('input', () => { this.studioModalUrl = urlIn.value; });
    urlField.append(urlLbl, urlIn);

    const tokField = this.doc.createElement('div');
    tokField.className = 'dm-field';
    const tokLbl = this.doc.createElement('label');
    tokLbl.htmlFor = 'dm-studio-modal-token';
    tokLbl.textContent = this.t('studioOptRemoteTokenLabel');
    const tokIn = this.doc.createElement('input');
    tokIn.id = 'dm-studio-modal-token';
    tokIn.type = 'password';
    tokIn.className = 'dm-input';
    tokIn.placeholder = this.t('remoteTokenPh');
    tokIn.value = this.studioModalToken;
    tokIn.addEventListener('input', () => { this.studioModalToken = tokIn.value; });
    tokField.append(tokLbl, tokIn);

    const probeBtn = this.doc.createElement('button');
    probeBtn.id = 'dm-studio-modal-probe';
    probeBtn.type = 'submit';
    probeBtn.className = 'dm-btn dm-btn-primary';
    probeBtn.disabled = this.studioModalBusy;
    probeBtn.textContent = this.t(this.studioModalBusy ? 'studioOptRemoteProbing' : 'studioOptRemoteBtn');

    opt2.append(opt2Head, opt2Desc, urlField, tokField);
    if (this.studioModalError) {
      const errBox = this.doc.createElement('div');
      errBox.id = 'dm-studio-modal-error';
      errBox.className = 'dm-feedback-box err';
      errBox.textContent = this.studioModalError;
      opt2.append(errBox);
    }
    opt2.append(probeBtn);

    opt2.addEventListener('submit', (e) => {
      e.preventDefault();
      if (this.studioModalBusy) return;
      const candidate = (urlIn.value.trim() || 'http://127.0.0.1:8394');
      const base = normalizeHttpBase(candidate) || candidate;
      this.studioModalUrl = base;
      this.studioModalToken = tokIn.value;
      this.studioModalBusy = true;
      this.studioModalError = null;
      this.renderModal();

      const probePromise: Promise<{ ok: boolean; error?: string; count?: number }> = this.adapter.probeStudio
        ? this.adapter.probeStudio(base, this.studioModalToken || undefined)
        : Promise.resolve({ ok: true });

      void probePromise.then((res) => {
        if (this.studioModalPersona !== persona) return;
        this.studioModalBusy = false;
        if (res.ok) {
          this.remoteStudioUrl = base;
          this.remoteStudioToken = this.studioModalToken;
          const targetUrl = buildStudioRemoteUrl(base, persona, this.studioModalToken || undefined);
          this.closeModals();
          this.adapter.openExternal(targetUrl);
          this.notifyStudioOpened();
        } else {
          this.studioModalError = this.t('studioOptRemoteUnreachable')
            .replace('{url}', base)
            .replace('{err}', res.error || 'Unreachable');
          this.renderModal();
        }
      });
    });

    // Action 3: Go to Desktop Client Download section
    const opt3 = this.doc.createElement('div');
    opt3.className = 'dm-studio-option';
    const opt3Head = this.doc.createElement('div');
    opt3Head.className = 'dm-studio-option-head';
    opt3Head.textContent = this.t('studioOptDownloadTitle');
    const opt3Desc = this.doc.createElement('p');
    opt3Desc.className = 'dm-studio-option-desc';
    opt3Desc.textContent = this.t('studioOptDownloadDesc');
    const dlBtn = this.doc.createElement('button');
    dlBtn.id = 'dm-studio-modal-download';
    dlBtn.type = 'button';
    dlBtn.className = 'dm-btn';
    dlBtn.textContent = this.t('studioOptDownloadBtn');
    dlBtn.addEventListener('click', () => {
      this.closeModals();
      this.tab = this.adapter.mode === 'web' ? 'download' : 'home';
      this.render();
      const dlCard = this.doc.getElementById('dm-web-download-card');
      dlCard?.scrollIntoView?.({ behavior: 'smooth', block: 'center' });
    });
    opt3.append(opt3Head, opt3Desc, dlBtn);

    body.append(opt1, opt2, opt3);
    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderQuickConnectModal(): void {
    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('quickTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';
    const input = this.doc.createElement('input');
    input.id = 'dm-quick-input';
    input.type = 'text';
    input.className = 'dm-input';
    input.placeholder = this.t('quickPh');
    input.setAttribute('aria-label', this.t('quickTitle'));
    input.autocomplete = 'off';
    input.spellcheck = false;
    input.value = this.quickQuery;

    const list = this.doc.createElement('div');
    list.className = 'dm-palette-list';

    const updateList = () => {
      list.replaceChildren();
      const q = input.value.trim();
      const ql = q.toLowerCase();
      const allowAdult = !this.isAdultBlocked() && this.showAdult;
      const stations = this.buildUnifiedStations().filter((s) => {
        if (s.isByondHub && this.sitesFilter !== 'byond' && !s.isFavorite && !ql.includes('byond')) return false;
        if (s.isAdult && !allowAdult && !s.isFavorite) return false;
        if (!ql) return true;
        return `${s.name} ${s.address} ${s.description}`.toLowerCase().includes(ql);
      });

      if (q) {
        const directBtn = this.doc.createElement('button');
        directBtn.type = 'button';
        directBtn.className = 'dm-palette-item';
        const left = this.doc.createElement('strong');
        const refresh = this.closedEndpoint(q);
        left.textContent = refresh ? [this.t('admissionClosed'), this.t('refresh'), q].join(' · ')
          : this.t('quickDirectAction').replace('{addr}', q);
        const right = this.doc.createElement('span');
        right.className = 'dm-pill accent';
        right.textContent = 'Enter';
        directBtn.append(left, right);
        directBtn.addEventListener('click', () => {
          this.closeModals();
          this.launchOrRefresh({ address: q }, refresh);
        });
        list.append(directBtn);
      }

      for (const st of stations.slice(0, 10)) {
        const item = this.doc.createElement('button');
        item.type = 'button';
        item.className = 'dm-palette-item';
        const left = this.doc.createElement('div');
        const nm = this.doc.createElement('div');
        nm.style.fontWeight = '650';
        nm.textContent = st.name;
        const ad = this.doc.createElement('div');
        ad.className = 'muted mono';
        ad.style.fontSize = '11px';
        ad.textContent = st.address;
        left.append(nm, ad);
        const right = this.makeStatusPill(st.online, st.closedLabel);
        item.append(left, right);
        item.addEventListener('click', () => {
          // A focused row survives host broadcasts. Never open an old mount or
          // silently switch the player's selection to its replacement.
          const current = this.buildUnifiedStations().find(candidate => candidate.httpBase === st.httpBase);
          if (!current || current.id !== st.id || current.address !== st.address ||
              current.webUrl !== st.webUrl || current.inDirectory !== st.inDirectory) {
            updateList();
            input.focus({ preventScroll: true });
            return;
          }
          this.selectedAddress = current.httpBase;
          this.closeModals();
          this.launchOrRefresh({ address: current.address, title: current.name, webUrl: current.webUrl },
            current.closedEndpoint ?? st.closedEndpoint);
        });
        list.append(item);
      }
      if (!q && stations.length === 0) {
        const empty = this.doc.createElement('div');
        empty.className = 'dm-empty';
        empty.textContent = this.t('quickEmpty');
        list.append(empty);
      }
    };

    input.addEventListener('input', () => {
      this.quickQuery = input.value;
      updateList();
    });
    body.addEventListener('keydown', e => {
      if (e.isComposing || e.keyCode === 229 || e.altKey || e.ctrlKey || e.metaKey) return;
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        const targets = [input, ...list.querySelectorAll('button')];
        const from = targets.findIndex(el => el === this.doc.activeElement);
        if (from < 0) return;
        e.preventDefault();
        targets[(from + (e.key === 'ArrowDown' ? 1 : -1) + targets.length) % targets.length].focus();
      }
      if (e.target === input && e.key === 'Enter' && input.value.trim()) {
        e.preventDefault();
        const target = input.value.trim();
        this.closeModals();
        this.launchOrRefresh({ address: target });
      }
    });

    this.refreshQuickList = updateList;
    updateList();
    body.append(input, list);
    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private authViewKey(address: string): string {
    const probe = this.getProbeFor(address);
    return JSON.stringify([address, this.authEmailMode, this.hubBindFormOpen, this.hubSetPasswordOpen,
      this.serverSupportsPubkeyAuth(address, probe), probe?.authConfig, this.hasSessionFor(address),
      this.hasAnySession(), this.state.ssoPending?.address, this.state.ssoDomains, this.state.hubAccount,
      this.state.hubSetupPending?.setupToken, this.state.hubByondPending?.sessionId,
      this.state.hubExternalProviders, this.state.hubExternalPending?.sessionId, this.state.localIdentityFingerprint]);
  }

  private renderAuthModal(address: string): void {
    const base = normalizeHttpBase(address) || address;
    const probe = this.getProbeFor(address);
    const signedIn = this.hasSessionFor(base);
    const pending = !!this.state.ssoPending && (!base || normalizeHttpBase(this.state.ssoPending.address) === base);
    const serverSso = probe?.authConfig?.sso?.enabled ? probe.authConfig.sso : null;
    const matchedProviders = base ? matchSsoProviders(base, this.ssoProviders) : [];
    const pubkeyAllowed = this.serverSupportsPubkeyAuth(base, probe);
    const supportsPassportHub = Boolean(
      probe?.authConfig?.passportHub?.enabled ?? probe?.authConfig?.passport_hub?.enabled,
    );
    const mode = (probe?.authConfig?.mode ?? '').trim().toLowerCase();
    const standaloneServerEmail = Boolean(
      base && !supportsPassportHub && (mode === 'email' || mode === 'email-verify'),
    );
    const serverHasOwnAuth = Boolean(
      base && stationDeclaresOwnAuth(probe?.authConfig, { matchedProviders, pubkeyAuth: pubkeyAllowed }),
    );
    const standaloneOnly = Boolean(
      base && !supportsPassportHub && (standaloneServerEmail || mode === 'pubkey'),
    );

    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.id = 'dm-auth-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = serverHasOwnAuth ? this.t('authTitle') : this.t('authGlobalTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';

    this.authViewSnapshot = this.authViewKey(address);

    if (base) {
      body.append(this.buildAuthTarget(base));
    }

    const hubSetupPending = this.state.hubSetupPending ?? null;
    const hubAccount = this.state.hubAccount ?? null;
    const hubPending = this.state.hubByondPending ?? null;
    const hubExtPending = this.state.hubExternalPending ?? null;
    const isZh = this.locale === 'zh-Hans' || this.locale === 'zh-Hant';

    if (hubSetupPending) {
      body.append(this.buildHubSetupForm(hubSetupPending, base));
    } else if (pending || hubPending || hubExtPending) {
      body.append(this.buildPendingAuthBox(base, pending, hubPending, hubExtPending));
    } else {
      const status = this.doc.createElement('div');
      status.className = 'dm-auth-status';
      if (hubAccount) {
        status.append(this.buildHubStatus(hubAccount, base, probe, signedIn));
      }

      if (signedIn || (base && this.hasAnySession())) {
        const row = this.doc.createElement('div');
        row.className = 'dm-auth-session';
        const txt = this.doc.createElement('span');
        txt.textContent = this.t(signedIn ? 'authSignedInAs' : 'authOtherSignedIn');
        const logout = this.doc.createElement('button');
        logout.id = signedIn ? 'dm-auth-signout' : 'dm-auth-signout-all';
        logout.type = 'button';
        logout.className = 'dm-auth-link';
        logout.textContent = this.t(signedIn ? 'authSignOut' : 'authSignOutAll');
        logout.addEventListener('click', () => {
          const target = signedIn ? base : '';
          this.clearLocalSession(target);
          this.adapter.logoutSso(target);
          this.renderTitlebar();
          this.renderBody();
          this.renderModal();
        });
        row.append(txt, logout);
        status.append(row);
      }

      const activeDomains = this.state.ssoDomains ?? [];
      if (activeDomains.length > 0) {
        const targetDomainKey = canonicalSsoDomainKey(base, serverSso, matchedProviders[0]);
        const sortedDomains = [...activeDomains].sort((a, b) => {
          const aMatch = targetDomainKey && a.domainKey === targetDomainKey ? 0 : 1;
          const bMatch = targetDomainKey && b.domainKey === targetDomainKey ? 0 : 1;
          return aMatch - bMatch;
        });
        const domWrap = this.doc.createElement('div');
        domWrap.id = 'dm-auth-sso-domains';
        domWrap.className = 'dm-sso-domains';
        for (const dom of sortedDomains) {
          const domRow = this.doc.createElement('div');
          domRow.className = 'dm-auth-session dm-sso-domain-row';
          const domLabel = (!isZh ? (dom.labelEn || dom.label) : dom.label) || 'SSO';
          const domTxt = this.doc.createElement('span');
          domTxt.textContent = this.t('ssoDomainActiveBadge')
            .replace('{label}', domLabel)
            .replace('{key}', dom.key || dom.ckey || 'SSO');
          const domOut = this.doc.createElement('button');
          domOut.type = 'button';
          domOut.className = 'dm-auth-link';
          domOut.dataset.ssoDomainLogout = dom.domainKey;
          domOut.textContent = this.t('ssoDomainSignOut');
          domOut.addEventListener('click', () => {
            this.state.ssoDomains = (this.state.ssoDomains ?? []).filter((d) => d.domainKey !== dom.domainKey);
            for (const st of dom.stations) this.clearLocalSession(st);
            this.adapter.logoutSso(base, dom.domainKey);
            this.renderTitlebar();
            this.renderBody();
            this.renderModal();
          });
          domRow.append(domTxt, domOut);
          domWrap.append(domRow);
        }
        status.append(domWrap);
      }

      if (status.childElementCount) body.append(status);

      if (hubAccount) {
        if (this.hubBindFormOpen && hubAccount.byondVerified && !hubAccount.hasDmrunAccount) {
          body.append(this.buildBindDmrunForm());
        }
        if (serverHasOwnAuth) {
          this.appendServerDeclaredAuth(body, base, serverSso, matchedProviders, pubkeyAllowed, standaloneServerEmail, true);
        }
      } else if (standaloneOnly) {
        this.appendServerDeclaredAuth(body, base, serverSso, matchedProviders, pubkeyAllowed, standaloneServerEmail, false);
        body.append(this.buildAdvancedTokenDetails(base));
      } else {
        // Unified Passwordless DMRun Global Email OTP Login + Auto-Register (optional password toggle)
        this.appendHubEmailAuth(body, base);

        // Secondary methods: ONLY server-declared SSO / pubkey (when applicable) + subtle BYOND fallback
        const secondary = this.doc.createElement('div');
        secondary.className = 'dm-auth-secondary';
        if (serverSso || matchedProviders.length > 0) {
          const ssoBlock = this.buildServerSsoBlock(base, serverSso, matchedProviders, false);
          if (ssoBlock) secondary.append(ssoBlock);
        }
        const byondBtn = this.doc.createElement('button');
        byondBtn.id = 'dm-btn-byond-oneclick';
        byondBtn.type = 'button';
        byondBtn.className = 'dm-btn';
        this.setIcon(byondBtn, ICONS.bolt);
        byondBtn.append(this.t('byondOneClickBtn'));
        byondBtn.addEventListener('click', () => {
          this.authFeedback = null;
          this.dispatchAuthSubmit({ kind: 'hub_byond_start', mode: 'login', ...(base ? { address: base } : {}) });
        });
        secondary.append(byondBtn);
        if (pubkeyAllowed) {
          secondary.append(this.buildPubkeyAuthButton(base, false));
        }

        const divider = this.doc.createElement('div');
        divider.className = 'dm-auth-divider';
        divider.textContent = this.t('authOtherMethods');
        body.append(divider, secondary, this.buildAdvancedTokenDetails(base));
      }
    }

    if (this.authFeedback) {
      const fb = this.doc.createElement('div');
      fb.className = `dm-feedback-box ${this.authFeedback.isError ? 'err' : 'ok'}`;
      fb.setAttribute('role', 'status');
      fb.textContent = this.authFeedback.text;
      body.append(fb);
    }

    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private buildHubSetupForm(pending: HubSetupPendingState, base: string): HTMLElement {
    const form = this.doc.createElement('form');
    form.id = 'dm-hub-setup-form';
    form.className = 'dm-auth-form';

    const title = this.doc.createElement('h4');
    title.className = 'dm-setup-title';
    title.textContent = this.t('hubSetupTitle');

    const desc = this.doc.createElement('p');
    desc.className = 'dm-auth-desc';
    desc.textContent = this.t('hubSetupDesc').replace('{email}', pending.email);

    const keyIn = this.doc.createElement('input');
    keyIn.id = 'dm-hub-setup-key';
    keyIn.type = 'text';
    keyIn.className = 'dm-input';
    keyIn.maxLength = 24;
    keyIn.required = true;
    keyIn.setAttribute('autocomplete', 'nickname');
    keyIn.placeholder = this.t('authKeyNamePh');
    keyIn.setAttribute('aria-label', keyIn.placeholder);
    keyIn.value = this.hubSetupKeyDraft;
    keyIn.addEventListener('input', () => { this.hubSetupKeyDraft = keyIn.value; });

    const passIn = this.doc.createElement('input');
    passIn.id = 'dm-hub-setup-password';
    passIn.type = 'password';
    passIn.className = 'dm-input';
    passIn.autocomplete = 'new-password';
    passIn.placeholder = this.t('hubSetupPasswordPh');
    passIn.setAttribute('aria-label', passIn.placeholder);
    passIn.required = false;
    passIn.value = this.hubSetupPasswordDraft;
    passIn.addEventListener('input', () => { this.hubSetupPasswordDraft = passIn.value; });

    const subB = this.doc.createElement('button');
    subB.id = 'dm-hub-setup-submit';
    subB.type = 'submit';
    subB.className = 'dm-btn dm-btn-primary';
    subB.textContent = this.t('hubSetupSubmit');

    const links = this.doc.createElement('div');
    links.className = 'dm-auth-links';
    const cancelBtn = this.doc.createElement('button');
    cancelBtn.id = 'dm-hub-setup-cancel';
    cancelBtn.type = 'button';
    cancelBtn.className = 'dm-auth-link';
    cancelBtn.textContent = this.t('hubSetupCancel');
    cancelBtn.addEventListener('click', () => {
      this.state.hubSetupPending = null;
      this.hubSetupKeyDraft = '';
      this.hubSetupPasswordDraft = '';
      this.authFeedback = null;
      this.dispatchAuthSubmit({ kind: 'hub_cancel_setup' });
      this.renderModal();
    });
    links.append(cancelBtn);

    form.append(title, desc, keyIn, passIn, subB, links);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const key = keyIn.value.trim();
      const password = passIn.value;
      if (!key) return;
      if (password && Array.from(password).length < 8) {
        this.authFeedback = { text: this.t('hubSetPasswordPh'), isError: true };
        this.renderModal();
        return;
      }
      this.authFeedback = null;
      this.dispatchAuthSubmit({
        kind: 'hub_complete_profile',
        setupToken: pending.setupToken,
        key,
        ...(password ? { password } : {}),
        ...(base || pending.address ? { address: base || pending.address } : {}),
      });
    });
    return form;
  }

  private appendHubEmailAuth(body: HTMLElement, base: string): void {
    const mode = this.authEmailMode === 'register' ? 'otp' : this.authEmailMode;
    const form = this.doc.createElement('form');
    form.id = mode === 'otp' ? 'dm-auth-otp-form' : mode === 'login' ? 'dm-auth-password-form' : 'dm-auth-reset-form';
    form.className = 'dm-auth-form';

    if (mode === 'otp') {
      const desc = this.doc.createElement('p');
      desc.className = 'dm-auth-desc';
      desc.textContent = this.t('authOtpDesc');
      form.append(desc);
    }

    const emailIn = this.doc.createElement('input');
    emailIn.id = 'dm-auth-email';
    emailIn.autocomplete = 'email';
    emailIn.type = 'email';
    emailIn.className = 'dm-input';
    emailIn.placeholder = this.t('authEmailPh');
    emailIn.setAttribute('aria-label', emailIn.placeholder);
    emailIn.value = this.authEmailDraft;
    emailIn.required = true;
    emailIn.addEventListener('input', () => { this.authEmailDraft = emailIn.value; });
    form.append(emailIn);

    let codeIn: HTMLInputElement | null = null;
    if (mode === 'otp' || mode === 'reset') {
      const cRow = this.doc.createElement('div');
      cRow.className = 'dm-auth-code';
      codeIn = this.doc.createElement('input');
      codeIn.id = 'dm-auth-otp-code';
      codeIn.className = 'dm-input';
      codeIn.inputMode = 'numeric';
      codeIn.maxLength = 6;
      codeIn.autocomplete = 'one-time-code';
      codeIn.placeholder = this.t('authCodePh');
      codeIn.setAttribute('aria-label', codeIn.placeholder);
      codeIn.required = true;
      codeIn.value = this.authOtpCodeDraft;
      codeIn.addEventListener('input', () => { this.authOtpCodeDraft = codeIn!.value; });

      const sendB = this.doc.createElement('button');
      sendB.id = 'dm-auth-send-code';
      sendB.type = 'button';
      sendB.className = 'dm-btn dm-btn-sm';
      const secs = Math.max(0, Math.ceil((this.authCooldownUntil - Date.now()) / 1000));
      sendB.disabled = secs > 0;
      sendB.textContent = secs > 0 ? `${this.t('authSendCode')} (${secs}s)` : this.t('authSendCode');
      sendB.addEventListener('click', () => {
        const emailVal = emailIn.value.trim();
        if (!emailVal) {
          emailIn.focus();
          return;
        }
        this.authEmailDraft = emailVal;
        this.dispatchAuthSubmit({
          ...(base ? { address: base } : {}),
          kind: 'hub_send_code',
          email: emailVal,
          purpose: mode === 'reset' ? 'reset' : 'otp',
        });
      });
      cRow.append(codeIn, sendB);
      form.append(cRow);
    }

    let passIn: HTMLInputElement | null = null;
    if (mode === 'login' || mode === 'reset') {
      passIn = this.doc.createElement('input');
      passIn.id = 'dm-auth-password';
      passIn.autocomplete = mode === 'login' ? 'current-password' : 'new-password';
      passIn.type = 'password';
      passIn.className = 'dm-input';
      passIn.placeholder = mode === 'reset' ? this.t('hubSetPasswordPh') : this.t('authPassPh');
      passIn.setAttribute('aria-label', passIn.placeholder);
      passIn.required = true;
      form.append(passIn);
    }

    const subB = this.doc.createElement('button');
    subB.id = mode === 'otp' ? 'dm-auth-otp-submit' : mode === 'login' ? 'dm-auth-pass-submit' : 'dm-auth-reset-submit';
    subB.type = 'submit';
    subB.className = 'dm-btn dm-btn-primary';
    subB.textContent = this.t(mode === 'otp' ? 'authOtpSubmit' : mode === 'login' ? 'authSignIn' : 'authReset');
    form.append(subB);

    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const email = emailIn.value.trim();
      if (!email) return;
      this.authEmailDraft = email;
      if (mode === 'otp') {
        const code = codeIn?.value.trim() ?? '';
        if (!code) return;
        this.dispatchAuthSubmit({
          ...(base ? { address: base } : {}),
          kind: 'hub_email_otp',
          email,
          code,
        });
      } else if (mode === 'login') {
        this.dispatchAuthSubmit({
          ...(base ? { address: base } : {}),
          kind: 'hub_email_login',
          email,
          password: passIn?.value ?? '',
        });
      } else {
        this.dispatchAuthSubmit({
          ...(base ? { address: base } : {}),
          kind: 'hub_reset_password',
          email,
          code: codeIn?.value.trim() ?? '',
          password: passIn?.value ?? '',
        });
      }
    });

    const links = this.doc.createElement('div');
    links.className = 'dm-auth-links';
    const switchLink = (targetMode: 'otp' | 'login' | 'reset', label: CopyKey, id?: string) => {
      const link = this.doc.createElement('button');
      link.type = 'button';
      if (id) link.id = id;
      link.className = 'dm-auth-link';
      link.dataset.authMode = targetMode;
      link.textContent = this.t(label);
      link.addEventListener('click', () => {
        this.authEmailMode = targetMode;
        this.authFeedback = null;
        this.renderModal();
        this.doc.getElementById('dm-auth-email')?.focus({ preventScroll: true });
      });
      links.append(link);
    };
    if (mode === 'otp') {
      switchLink('login', 'authUsePassword', 'dm-auth-mode-password');
    } else if (mode === 'login') {
      switchLink('otp', 'authUseOtp', 'dm-auth-mode-otp');
      switchLink('reset', 'authForgotPassword', 'dm-auth-mode-reset');
    } else {
      switchLink('otp', 'authUseOtp', 'dm-auth-mode-otp');
      switchLink('login', 'authBackToLogin', 'dm-auth-mode-password');
    }
    form.append(links);
    body.append(form);
  }

  private appendServerDeclaredAuth(
    body: HTMLElement,
    base: string,
    serverSso: ServerAuthSsoInfo | null,
    matchedProviders: SsoProviderConfig[],
    pubkeyAllowed: boolean,
    standaloneServerEmail: boolean,
    alreadySignedIntoHub: boolean,
  ): void {
    const ssoBlock = this.buildServerSsoBlock(base, serverSso, matchedProviders, alreadySignedIntoHub);
    if (ssoBlock) {
      if (alreadySignedIntoHub) {
        const divider = this.doc.createElement('div');
        divider.className = 'dm-auth-divider';
        divider.textContent = this.t('authStationSectionTitle');
        body.append(divider);
      }
      body.append(ssoBlock);
    }
    if (standaloneServerEmail) {
      this.appendStandaloneServerEmailForm(body, base, !ssoBlock && !alreadySignedIntoHub);
    }
    if (pubkeyAllowed) {
      body.append(this.buildPubkeyAuthButton(base, !ssoBlock && !standaloneServerEmail && !alreadySignedIntoHub));
    }
  }

  private appendStandaloneServerEmailForm(body: HTMLElement, base: string, isPrimary: boolean): void {
    const mode = this.authEmailMode === 'otp' ? 'login' : this.authEmailMode;
    const form = this.doc.createElement('form');
    form.id = 'dm-auth-server-email-form';
    form.className = 'dm-auth-form';

    const emailIn = this.doc.createElement('input');
    emailIn.id = 'dm-auth-email';
    emailIn.autocomplete = 'email';
    emailIn.type = 'email';
    emailIn.className = 'dm-input';
    emailIn.placeholder = this.t('authEmailPh');
    emailIn.setAttribute('aria-label', emailIn.placeholder);
    emailIn.value = this.authEmailDraft;
    emailIn.required = true;
    emailIn.addEventListener('input', () => { this.authEmailDraft = emailIn.value; });
    form.append(emailIn);

    let keyIn: HTMLInputElement | null = null;
    if (mode === 'register') {
      keyIn = this.doc.createElement('input');
      keyIn.className = 'dm-input';
      keyIn.placeholder = this.t('authKeyNamePh');
      keyIn.setAttribute('aria-label', keyIn.placeholder);
      keyIn.maxLength = 24;
      keyIn.required = true;
      form.append(keyIn);
    }

    const passIn = this.doc.createElement('input');
    passIn.autocomplete = mode === 'login' ? 'current-password' : 'new-password';
    passIn.type = 'password';
    passIn.className = 'dm-input';
    passIn.placeholder = this.t('authPassPh');
    passIn.setAttribute('aria-label', passIn.placeholder);
    passIn.required = true;
    form.append(passIn);

    let codeIn: HTMLInputElement | null = null;
    if (mode === 'register' || mode === 'reset') {
      const cRow = this.doc.createElement('div');
      cRow.className = 'dm-auth-code';
      codeIn = this.doc.createElement('input');
      codeIn.className = 'dm-input';
      codeIn.autocomplete = 'one-time-code';
      codeIn.placeholder = this.t('authCodePh');
      codeIn.setAttribute('aria-label', codeIn.placeholder);
      const sendB = this.doc.createElement('button');
      sendB.type = 'button';
      sendB.className = 'dm-btn dm-btn-sm';
      const secs = Math.max(0, Math.ceil((this.authCooldownUntil - Date.now()) / 1000));
      sendB.disabled = secs > 0;
      sendB.textContent = secs > 0 ? `${this.t('authSendCode')} (${secs}s)` : this.t('authSendCode');
      sendB.addEventListener('click', () => {
        const emailVal = emailIn.value.trim();
        if (!emailVal) return;
        this.dispatchAuthSubmit({
          address: base,
          kind: 'send_code',
          email: emailVal,
          purpose: mode === 'reset' ? 'reset' : 'register',
        });
      });
      cRow.append(codeIn, sendB);
      form.append(cRow);
    }

    const subB = this.doc.createElement('button');
    subB.type = 'submit';
    subB.className = isPrimary ? 'dm-btn dm-btn-primary' : 'dm-btn';
    subB.textContent = this.t(mode === 'login' ? 'authSignIn' : mode === 'register' ? 'authRegister' : 'authReset');
    form.append(subB);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const kind = mode === 'login' ? 'email_login' : mode === 'register' ? 'email_register' : 'reset_password';
      this.dispatchAuthSubmit({
        address: base,
        kind,
        email: emailIn.value.trim(),
        password: passIn.value,
        ...(keyIn ? { key: keyIn.value.trim() } : {}),
        ...(codeIn?.value.trim() ? { code: codeIn.value.trim() } : {}),
      });
    });

    const links = this.doc.createElement('div');
    links.className = 'dm-auth-links';
    const modeLink = (targetMode: 'login' | 'register' | 'reset', label: CopyKey) => {
      const link = this.doc.createElement('button');
      link.type = 'button';
      link.className = 'dm-auth-link';
      link.dataset.authMode = targetMode;
      link.textContent = this.t(label);
      link.addEventListener('click', () => {
        this.authEmailMode = targetMode;
        this.authFeedback = null;
        this.renderModal();
      });
      links.append(link);
    };
    if (mode === 'login') {
      modeLink('register', 'authCreateAccount');
      modeLink('reset', 'authForgotPassword');
    } else {
      modeLink('login', 'authBackToLogin');
    }
    form.append(links);
    body.append(form);
  }

  private buildPubkeyAuthButton(base: string, isPrimary: boolean): HTMLElement {
    const wrap = this.doc.createElement('div');
    wrap.className = 'dm-auth-secondary';
    if (isPrimary && this.state.localIdentityFingerprint) {
      const fp = this.doc.createElement('div');
      fp.className = 'dm-feedback-box selectable';
      fp.style.fontFamily = 'var(--mono)';
      fp.textContent = `${this.t('authKeyFp')}: ${this.state.localIdentityFingerprint}`;
      wrap.append(fp);
    }
    const keyBtn = this.doc.createElement('button');
    keyBtn.id = 'dm-auth-pubkey-btn';
    keyBtn.type = 'button';
    keyBtn.className = isPrimary ? 'dm-btn dm-btn-primary' : 'dm-btn';
    keyBtn.textContent = this.t('authKeyBtn');
    keyBtn.addEventListener('click', () => {
      this.dispatchAuthSubmit({ address: base, kind: 'pubkey' });
    });
    wrap.append(keyBtn);
    return wrap;
  }

  private buildAdvancedTokenDetails(base: string): HTMLElement {
    const details = this.doc.createElement('details');
    details.className = 'dm-auth-advanced';
    const summary = this.doc.createElement('summary');
    summary.textContent = this.t('authAdvancedToken');
    const field = this.doc.createElement('div');
    field.className = 'dm-field';
    const area = this.doc.createElement('textarea');
    area.id = 'dm-auth-token';
    area.spellcheck = false;
    area.placeholder = this.t('authTokenPh');
    const applyB = this.doc.createElement('button');
    applyB.id = 'dm-auth-apply-token';
    applyB.type = 'button';
    applyB.className = 'dm-btn';
    applyB.textContent = this.t('authApplyToken');
    applyB.addEventListener('click', () => {
      const raw = area.value.trim();
      if (!raw) return;
      const kind = raw.startsWith('dmrp1.') ? 'paste_passport' : 'paste_token';
      this.dispatchAuthSubmit({ ...(base ? { address: base } : {}), kind, value: raw });
    });
    field.append(area, applyB);
    details.append(summary, field);
    return details;
  }

  private buildAuthTarget(base: string): HTMLElement {
    const row = this.doc.createElement('div');
    row.className = 'dm-auth-target-row';
    const station = this.doc.createElement('span');
    station.className = 'dm-auth-station';
    this.setIcon(station, ICONS.sites);
    const host = this.doc.createElement('strong');
    host.textContent = displayHostWithPort(base);
    station.title = base;
    station.append(host);
    row.append(station);
    return row;
  }

  private buildPendingAuthBox(
    base: string,
    pending: boolean,
    hubPending: HubByondPendingState | null,
    hubExtPending: HubExternalPendingState | null,
  ): HTMLElement {
    const card = this.doc.createElement('section');
    card.id = 'dm-auth-byond-card';
    card.className = 'dm-auth-quick';
    const hubExtProviders = this.state.hubExternalProviders ?? [];
    const isZh = this.locale === 'zh-Hans' || this.locale === 'zh-Hant';
    const labelsById = new Map(hubExtProviders.map(p => [
      p.id, (!isZh ? p.labelEn || p.label_en || p.label : p.label) || p.id,
    ]));

    if (pending) {
      const waitBox = this.doc.createElement('div');
      waitBox.className = 'dm-byond-wait dm-byond-wait-head';
      const pulse = this.doc.createElement('span');
      pulse.className = 'dm-byond-pulse';
      const wTxt = this.doc.createElement('span');
      wTxt.className = 'dm-byond-wait-status';
      wTxt.textContent = this.t('authSsoWaiting');
      wTxt.prepend(pulse);
      const cancelB = this.doc.createElement('button');
      cancelB.id = 'dm-auth-sso-cancel';
      cancelB.type = 'button';
      cancelB.className = 'dm-btn dm-btn-sm';
      cancelB.textContent = this.t('cancel');
      cancelB.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        this.state.ssoPending = null;
        this.authFeedback = null;
        this.adapter.cancelSso();
        this.renderModal();
      });
      waitBox.append(wTxt, cancelB);
      card.append(waitBox);
    }
    if (hubPending) card.append(this.buildByondWaitBox(hubPending, base));
    if (hubExtPending) {
      const box = this.doc.createElement('div');
      box.id = 'dm-hub-external-wait';
      box.className = 'dm-byond-wait';
      const topRow = this.doc.createElement('div');
      topRow.className = 'dm-byond-wait-head';
      const statusWrap = this.doc.createElement('div');
      statusWrap.className = 'dm-byond-wait-status';
      const pulse = this.doc.createElement('span');
      pulse.className = 'dm-byond-pulse';
      const statusText = this.doc.createElement('span');
      statusText.textContent = this.t('hubExternalWaiting')
        .replace('{label}', labelsById.get(hubExtPending.providerId) || hubExtPending.providerId || 'SSO');
      statusWrap.append(pulse, statusText);
      const btns = this.doc.createElement('div');
      btns.className = 'dm-byond-wait-btns';
      if (/^https?:\/\//i.test(hubExtPending.authorizeUrl)) {
        const reopen = this.doc.createElement('a');
        reopen.id = 'dm-btn-hub-external-reopen';
        reopen.className = 'dm-btn dm-btn-sm';
        reopen.href = hubExtPending.authorizeUrl;
        reopen.target = '_blank';
        reopen.rel = 'noopener noreferrer';
        reopen.textContent = this.t('hubExternalReopen');
        reopen.addEventListener('click', (e) => {
          if (this.adapter.mode === 'native') {
            e.preventDefault();
            this.adapter.openExternal(hubExtPending.authorizeUrl);
          }
        });
        btns.append(reopen);
      }
      const cancelBtn = this.doc.createElement('button');
      cancelBtn.id = 'dm-btn-hub-external-cancel';
      cancelBtn.type = 'button';
      cancelBtn.className = 'dm-btn dm-btn-sm';
      cancelBtn.textContent = this.t('cancel');
      cancelBtn.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        this.state.hubExternalPending = null;
        this.authFeedback = null;
        this.dispatchAuthSubmit({ kind: 'hub_external_cancel' });
        this.renderModal();
      });
      btns.append(cancelBtn);
      topRow.append(statusWrap, btns);
      box.append(topRow);
      card.append(box);
    }
    return card;
  }

  private buildServerSsoBlock(
    base: string,
    serverSso: ServerAuthSsoInfo | null,
    matchedProviders: SsoProviderConfig[],
    hubAccountSignedIn: boolean,
  ): HTMLElement | null {
    if (!serverSso && matchedProviders.length === 0) return null;
    const isZh = this.locale === 'zh-Hans' || this.locale === 'zh-Hant';
    const hubExtById = new Map(
      (this.state.hubExternalProviders ?? []).map((p) => [
        p.id.toLowerCase(),
        {
          provider: p,
          label: (!isZh ? p.labelEn || p.label_en || p.label : p.label) || p.id,
        },
      ]),
    );
    const wrap = this.doc.createElement('div');
    wrap.id = 'dm-auth-sso-section';
    const extList = this.doc.createElement('div');
    extList.id = 'dm-hub-external-providers';
    const ids = new Set<string>();
    const labels = new Set<string>();
    const mode = hubAccountSignedIn ? 'link' : 'login';

    const addEntry = (id: string, label: string, loginUrl?: string, providerId?: string) => {
      const key = id.trim().toLowerCase();
      if ((key && ids.has(key)) || labels.has(label.toLowerCase())) return;
      if (key) ids.add(key);
      labels.add(label.toLowerCase());
      const hubMatch = key ? hubExtById.get(key) : undefined;
      if (hubMatch) {
        const row = this.doc.createElement('div');
        const btn = this.doc.createElement('button');
        btn.type = 'button';
        btn.className = 'dm-btn dm-auth-provider';
        if (hubAccountSignedIn) btn.dataset.hubExternalLink = hubMatch.provider.id;
        else btn.dataset.hubExternalProvider = hubMatch.provider.id;
        btn.append(
          this.t(hubAccountSignedIn ? 'hubExternalLinkBtn' : 'hubExternalBtn').replace('{label}', hubMatch.label),
          this.makePill(this.t('authGlobalBadge')),
        );
        btn.addEventListener('click', () => {
          this.authFeedback = null;
          this.dispatchAuthSubmit({
            kind: 'hub_external_start',
            mode,
            providerId: hubMatch.provider.id,
            ...(base ? { address: base } : {}),
          });
        });
        row.append(btn, this.buildSsoActionRow(base, label, providerId, loginUrl, true));
        extList.append(row);
      } else {
        wrap.append(this.buildSsoActionRow(base, label, providerId, loginUrl, false));
      }
    };

    if (serverSso) {
      const label = (!isZh ? serverSso.labelEn || serverSso.label_en || serverSso.label : serverSso.label) || 'SSO';
      addEntry(serverSso.providerId || serverSso.provider_id || '', label, serverSso.loginUrl || serverSso.login_url || undefined);
    }
    for (const p of matchedProviders) {
      addEntry(p.id, (!isZh ? p.labelEn || p.label : p.label) || p.id, p.loginUrl || undefined, p.id);
    }
    if (extList.childElementCount) wrap.prepend(extList);
    return wrap.childElementCount > 0 ? wrap : null;
  }

  private buildHubStatus(hubAccount: HubAccountSummary, base: string, probe: ServerProbeItem | undefined, signedIn: boolean): HTMLElement {
    const acctCard = this.doc.createElement('div');
    acctCard.id = 'dm-hub-account-card';
    acctCard.className = 'dm-hub-account-card';

    const badges = this.doc.createElement('div');
    badges.className = 'dm-hub-account-badges';
    if (hubAccount.byondVerified) {
      const displayKey = hubAccount.byondDisplayKey || hubAccount.key;
      badges.append(this.makePill(this.t('byondVerifiedBadge').replace('{key}', displayKey), 'ok'));
    } else {
      const suffixed = hubAccount.key.endsWith('@dmrun') ? hubAccount.key : `${hubAccount.key}@dmrun`;
      badges.append(this.makePill(this.t('hubDmrunBadge').replace('{key}', suffixed), 'accent'));
    }
    if (hubAccount.hasDmrunAccount) {
      const label = hubAccount.email
        ? this.t('hubBoundPill').replace('{email}', hubAccount.email)
        : this.t('hubBoundPillNoEmail');
      badges.append(this.makePill(label, 'ok'));
      if (hubAccount.hasPassword === true) {
        badges.append(this.makePill(this.t('hubPasswordSetPill')));
      } else if (hubAccount.hasPassword === false) {
        badges.append(this.makePill(this.t('hubPasswordlessPill')));
      }
    }
    acctCard.append(badges);

    const actions = this.doc.createElement('div');
    actions.className = 'dm-hub-account-actions';

    if (hubAccount.hasDmrunAccount) {
      const pwToggle = this.doc.createElement('button');
      pwToggle.id = 'dm-btn-open-set-password';
      pwToggle.type = 'button';
      pwToggle.className = 'dm-auth-link';
      pwToggle.setAttribute('aria-expanded', String(this.hubSetPasswordOpen));
      pwToggle.textContent = this.t(hubAccount.hasPassword ? 'hubChangePasswordBtn' : 'hubSetPasswordBtn');
      pwToggle.addEventListener('click', () => {
        this.hubSetPasswordOpen = !this.hubSetPasswordOpen;
        this.authFeedback = null;
        this.renderModal();
      });
      actions.append(pwToggle);
    }

    if (hubAccount.byondVerified && !hubAccount.hasDmrunAccount) {
      const bindToggle = this.doc.createElement('button');
      bindToggle.id = 'dm-btn-open-bind-dmrun';
      bindToggle.type = 'button';
      bindToggle.className = 'dm-auth-link';
      bindToggle.setAttribute('aria-expanded', String(this.hubBindFormOpen));
      bindToggle.textContent = this.t('hubBindDmrunBtn');
      bindToggle.addEventListener('click', () => {
        this.authFeedback = null;
        this.hubBindFormOpen = !this.hubBindFormOpen;
        this.renderModal();
      });
      actions.append(bindToggle);
    }

    if (!hubAccount.byondVerified) {
      const claimBtn = this.doc.createElement('button');
      claimBtn.id = 'dm-btn-claim-byond';
      claimBtn.type = 'button';
      claimBtn.className = 'dm-auth-link';
      claimBtn.textContent = this.t('hubClaimByondBtn');
      claimBtn.addEventListener('click', () => {
        this.authFeedback = null;
        this.dispatchAuthSubmit({ kind: 'hub_byond_start', mode: 'link', ...(base ? { address: base } : {}) });
      });
      actions.append(claimBtn);
    }

    const stationSupportsPassport = Boolean(
      probe?.authConfig?.passportHub?.enabled ?? probe?.authConfig?.passport_hub?.enabled,
    );
    const hubPassport = hubAccount.passport || this.adapter.getHubPassport?.() || null;
    if (base && stationSupportsPassport && !signedIn && (hubPassport || this.adapter.mode === 'native')) {
      const applyBtn = this.doc.createElement('button');
      applyBtn.id = 'dm-btn-apply-hub-passport';
      applyBtn.type = 'button';
      applyBtn.className = 'dm-auth-link';
      applyBtn.textContent = this.t('hubApplyToStation');
      applyBtn.addEventListener('click', () => {
        this.dispatchAuthSubmit({
          address: base,
          kind: 'paste_passport',
          ...(hubPassport ? { value: hubPassport, passport: hubPassport } : { useHubPassport: true }),
        });
      });
      actions.append(applyBtn);
    }

    const logoutBtn = this.doc.createElement('button');
    logoutBtn.id = 'dm-btn-hub-logout';
    logoutBtn.type = 'button';
    logoutBtn.className = 'dm-auth-link';
    logoutBtn.textContent = this.t('hubLogoutBtn');
    logoutBtn.addEventListener('click', () => {
      this.authTab = null;
      this.state.hubAccount = null;
      this.state.hubSetupPending = null;
      this.state.hubByondPending = null;
      this.state.hubExternalPending = null;
      this.hubBindFormOpen = false;
      this.hubBindCode = '';
      this.hubBindPassword = '';
      this.hubSetPasswordOpen = false;
      this.hubSetPasswordDraft = '';
      this.dispatchAuthSubmit({ kind: 'hub_logout' });
      this.renderTitlebar();
      this.renderBody();
      this.renderModal();
    });
    badges.append(logoutBtn);
    if (actions.childElementCount) acctCard.append(actions);

    if (this.hubSetPasswordOpen && hubAccount.hasDmrunAccount) {
      const pwForm = this.doc.createElement('form');
      pwForm.id = 'dm-hub-set-password-form';
      pwForm.className = 'dm-inline-pw-form';
      const pwIn = this.doc.createElement('input');
      pwIn.id = 'dm-hub-new-password';
      pwIn.type = 'password';
      pwIn.className = 'dm-input';
      pwIn.autocomplete = 'new-password';
      pwIn.minLength = 8;
      pwIn.required = true;
      pwIn.placeholder = this.t('hubSetPasswordPh');
      pwIn.value = this.hubSetPasswordDraft;
      pwIn.addEventListener('input', () => { this.hubSetPasswordDraft = pwIn.value; });
      const pwSub = this.doc.createElement('button');
      pwSub.id = 'dm-hub-set-password-submit';
      pwSub.type = 'submit';
      pwSub.className = 'dm-btn dm-btn-primary dm-btn-sm';
      pwSub.textContent = this.t('hubSetPasswordSubmit');
      pwForm.append(pwIn, pwSub);
      pwForm.addEventListener('submit', (e) => {
        e.preventDefault();
        const password = pwIn.value;
        if (Array.from(password).length < 8) return;
        this.authFeedback = null;
        this.hubSetPasswordDraft = '';
        this.hubSetPasswordOpen = false;
        this.dispatchAuthSubmit({ kind: 'hub_set_password', password });
      });
      acctCard.append(pwForm);
    }

    return acctCard;
  }

  private async copyText(text: string): Promise<boolean> {
    try {
      if (this.win.navigator?.clipboard?.writeText) {
        await this.win.navigator.clipboard.writeText(text);
        return true;
      }
    } catch { /* fall through to textarea copy fallback */ }
    try {
      const ta = this.doc.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      ta.style.pointerEvents = 'none';
      this.doc.body.append(ta);
      ta.focus();
      ta.select();
      const ok = typeof this.doc.execCommand === 'function' ? this.doc.execCommand('copy') : false;
      ta.remove();
      return ok;
    } catch {
      return false;
    }
  }

  private buildByondWaitBox(pending: HubByondPendingState, base: string): HTMLElement {
    const box = this.doc.createElement('div');
    box.className = 'dm-byond-wait';

    const topRow = this.doc.createElement('div');
    topRow.className = 'dm-byond-wait-head';
    const statusWrap = this.doc.createElement('div');
    statusWrap.className = 'dm-byond-wait-status';
    const pulse = this.doc.createElement('span');
    pulse.className = 'dm-byond-pulse';
    const statusText = this.doc.createElement('span');
    statusText.textContent = this.t('byondWaiting');
    statusWrap.append(pulse, statusText);

    const hasByondUrl = /^byond:\/\//i.test(pending.byondUrl);
    const btns = this.doc.createElement('div');
    btns.className = 'dm-byond-wait-btns';
    if (hasByondUrl) {
      const reopen = this.doc.createElement('a');
      reopen.id = 'dm-btn-byond-reopen';
      reopen.className = 'dm-btn dm-btn-sm';
      reopen.href = pending.byondUrl;
      reopen.textContent = this.t('byondReopen');
      reopen.addEventListener('click', (e) => {
        if (this.adapter.mode === 'native') {
          e.preventDefault();
          this.adapter.openExternal(pending.byondUrl);
        }
      });
      btns.append(reopen);
    }
    const cancelBtn = this.doc.createElement('button');
    cancelBtn.id = 'dm-btn-byond-cancel';
    cancelBtn.type = 'button';
    cancelBtn.className = 'dm-btn dm-btn-sm';
    cancelBtn.textContent = this.t('cancel');
    cancelBtn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      this.state.hubByondPending = null;
      this.hubFallbackCode = '';
      this.authFeedback = null;
      this.dispatchAuthSubmit({ kind: 'hub_byond_cancel' });
      this.renderModal();
    });
    btns.append(cancelBtn);
    topRow.append(statusWrap, btns);

    let addrRow: HTMLElement | null = null;
    if (hasByondUrl) {
      addrRow = this.doc.createElement('div');
      addrRow.className = 'dm-byond-addr-row';
      const addrIn = this.doc.createElement('input');
      addrIn.id = 'dm-byond-addr';
      addrIn.type = 'text';
      addrIn.readOnly = true;
      addrIn.className = 'dm-input dm-byond-addr-input';
      addrIn.value = pending.byondUrl;
      addrIn.addEventListener('focus', () => addrIn.select());
      addrIn.addEventListener('click', () => addrIn.select());

      const copyBtn = this.doc.createElement('button');
      copyBtn.id = 'dm-btn-byond-copy';
      copyBtn.type = 'button';
      copyBtn.className = 'dm-btn dm-btn-sm';
      copyBtn.textContent = this.t('byondCopyAddr');
      let resetTimer: ReturnType<typeof setTimeout> | undefined;
      copyBtn.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        void this.copyText(pending.byondUrl).then((copied) => {
          if (!copied || !copyBtn.isConnected) return;
          copyBtn.textContent = this.t('byondCopied');
          if (resetTimer) clearTimeout(resetTimer);
          resetTimer = setTimeout(() => {
            if (copyBtn.isConnected) copyBtn.textContent = this.t('byondCopyAddr');
          }, 1800);
        });
      });
      addrRow.append(addrIn, copyBtn);
    }

    const fbHint = this.doc.createElement('div');
    fbHint.className = 'dm-byond-fallback-hint';
    fbHint.textContent = this.t('byondFallbackHint');

    const fbForm = this.doc.createElement('form');
    fbForm.className = 'dm-byond-fallback-row';
    const codeIn = this.doc.createElement('input');
    codeIn.id = 'dm-byond-fallback-code';
    codeIn.type = 'text';
    codeIn.className = 'dm-input';
    codeIn.style.flex = '1';
    codeIn.maxLength = 16;
    codeIn.placeholder = this.t('byondFallbackPh');
    codeIn.value = this.hubFallbackCode;
    codeIn.addEventListener('input', () => { this.hubFallbackCode = codeIn.value; });

    const redeemBtn = this.doc.createElement('button');
    redeemBtn.id = 'dm-btn-byond-redeem';
    redeemBtn.type = 'submit';
    redeemBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    redeemBtn.textContent = this.t('byondFallbackBtn');

    fbForm.append(codeIn, redeemBtn);
    fbForm.addEventListener('submit', (e) => {
      e.preventDefault();
      const code = codeIn.value.trim();
      if (!code) return;
      this.dispatchAuthSubmit({
        kind: 'hub_byond_redeem',
        code,
        mode: pending.mode,
        ...(base ? { address: base } : {}),
      });
    });

    if (addrRow) box.append(topRow, addrRow, fbHint, fbForm);
    else box.append(topRow, fbHint, fbForm);
    return box;
  }

  private buildBindDmrunForm(): HTMLElement {
    const form = this.doc.createElement('form');
    form.id = 'dm-bind-dmrun-form';
    form.className = 'dm-bind-form';

    const title = this.doc.createElement('div');
    title.className = 'dm-bind-form-title';
    title.textContent = this.t('hubBindDmrunTitle');

    const emailIn = this.doc.createElement('input');
    emailIn.id = 'dm-bind-email';
    emailIn.name = 'email';
    emailIn.type = 'email';
    emailIn.className = 'dm-input';
    emailIn.placeholder = this.t('authEmailPh');
    emailIn.value = this.hubBindEmail;
    emailIn.required = true;
    emailIn.addEventListener('input', () => { this.hubBindEmail = emailIn.value; });

    const codeRow = this.doc.createElement('div');
    codeRow.className = 'dm-bind-code-row';
    const codeIn = this.doc.createElement('input');
    codeIn.id = 'dm-bind-code';
    codeIn.name = 'code';
    codeIn.type = 'text';
    codeIn.className = 'dm-input';
    codeIn.style.flex = '1';
    codeIn.inputMode = 'numeric';
    codeIn.maxLength = 6;
    codeIn.placeholder = this.t('authCodePh');
    codeIn.value = this.hubBindCode;
    codeIn.required = true;
    codeIn.addEventListener('input', () => { this.hubBindCode = codeIn.value; });

    const sendBtn = this.doc.createElement('button');
    sendBtn.id = 'dm-btn-bind-send-code';
    sendBtn.type = 'button';
    sendBtn.className = 'dm-btn dm-btn-sm';
    const secs = Math.max(0, Math.ceil((this.authCooldownUntil - Date.now()) / 1000));
    sendBtn.disabled = secs > 0;
    sendBtn.textContent = secs > 0 ? `${this.t('authSendCode')} (${secs}s)` : this.t('authSendCode');
    sendBtn.addEventListener('click', () => {
      const email = emailIn.value.trim();
      if (!email) return;
      this.hubBindEmail = email;
      this.dispatchAuthSubmit({
        kind: 'hub_send_code',
        email,
        purpose: 'bind',
      });
    });
    codeRow.append(codeIn, sendBtn);

    const passIn = this.doc.createElement('input');
    passIn.id = 'dm-bind-password';
    passIn.name = 'password';
    passIn.type = 'password';
    passIn.className = 'dm-input';
    passIn.placeholder = this.t('hubBindPasswordOptPh');
    passIn.value = this.hubBindPassword;
    passIn.required = false;
    passIn.addEventListener('input', () => { this.hubBindPassword = passIn.value; });

    const keyIn = this.doc.createElement('input');
    keyIn.id = 'dm-bind-key';
    keyIn.name = 'key';
    keyIn.type = 'text';
    keyIn.className = 'dm-input';
    keyIn.maxLength = 24;
    keyIn.placeholder = this.t('hubBindKeyPh');
    keyIn.value = this.hubBindKey;
    keyIn.addEventListener('input', () => { this.hubBindKey = keyIn.value; });

    const submitBtn = this.doc.createElement('button');
    submitBtn.id = 'dm-btn-bind-submit';
    submitBtn.type = 'submit';
    submitBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    submitBtn.textContent = this.t('hubBindSubmit');

    form.append(title, emailIn, codeRow, passIn, keyIn, submitBtn);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const email = emailIn.value.trim();
      const code = codeIn.value.trim();
      const password = passIn.value;
      const key = keyIn.value.trim();
      if (!email || !code) return;
      if (password && Array.from(password).length < 8) {
        this.authFeedback = { text: this.t('hubSetPasswordPh'), isError: true };
        this.renderModal();
        return;
      }
      this.dispatchAuthSubmit({
        kind: 'hub_bind_dmrun',
        email,
        code,
        ...(password ? { password } : {}),
        ...(key ? { key } : {}),
      });
    });
    return form;
  }

  private buildSsoActionRow(address: string, label: string, providerId?: string, loginUrl?: string, fallback = false): HTMLElement {
    const row = this.doc.createElement('div');
    row.className = fallback ? 'dm-auth-fallback' : 'dm-auth-provider-row';
    const btn = this.doc.createElement('button');
    btn.type = 'button';
    btn.className = fallback ? 'dm-auth-link' : 'dm-btn dm-auth-provider';
    btn.dataset.ssoProvider = providerId ?? 'server';
    if (fallback) {
      btn.textContent = this.t('authStationOnly');
      btn.setAttribute('aria-label', btn.textContent + ' · ' + label);
    } else {
      btn.append(this.t('authSsoBtn').replace('{label}', label), this.makePill(this.t('authStationBadge')));
    }
    btn.addEventListener('click', () => {
      this.adapter.startSso({ address, ...(providerId ? { providerId } : {}), action: 'entry' });
    });
    row.append(btn);
    if (loginUrl) {
      const portal = this.doc.createElement('button');
      portal.type = 'button';
      portal.className = fallback ? 'icon-btn' : 'icon-btn icon-btn-bordered';
      const tip = this.t('authSsoPortal').replace('{label}', label);
      portal.title = tip;
      portal.setAttribute('aria-label', tip);
      this.setIcon(portal, ICONS.external);
      portal.addEventListener('click', () => this.adapter.openExternal(loginUrl));
      row.append(portal);
    }
    return row;
  }

  private makePill(text: string, variant = ''): HTMLSpanElement {
    const p = this.doc.createElement('span');
    p.className = variant ? `dm-pill ${variant}` : 'dm-pill';
    p.textContent = text;
    return p;
  }

  private makeStatusPill(online: boolean | null, closedLabel?: UnifiedStation['closedLabel']): HTMLSpanElement {
    if (closedLabel) return this.makePill(this.t(closedLabel));
    const p = this.doc.createElement('span');
    p.className = `dm-pill ${online === true ? 'ok' : online === false ? 'bad' : ''}`;
    const dot = this.doc.createElement('span');
    dot.className = `dm-status-dot ${online === true ? 'online' : online === false ? 'offline' : ''}`;
    const txt = this.doc.createElement('span');
    txt.textContent = this.t(online === true ? 'online' : online === false ? 'offline' : 'unknownStatus');
    p.append(dot, txt);
    return p;
  }

  dispose(): void {
    this.disposed = true;
    this.cancelPendingWindowDrag?.();
    this.cancelPendingWindowDrag = null;
    this.trackStudioDraft();
    this.stopHeroRotation();
    this.stopHeroBannerRotation();
    this.adapter.dispose?.();
    clearTimeout(this.toastTimer);
    clearTimeout(this.launchingResetTimer);
    this.listeners.abort();
    this.root.remove();
  }
}

/** Standalone entry point for `client/dist/launcher-web/` (Cloudflare deployment). */
export function bootWebLauncher(doc: Document = document): { app: LauncherApp; settings: SettingsOverlay; adapter: WebLauncherAdapter } {
  const link = linkLook();
  const initialLocale: Locale = link.locale ?? normalizeLocale(typeof navigator !== 'undefined' ? navigator.language : 'zh-Hans');
  const mount = doc.getElementById('launcher-root') ?? doc.body;
  const settingsMount = doc.getElementById('settings-overlay-root') ?? doc.body;

  const adapter = new WebLauncherAdapter();
  let appRef: LauncherApp | null = null;

  const settings = new SettingsOverlay({
    doc,
    mount: settingsMount,
    isNative: false,
    locale: initialLocale,
    callbacks: {
      onUpdateSettings: (patch) => adapter.updateSettings(patch),
      onSetTelemetryStream: () => {},
      onSaveSsoProviders: (providers) => {
        adapter.saveSsoProviders(providers);
        appRef?.applySettingsState({ ssoProviders: providers });
      },
      onSaveDirectoryMirrors: (mirrors, restoreDefaults) => {
        adapter.saveDirectoryMirrors(mirrors, restoreDefaults);
        appRef?.applySettingsState({ directoryMirrors: mirrors });
      },
      onLocaleChange: (loc) => appRef?.setLocale(loc),
      onThemeChange: (mode) => appRef?.setThemeMode(mode),
    },
  });

  const app = new LauncherApp({
    doc,
    mount,
    adapter,
    settingsOverlay: settings,
    locale: initialLocale,
    themeMode: link.themeMode,
    onOpenSettings: (section) => settings.toggle(section),
    onThemeChange: (mode) => settings.applySettingsState({ themeMode: mode }),
  });
  appRef = app;
  (doc.defaultView as unknown as { dmrunWebLauncher?: LauncherApp }) &&
    ((doc.defaultView as unknown as { dmrunWebLauncher?: LauncherApp }).dmrunWebLauncher = app);
  return { app, settings, adapter };
}

const noAutoBoot = (globalThis as { __DMRUN_LAUNCHER_NO_AUTO_BOOT__?: boolean }).__DMRUN_LAUNCHER_NO_AUTO_BOOT__;
if (!noAutoBoot && typeof document !== 'undefined' && document.body?.dataset?.launcherMode === 'web') {
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', () => bootWebLauncher(), { once: true });
  } else {
    bootWebLauncher();
  }
}
