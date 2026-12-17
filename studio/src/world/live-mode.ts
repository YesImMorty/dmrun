import { api, el, field, input, modal, mono, muted, row, select, toast } from "../tools-host";
import {
  clonePrefab,
  inferAtomKind,
  MapDocument,
  type SaveTileEdit,
} from "./map-doc";
import type { PrefabDto, ProjectIndexV2, VarEntry } from "./project-types";
import { tr } from "./copy";

const POLL_INTERVAL_MS = 1500;
const START_REQUEST_TIMEOUT_MS = 25_000;
const STOP_REQUEST_TIMEOUT_MS = 10_000;
const CLIENT_CONNECT_WAIT_MS = 5_000;
const CLIENT_CONNECT_POLL_MS = 250;
const MAX_CAPTURE_DIM = 64;

function liveText(zh: string, en: string): string {
  return document.documentElement.lang?.toLowerCase().startsWith("zh") ? zh : en;
}

function isEmbeddedInNativeApp(): boolean {
  if (window.parent === window) return false;
  try {
    return new URLSearchParams(window.location.search).get("embed") === "1";
  } catch {
    return false;
  }
}

function isLoopbackHost(host: string): boolean {
  const h = host.trim().toLowerCase();
  return h === "127.0.0.1" || h === "localhost" || h === "[::1]" || h === "::1";
}

export function isRemoteStudioOrigin(): boolean {
  if (typeof document !== "undefined") {
    const meta = document.querySelector?.('meta[name="dmrun-studio-remote"]');
    if (meta?.getAttribute("content")?.trim() === "1") {
      return true;
    }
  }
  if (typeof window === "undefined" || !window.location?.hostname) return false;
  return !isLoopbackHost(window.location.hostname);
}

export function isUnreachableRemoteLoopback(rawUrl: string): boolean {
  if (!rawUrl || !isRemoteStudioOrigin()) return false;
  try {
    const base = typeof window !== "undefined" && window.location?.origin ? window.location.origin : undefined;
    const parsed = base ? new URL(rawUrl, base) : new URL(rawUrl);
    return isLoopbackHost(parsed.hostname);
  } catch {
    return false;
  }
}

export function buildLiveClientUrl(rawUrl: string): string {
  if (!rawUrl) return "";
  try {
    const base = typeof window !== "undefined" && window.location?.origin ? window.location.origin : undefined;
    const parsed = base ? new URL(rawUrl, base) : new URL(rawUrl);
    if (isLoopbackHost(parsed.hostname)) {
      if (isRemoteStudioOrigin()) return "";
      parsed.searchParams.set("autoconnect", "1");
      parsed.searchParams.set("player", "Mapper");
    }
    return parsed.href;
  } catch {
    return rawUrl;
  }
}

export interface LiveClientInfo {
  ckey: string;
  key: string;
  mob_id: number | null;
  mob_path: string | null;
  mob_name: string | null;
  x: number | null;
  y: number | null;
  z: number | null;
  is_ghost: boolean;
}

export interface LiveClientsResponse {
  ok?: boolean;
  paused?: boolean;
  tick?: number;
  clients?: LiveClientInfo[];
}

export interface LiveControlResponse {
  ok?: boolean;
  action?: string;
  ckey?: string;
  mob_id?: number;
  mob_path?: string;
  x?: number | null;
  y?: number | null;
  z?: number | null;
  paused?: boolean;
  error?: string;
  message?: string;
}

export type LiveSessionPhase = "idle" | "booting" | "ready" | "error";

export interface StudioLiveInstanceInfo {
  id: string;
  name: string;
  base_url: string;
  public_url?: string | null;
  has_admin_token?: boolean;
  external_managed?: boolean;
}

export interface LiveCurrentMapInfo {
  name: string;
  map_path?: string | null;
  map_files?: string[];
  config_filename?: string | null;
}

export interface LiveZLevelInfo {
  z: number;
  name: string;
  traits?: string[];
  is_station?: boolean;
}

export interface LiveAreaInfo {
  area_id: number;
  path: string;
  name: string;
  min_x: number;
  min_y: number;
  max_x: number;
  max_y: number;
  width: number;
  height: number;
  tile_count: number;
  is_ruin?: boolean;
  is_default_space?: boolean;
}

export interface LiveStatusResponse {
  active?: boolean;
  state?: string;
  status?: string;
  paused?: boolean;
  running?: boolean;
  tick?: number;
  ticks?: number;
  tick_count?: number;
  exit_code?: number | null;
  elapsed_ms?: number;
  http_url?: string | null;
  public_url?: string | null;
  target_url?: string | null;
  url?: string | null;
  instance_id?: string | null;
  instance_name?: string | null;
  studio_instances?: StudioLiveInstanceInfo[];
  dme?: string | null;
  map_path?: string | null;
  mode?: string | null;
  boot_logs?: string[];
  logs?: string[];
  snapshots?: string[];
  checkpoints?: string[];
  error?: string | null;
  maxx?: number;
  maxy?: number;
  maxz?: number;
  world_maxx?: number;
  world_maxy?: number;
  world_maxz?: number;
  station_z_levels?: number[];
  current_map?: LiveCurrentMapInfo | null;
  z_levels?: LiveZLevelInfo[];
}

export interface LiveVvAtomSummary {
  id: number | string;
  path?: string;
  type?: string;
  type_path?: string;
  name?: string;
  icon_state?: string;
  dir?: number;
  kind?: string;
}

export interface LiveVvVarEntry {
  name: string;
  value: string;
  defaultValue?: string;
  isOwn: boolean;
}

export interface LiveMappingCallbacks {
  getDoc: () => MapDocument;
  getIndex: () => ProjectIndexV2 | undefined;
  getActiveBrush: () => PrefabDto;
  getSelectedTile: () => { x: number; y: number } | null;
  isSelectedTileExplicit?: () => boolean;
  getControlTargetTile?: () => { x: number; y: number; z: number };
  getSelectionRect: () => { x: number; y: number; width: number; height: number } | null;
  getViewportCaptureBounds: () => { x: number; y: number; z: number; width: number; height: number };
  onDocMutated: () => void;
  onStateChanged: () => void;
  onRequestVvFocus: () => void;
  onJumpToTile?: (x: number, y: number, z: number) => void;
  onOpenWorkspaceMap?: (relPath: string) => Promise<void>;
  onAdoptVirtualDoc?: (doc: MapDocument) => Promise<void> | void;
  isWorkspaceReadonly?: () => boolean;
}

function safeHttpUrl(raw: string | null | undefined): string {
  if (!raw || !raw.trim()) return "";
  try {
    const base = typeof window !== "undefined" && window.location?.origin ? window.location.origin : undefined;
    const parsed = base ? new URL(raw.trim(), base) : new URL(raw.trim());
    if (parsed.protocol === "http:" || parsed.protocol === "https:") {
      return parsed.href;
    }
  } catch {
    // ignore invalid url
  }
  return "";
}

export function resolveLiveClientDisplayUrl(
  resp: Pick<LiveStatusResponse, "public_url" | "http_url" | "target_url" | "url">,
  matchedInst?: Pick<StudioLiveInstanceInfo, "public_url"> | null,
  remote = isRemoteStudioOrigin(),
): string {
  const candidates = [
    safeHttpUrl(resp.public_url),
    safeHttpUrl(matchedInst?.public_url),
    safeHttpUrl(resp.http_url),
    safeHttpUrl(resp.target_url),
    safeHttpUrl(resp.url),
  ].filter(Boolean);
  if (candidates.length === 0) return "";
  if (remote) {
    const nonLoopback = candidates.find((u) => {
      try {
        return !isLoopbackHost(new URL(u).hostname);
      } catch {
        return false;
      }
    });
    if (nonLoopback) return nonLoopback;
  }
  return candidates[0];
}

function formatLiveValue(val: unknown): string {
  if (val === null || val === undefined) return "null";
  if (typeof val === "string") return val;
  if (typeof val === "number" || typeof val === "boolean") return String(val);
  try {
    return JSON.stringify(val);
  } catch {
    return String(val);
  }
}

function normalizePrefab(raw: unknown): PrefabDto | null {
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Record<string, unknown>;
  const path = typeof obj.path === "string"
    ? obj.path
    : typeof obj.type === "string"
    ? obj.type
    : typeof obj.type_path === "string"
    ? obj.type_path
    : "";
  if (!path) return null;

  const vars: VarEntry[] = [];
  if (Array.isArray(obj.vars)) {
    for (const v of obj.vars) {
      if (v && typeof v === "object") {
        const vo = v as Record<string, unknown>;
        const k = typeof vo.key === "string" ? vo.key : typeof vo.name === "string" ? vo.name : "";
        if (k) vars.push({ key: k, value: formatLiveValue(vo.value) });
      }
    }
  } else if (obj.vars && typeof obj.vars === "object") {
    for (const [k, v] of Object.entries(obj.vars as Record<string, unknown>)) {
      vars.push({ key: k, value: formatLiveValue(v) });
    }
  }

  return {
    kind: typeof obj.kind === "string" && obj.kind ? obj.kind : inferAtomKind(path),
    path,
    vars,
  };
}

function parseLiveVvTileResponse(resp: unknown): LiveVvAtomSummary[] {
  let list: unknown[] = [];
  if (Array.isArray(resp)) {
    list = resp;
  } else if (resp && typeof resp === "object") {
    const r = resp as Record<string, unknown>;
    const direct = r.atoms ?? r.objects ?? r.items ?? r.contents;
    if (Array.isArray(direct)) {
      list = direct;
    } else {
      const combined: unknown[] = [];
      if (Array.isArray(r.movables)) combined.push(...r.movables);
      if (r.turf && typeof r.turf === "object") combined.push(r.turf);
      if (r.area && typeof r.area === "object") combined.push(r.area);
      list = combined;
    }
  }
  if (!Array.isArray(list)) return [];

  const out: LiveVvAtomSummary[] = [];
  for (const item of list) {
    if (!item || typeof item !== "object") continue;
    const o = item as Record<string, unknown>;
    const id = o.id ?? o.obj_id ?? o.ref;
    if (id === undefined || id === null) continue;
    const path = String(o.path ?? o.type ?? o.type_path ?? "/datum");
    out.push({
      id: typeof id === "number" || typeof id === "string" ? id : String(id),
      path,
      name: typeof o.name === "string" ? o.name : undefined,
      icon_state: typeof o.icon_state === "string" ? o.icon_state : undefined,
      dir: typeof o.dir === "number" ? o.dir : undefined,
      kind: typeof o.kind === "string" ? o.kind : inferAtomKind(path),
    });
  }
  return out;
}

function parseLiveVvObjResponse(resp: unknown): {
  id: string;
  path: string;
  name: string;
  kind: string;
  vars: LiveVvVarEntry[];
} {
  const obj = (resp && typeof resp === "object" ? resp : {}) as Record<string, unknown>;
  const id = String(obj.id ?? obj.obj_id ?? "");
  const path = String(obj.path ?? obj.type ?? obj.type_path ?? "");
  const name = typeof obj.name === "string" ? obj.name : "";
  const kind = typeof obj.kind === "string" && obj.kind ? obj.kind : inferAtomKind(path);

  const byName = new Map<string, LiveVvVarEntry>();

  const ingestMap = (raw: unknown, isOwn: boolean) => {
    if (!raw || typeof raw !== "object") return;
    if (Array.isArray(raw)) {
      for (const entry of raw) {
        if (!entry || typeof entry !== "object") continue;
        const e = entry as Record<string, unknown>;
        const k = typeof e.name === "string" ? e.name : typeof e.key === "string" ? e.key : "";
        if (!k) continue;
        const valStr = formatLiveValue(e.value);
        const defStr = e.default !== undefined ? formatLiveValue(e.default) : undefined;
        const ownFlag = typeof e.is_own === "boolean"
          ? e.is_own
          : typeof e.modified === "boolean"
          ? e.modified
          : typeof e.overridden === "boolean"
          ? e.overridden
          : isOwn;
        const prev = byName.get(k);
        byName.set(k, {
          name: k,
          value: valStr,
          defaultValue: defStr ?? prev?.defaultValue ?? (!ownFlag ? valStr : undefined),
          isOwn: ownFlag || Boolean(prev?.isOwn),
        });
      }
      return;
    }
    for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
      const valStr = formatLiveValue(v);
      const prev = byName.get(k);
      if (isOwn) {
        byName.set(k, {
          name: k,
          value: valStr,
          defaultValue: prev?.defaultValue,
          isOwn: true,
        });
      } else if (prev) {
        prev.defaultValue = valStr;
      } else {
        byName.set(k, {
          name: k,
          value: valStr,
          defaultValue: valStr,
          isOwn: false,
        });
      }
    }
  };

  ingestMap(obj.default_vars ?? obj.defaults, false);
  ingestMap(obj.vars, false);
  ingestMap(obj.own_vars ?? obj.overrides ?? obj.modified_vars, true);

  const vars = Array.from(byName.values()).sort((a, b) => {
    if (a.isOwn !== b.isOwn) return a.isOwn ? -1 : 1;
    return a.name.localeCompare(b.name);
  });

  return { id, path, name, kind, vars };
}

export class LiveMappingController {
  readonly barEl: HTMLElement;
  readonly splitPaneEl: HTMLElement;
  readonly splitResizerEl: HTMLElement;
  readonly vvPanelEl: HTMLElement;

  private barOpen = false;
  private splitOpen = false;
  private logsExpanded = false;
  private phase: LiveSessionPhase = "idle";
  private sessionMode: "managed" | "attached" | "" = "";
  private paused = true;
  private tick = 0;
  private httpUrl = "";
  private instanceId = "";
  private instanceName = "";
  private studioInstances: StudioLiveInstanceInfo[] = [];
  private selectedStudioInstanceId = "";
  private pendingAutoAttachInstanceId = "";
  private errorMsg = "";
  private bootLogs: string[] = [];
  private snapshots: string[] = [];
  private stationZLevels: number[] = [];
  private liveMaxX = 255;
  private liveMaxY = 255;
  private liveMaxZ = 1;
  private liveCurrentMap: LiveCurrentMapInfo | null = null;
  private liveZLevels: LiveZLevelInfo[] = [];
  private selectedSnapshot = "";
  private checkpointSeq = 1;
  private busyAction = false;
  private stopping = false;
  private checkedInitialStatus = false;

  // Connected live clients & explicit target selector (prevents accidental hijacking of other players)
  private liveClients: LiveClientInfo[] = [];
  private selectedClientCkey = "";
  private actorToolsOpen = false;
  private clientsFetchInFlight = false;
  private lastClientsFetchMs = 0;

  // Attach form persisted inputs
  private attachUrlValue = "http://127.0.0.1:8380";
  private attachTokenValue = "";
  private checkpointInputValue = "";

  // Polling & boot timing state
  private pollTimer = 0;
  private pollInFlight = false;
  private bootElapsedTimer = 0;
  private bootStartedAtMs = 0;
  private elapsedMs = 0;
  private startAbortCtrl: AbortController | null = null;
  private sessionOpSeq = 0;

  // Split-pane iframe element (kept alive across bar re-renders!)
  private iframeEl: HTMLIFrameElement;
  private splitNoticeEl: HTMLElement;
  private iframeLoadedUrl = "";
  private splitUrlBadge: HTMLElement;
  private splitOpenTabLink: HTMLAnchorElement;

  // Live VV state
  private vvTile: { x: number; y: number; z: number } | null = null;
  private vvAtoms: LiveVvAtomSummary[] = [];
  private vvSelectedId: string | null = null;
  private vvSelectedObj: { id: string; path: string; name: string; kind: string; vars: LiveVvVarEntry[] } | null = null;
  private vvTileLoading = false;
  private vvObjLoading = false;
  private vvVarFilter = "";
  private vvError = "";

  // Live Bar persistent refs for flicker-free poll updates
  private renderedPhase: LiveSessionPhase | null = null;
  private statusPillEl: HTMLElement | null = null;
  private pushBtnEl: HTMLButtonElement | null = null;
  private bootPillEl: HTMLElement | null = null;
  private bootTailEl: HTMLElement | null = null;
  private bootLogsEl: HTMLElement | null = null;
  // Live VV persistent DOM sections
  private vvHeadEl: HTMLElement;
  private vvAtomsEl: HTMLElement;
  private vvVarsEl: HTMLElement;

  constructor(
    private cb: LiveMappingCallbacks,
    private signal: AbortSignal,
  ) {
    this.barEl = el("div", "wb-live-bar");
    this.barEl.hidden = true;

    // Split-Pane WebGPU Preview (persisted iframe so status polls don't reload it!)
    this.splitUrlBadge = el("span", "wb-live-split-url mono", "");
    this.splitOpenTabLink = el("a", "wb-icon-mini", "↗");
    this.splitOpenTabLink.target = "_blank";
    this.splitOpenTabLink.rel = "noopener noreferrer";
    this.splitOpenTabLink.title = tr("liveOpenTab");
    this.splitOpenTabLink.onclick = (e) => {
      if (isEmbeddedInNativeApp()) {
        e.preventDefault();
        const href = this.splitOpenTabLink.href;
        if (href) {
          const targetOrigin = window.location.origin && window.location.origin !== "null" ? window.location.origin : "*";
          window.parent.postMessage({ type: "dmrun:open-external-url", url: href }, targetOrigin);
        }
      }
    };

    const reloadBtn = el("button", "wb-icon-mini", "↻");
    reloadBtn.type = "button";
    reloadBtn.title = tr("liveReloadView");
    reloadBtn.onclick = () => {
      if (this.iframeLoadedUrl) {
        const cur = this.iframeLoadedUrl;
        this.iframeEl.src = "about:blank";
        requestAnimationFrame(() => {
          if (!this.signal.aborted && this.splitOpen) this.iframeEl.src = cur;
        });
      }
    };

    const closeSplitBtn = el("button", "wb-icon-mini", "×");
    closeSplitBtn.type = "button";
    closeSplitBtn.title = tr("liveSplitClose");
    closeSplitBtn.onclick = () => {
      this.setSplitOpen(false);
    };

    this.iframeEl = el("iframe", "wb-live-iframe");
    this.iframeEl.name = "dmrun-live-preview";
    this.iframeEl.setAttribute("title", tr("liveWebGpuView"));
    this.iframeEl.setAttribute("allow", "fullscreen; pointer-lock");

    this.splitNoticeEl = el("div", "wb-live-split-notice");
    this.splitNoticeEl.hidden = true;

    const splitHead = el(
      "div",
      "wb-live-split-head",
      el("span", "wb-live-split-title", tr("liveWebGpuView")),
      this.splitUrlBadge,
      el("div", "wb-live-split-acts", reloadBtn, this.splitOpenTabLink, closeSplitBtn),
    );

    this.splitPaneEl = el("section", "wb-live-split", splitHead, this.splitNoticeEl, this.iframeEl);
    this.splitPaneEl.hidden = true;

    this.splitResizerEl = el("div", "wb2-resizer wb-live-split-resizer");
    this.splitResizerEl.hidden = true;
    this.wireSplitResizer();

    // Live VV Inspector Panel
    this.vvHeadEl = el("div", "wb-insp-head wb-vv-head");
    this.vvAtomsEl = el("div", "wb-vv-atoms-sec");
    this.vvVarsEl = el("div", "wb-vv-vars-sec");
    this.vvPanelEl = el("div", "wb-vv-panel", this.vvHeadEl, this.vvAtomsEl, this.vvVarsEl);

    signal.addEventListener("abort", () => {
      this.stopPolling();
      this.stopBootTimer();
      this.startAbortCtrl?.abort();
      this.startAbortCtrl = null;
    }, { once: true });

    window.addEventListener(
      "beforeunload",
      (ev) => {
        if (this.isAttachedExternal() && this.paused) {
          ev.preventDefault();
          ev.returnValue = liveText(
            "当前挂载的在线服务器仍处于暂停状态，关闭页面不会自动恢复运行！",
            "The attached live server is still PAUSED; closing this tab will NOT resume it!",
          );
        }
      },
      { signal },
    );

    window.addEventListener(
      "dmrun-studio-attach-instance",
      (ev) => {
        const detail = (ev as CustomEvent<{ instanceId?: string }>).detail;
        const id = typeof detail?.instanceId === "string" ? detail.instanceId.trim() : "";
        if (id) this.requestAutoAttachInstance(id);
      },
      { signal },
    );

    const initialInstance =
      document.documentElement.dataset.pendingLiveInstance?.trim() ||
      (() => {
        try {
          return new URLSearchParams(window.location.search).get("instance")?.trim() || "";
        } catch {
          return "";
        }
      })();
    if (initialInstance) {
      delete document.documentElement.dataset.pendingLiveInstance;
      queueMicrotask(() => {
        if (!this.signal.aborted) {
          this.requestAutoAttachInstance(initialInstance);
        }
      });
    }

    this.renderBar();
    this.renderVvPanel();
  }

  get isOpen(): boolean {
    return this.barOpen;
  }

  get isActive(): boolean {
    return this.phase === "booting" || this.phase === "ready";
  }

  get isReady(): boolean {
    return this.phase === "ready";
  }

  get isSplitOpen(): boolean {
    return this.splitOpen && this.phase === "ready" && Boolean(this.httpUrl);
  }

  get currentPhase(): LiveSessionPhase {
    return this.phase;
  }

  toggleBar(): void {
    this.barOpen = !this.barOpen;
    this.barEl.hidden = !this.barOpen;
    if (this.barOpen && (!this.checkedInitialStatus || this.phase === "idle") && !api.demo) {
      this.checkedInitialStatus = true;
      void this.fetchStatus(true);
    }
    this.renderBar();
    this.cb.onStateChanged();
  }

  openBar(): void {
    if (!this.barOpen) {
      this.barOpen = true;
      this.barEl.hidden = false;
      if ((!this.checkedInitialStatus || this.phase === "idle") && !api.demo) {
        this.checkedInitialStatus = true;
        void this.fetchStatus(true);
      }
      this.renderBar();
      this.cb.onStateChanged();
    }
  }

  requestAutoAttachInstance(instanceId: string): void {
    const targetId = instanceId.trim();
    if (!targetId || this.signal.aborted) return;
    if (document.documentElement.dataset.pendingLiveInstance === targetId) {
      delete document.documentElement.dataset.pendingLiveInstance;
    }
    this.selectedStudioInstanceId = targetId;
    if (!this.barOpen) {
      this.barOpen = true;
      this.barEl.hidden = false;
      this.renderBar();
      this.cb.onStateChanged();
    }
    if (api.demo) return;
    if (this.phase === "ready" && this.instanceId === targetId) {
      this.pendingAutoAttachInstanceId = "";
      return;
    }
    if (!this.checkedInitialStatus) {
      this.pendingAutoAttachInstanceId = targetId;
      this.checkedInitialStatus = true;
      void this.fetchStatus(true);
      return;
    }
    if (this.pollInFlight) {
      this.pendingAutoAttachInstanceId = targetId;
      return;
    }
    this.pendingAutoAttachInstanceId = "";
    void this.attachStudioInstance(targetId);
  }

  setSplitOpen(open: boolean): void {
    const canOpen = open && this.phase === "ready" && Boolean(this.httpUrl);
    this.splitOpen = canOpen;
    this.splitPaneEl.hidden = !canOpen;
    this.splitResizerEl.hidden = !canOpen;

    if (canOpen) {
      this.syncIframeUrl();
    }
    this.renderBar();
    this.cb.onStateChanged();
  }

  notifyDocDirtyChanged(): void {
    if (this.barOpen && this.phase === "ready") {
      this.renderBar();
    }
  }

  onTileSelected(tile: { x: number; y: number } | null): void {
    if (!tile) return;
    const z = this.cb.getDoc().z;
    const changed = !this.vvTile || this.vvTile.x !== tile.x || this.vvTile.y !== tile.y || this.vvTile.z !== z;
    this.vvTile = { x: tile.x, y: tile.y, z };
    if (this.phase === "ready" && changed) {
      void this.inspectLiveTile(tile.x, tile.y, z);
    } else if (changed) {
      this.renderVvPanel();
    }
  }

  async inspectLiveTile(x: number, y: number, z = this.cb.getDoc().z): Promise<void> {
    this.vvTile = { x, y, z };
    if (this.phase !== "ready") {
      this.renderVvPanel();
      return;
    }
    this.vvTileLoading = true;
    this.vvError = "";
    this.renderVvPanel();
    try {
      const liveCoords = this.resolveLiveTileCoords(x, y, z);
      const resp = await api.request<unknown>("atelier/live/vv/tile", {
        query: { x: liveCoords.x, y: liveCoords.y, z: liveCoords.z },
        signal: this.signal,
      });
      if (this.signal.aborted) return;
      if (!this.vvTile || this.vvTile.x !== x || this.vvTile.y !== y || this.vvTile.z !== z) return;
      this.vvAtoms = parseLiveVvTileResponse(resp);
      // Keep selection if still present, else select first atom
      if (this.vvSelectedId && this.vvAtoms.some((a) => String(a.id) === this.vvSelectedId)) {
        void this.inspectLiveObj(this.vvSelectedId);
      } else if (this.vvAtoms.length > 0) {
        const firstId = String(this.vvAtoms[0].id);
        this.vvSelectedId = firstId;
        void this.inspectLiveObj(firstId);
      } else {
        this.vvSelectedId = null;
        this.vvSelectedObj = null;
      }
    } catch (err) {
      if (this.signal.aborted) return;
      this.vvError = (err as Error).message || tr("error");
      this.vvAtoms = [];
      this.vvSelectedId = null;
      this.vvSelectedObj = null;
    } finally {
      this.vvTileLoading = false;
      this.renderVvPanel();
    }
  }

  async inspectLiveObj(id: string | number): Promise<void> {
    const idStr = String(id);
    this.vvSelectedId = idStr;
    if (this.phase !== "ready") return;
    this.vvObjLoading = true;
    this.renderVvPanel();
    try {
      const resp = await api.request<unknown>("atelier/live/vv/obj", {
        query: { id: idStr },
        signal: this.signal,
      });
      if (this.signal.aborted || this.vvSelectedId !== idStr) return;
      this.vvSelectedObj = parseLiveVvObjResponse(resp);
    } catch (err) {
      if (this.signal.aborted) return;
      toast((err as Error).message || tr("error"), true);
    } finally {
      this.vvObjLoading = false;
      this.renderVvPanel();
    }
  }

  // --- Polling & API Lifecycle ---

  private startPolling(): void {
    if (this.pollTimer || this.signal.aborted) return;
    this.pollTimer = window.setInterval(() => {
      if (this.signal.aborted) {
        this.stopPolling();
        return;
      }
      if (this.phase === "booting" || this.phase === "ready") {
        void this.fetchStatus(false);
        if (this.phase === "ready" && Date.now() - this.lastClientsFetchMs >= 3000) {
          void this.refreshLiveClients(false);
        }
      } else {
        this.stopPolling();
      }
    }, POLL_INTERVAL_MS);
  }

  private stopPolling(): void {
    if (this.pollTimer) {
      clearInterval(this.pollTimer);
      this.pollTimer = 0;
    }
  }

  private startBootTimer(): void {
    if (this.bootElapsedTimer || this.signal.aborted) return;
    this.bootElapsedTimer = window.setInterval(() => {
      if (this.signal.aborted || this.phase !== "booting") {
        this.stopBootTimer();
        return;
      }
      if (this.bootPillEl) {
        this.bootPillEl.textContent = this.formatBootPillText();
      }
    }, 1000);
  }

  private stopBootTimer(): void {
    if (this.bootElapsedTimer) {
      clearInterval(this.bootElapsedTimer);
      this.bootElapsedTimer = 0;
    }
  }

  private formatBootPillText(): string {
    const ms = this.bootStartedAtMs > 0
      ? Math.max(this.elapsedMs, Date.now() - this.bootStartedAtMs)
      : this.elapsedMs;
    const secs = Math.max(0, Math.floor(ms / 1000));
    return `${tr("liveBooting")} (${secs}s)`;
  }

  private createTimedSignal(timeoutMs: number): {
    controller: AbortController;
    isTimedOut: () => boolean;
    cleanup: () => void;
  } {
    const controller = new AbortController();
    let timedOut = false;
    const onParentAbort = () => controller.abort();
    if (this.signal.aborted) {
      controller.abort();
    } else {
      this.signal.addEventListener("abort", onParentAbort, { once: true });
    }
    const timer = window.setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeoutMs);
    return {
      controller,
      isTimedOut: () => timedOut,
      cleanup: () => {
        clearTimeout(timer);
        this.signal.removeEventListener("abort", onParentAbort);
      },
    };
  }

  private applyStatus(resp: LiveStatusResponse): void {
    const rawState = (resp.state ?? resp.status ?? "").toLowerCase();
    const prevPhase = this.phase;
    const prevHttpUrl = this.httpUrl;
    const prevMapKey = `${this.liveCurrentMap?.name ?? ""}|${this.liveZLevels.length}|${this.liveMaxZ}`;
    const prevInstancesKey = this.studioInstances.map((i) => `${i.id}:${i.name}`).join("|");

    if (Array.isArray(resp.studio_instances)) {
      this.studioInstances = resp.studio_instances.filter((i) => Boolean(i && i.id));
      if (
        this.studioInstances.length > 0 &&
        !this.studioInstances.some((i) => i.id === this.selectedStudioInstanceId)
      ) {
        this.selectedStudioInstanceId = this.studioInstances[0].id;
      }
      if (this.studioInstances.length > 0 && this.attachUrlValue === "http://127.0.0.1:8380") {
        this.attachUrlValue = this.studioInstances[0].base_url || this.attachUrlValue;
      }
    }
    if (resp.mode === "attached" || resp.mode === "managed") {
      this.sessionMode = resp.mode;
    } else if (rawState === "idle" || resp.active === false) {
      this.sessionMode = "";
    }
    if (typeof resp.instance_id === "string") this.instanceId = resp.instance_id;
    else if (rawState === "idle" || resp.active === false) this.instanceId = "";
    if (typeof resp.instance_name === "string") this.instanceName = resp.instance_name;
    else if (rawState === "idle" || resp.active === false) this.instanceName = "";

    const logs = resp.boot_logs ?? resp.logs;
    if (Array.isArray(logs)) {
      this.bootLogs = logs.slice(-200);
    }

    if (rawState === "exited") {
      this.phase = "error";
      this.errorMsg = resp.error
        || (resp.exit_code !== undefined && resp.exit_code !== null
          ? `Live VM exited (code ${resp.exit_code})`
          : tr("liveStartError"));
      this.stopPolling();
      this.stopBootTimer();
      this.bootStartedAtMs = 0;
      this.elapsedMs = 0;
      if (this.splitOpen) {
        this.splitOpen = false;
        this.splitPaneEl.hidden = true;
        this.splitResizerEl.hidden = true;
      }
    } else if (rawState === "error" || rawState === "failed" || resp.error) {
      this.phase = "error";
      this.errorMsg = resp.error || tr("liveStartError");
      this.stopPolling();
      this.stopBootTimer();
      this.bootStartedAtMs = 0;
      this.elapsedMs = 0;
      if (this.splitOpen) {
        this.splitOpen = false;
        this.splitPaneEl.hidden = true;
        this.splitResizerEl.hidden = true;
      }
    } else if (rawState === "starting" || rawState === "booting" || rawState === "compiling") {
      this.phase = "booting";
      this.errorMsg = "";
      if (typeof resp.elapsed_ms === "number" && Number.isFinite(resp.elapsed_ms) && resp.elapsed_ms >= 0) {
        this.elapsedMs = resp.elapsed_ms;
        this.bootStartedAtMs = Date.now() - resp.elapsed_ms;
      } else if (!this.bootStartedAtMs) {
        this.bootStartedAtMs = Date.now();
      }
      this.startPolling();
      this.startBootTimer();
    } else if (
      rawState === "ready" ||
      rawState === "paused" ||
      rawState === "running" ||
      resp.active === true
    ) {
      this.phase = "ready";
      this.errorMsg = "";
      this.stopBootTimer();
      this.bootStartedAtMs = 0;
      this.elapsedMs = 0;
      this.startPolling();
    } else {
      this.phase = "idle";
      this.errorMsg = "";
      this.stopPolling();
      this.stopBootTimer();
      this.bootStartedAtMs = 0;
      this.elapsedMs = 0;
      if (this.splitOpen) {
        this.splitOpen = false;
        this.splitPaneEl.hidden = true;
        this.splitResizerEl.hidden = true;
      }
    }

    if (typeof resp.paused === "boolean") {
      this.paused = resp.paused;
    } else if (rawState === "paused") {
      this.paused = true;
    } else if (rawState === "running" || resp.running === true) {
      this.paused = false;
    }

    const nextTick = resp.tick ?? resp.ticks ?? resp.tick_count;
    if (typeof nextTick === "number" && Number.isFinite(nextTick)) {
      this.tick = nextTick;
    }

    const matchedInst = this.studioInstances.find(
      (i) =>
        (this.instanceId && i.id === this.instanceId) ||
        (resp.http_url &&
          i.base_url &&
          i.base_url.replace(/\/+$/, "").toLowerCase() ===
            resp.http_url.replace(/\/+$/, "").toLowerCase()),
    );
    const nextUrl = resolveLiveClientDisplayUrl(resp, matchedInst);
    if (nextUrl) {
      this.httpUrl = nextUrl;
    } else if (this.phase === "idle") {
      this.httpUrl = "";
      this.iframeLoadedUrl = "";
      this.iframeEl.src = "about:blank";
    }

    const snaps = resp.snapshots ?? resp.checkpoints;
    if (Array.isArray(snaps)) {
      this.snapshots = snaps;
      if (snaps.length > 0 && !snaps.includes(this.selectedSnapshot)) {
        this.selectedSnapshot = snaps[snaps.length - 1];
      }
    }

    if (Array.isArray(resp.station_z_levels)) {
      this.stationZLevels = resp.station_z_levels
        .map((v) => Number(v))
        .filter((v) => Number.isFinite(v) && v >= 1);
    } else if (this.phase === "idle") {
      this.stationZLevels = [];
    }

    const nextMaxX = resp.maxx ?? resp.world_maxx;
    const nextMaxY = resp.maxy ?? resp.world_maxy;
    const nextMaxZ = resp.maxz ?? resp.world_maxz;
    if (typeof nextMaxX === "number" && Number.isFinite(nextMaxX) && nextMaxX >= 1) {
      this.liveMaxX = Math.floor(nextMaxX);
    }
    if (typeof nextMaxY === "number" && Number.isFinite(nextMaxY) && nextMaxY >= 1) {
      this.liveMaxY = Math.floor(nextMaxY);
    }
    if (typeof nextMaxZ === "number" && Number.isFinite(nextMaxZ) && nextMaxZ >= 1) {
      this.liveMaxZ = Math.floor(nextMaxZ);
    }
    if (resp.current_map && typeof resp.current_map === "object") {
      this.liveCurrentMap = resp.current_map;
    } else if (this.phase === "idle") {
      this.liveCurrentMap = null;
    }
    if (Array.isArray(resp.z_levels) && resp.z_levels.length > 0) {
      this.liveZLevels = resp.z_levels
        .filter((z) => z && typeof z.z === "number" && Number.isFinite(z.z) && z.z >= 1)
        .map((z) => ({
          z: Math.floor(z.z),
          name: String(z.name || `Z${z.z}`),
          traits: Array.isArray(z.traits) ? z.traits.map(String) : [],
          is_station: Boolean(z.is_station),
        }));
    } else if (this.phase === "idle") {
      this.liveZLevels = [];
    }

    if (this.splitOpen && this.phase === "ready" && this.httpUrl) {
      this.syncIframeUrl();
    }

    if (this.phase === "idle" || this.phase === "error") {
      this.liveClients = [];
      this.selectedClientCkey = "";
      this.actorToolsOpen = false;
    }

    if (prevPhase !== "ready" && this.phase === "ready") {
      const sel = this.cb.getSelectedTile();
      if (sel) void this.inspectLiveTile(sel.x, sel.y, this.cb.getDoc().z);
      void this.refreshLiveClients(true);
    }

    const nextInstancesKey = this.studioInstances.map((i) => `${i.id}:${i.name}`).join("|");
    const nextMapKey = `${this.liveCurrentMap?.name ?? ""}|${this.liveZLevels.length}|${this.liveMaxZ}`;
    this.renderBar(
      prevPhase !== this.phase ||
        prevInstancesKey !== nextInstancesKey ||
        prevHttpUrl !== this.httpUrl ||
        prevMapKey !== nextMapKey,
    );
    if (prevPhase !== this.phase) {
      this.renderVvPanel();
      this.cb.onStateChanged();
    }

    if (this.pendingAutoAttachInstanceId && !api.demo && !this.signal.aborted) {
      const pendingId = this.pendingAutoAttachInstanceId;
      this.pendingAutoAttachInstanceId = "";
      if (!(this.phase === "ready" && this.instanceId === pendingId)) {
        this.selectedStudioInstanceId = pendingId;
        void this.attachStudioInstance(pendingId);
      }
    }
  }

  private syncIframeUrl(): void {
    if (!this.httpUrl) return;
    if (isUnreachableRemoteLoopback(this.httpUrl)) {
      this.splitUrlBadge.textContent = this.httpUrl;
      this.splitOpenTabLink.hidden = true;
      this.splitOpenTabLink.removeAttribute("href");
      this.iframeLoadedUrl = "";
      this.iframeEl.src = "about:blank";
      this.iframeEl.hidden = true;
      this.splitNoticeEl.hidden = false;
      this.splitNoticeEl.replaceChildren(
        el(
          "strong",
          "",
          liveText(
            "无法在远程浏览器中打开回环地址 " + this.httpUrl,
            "Cannot open loopback address " + this.httpUrl + " from a remote browser",
          ),
        ),
        el(
          "p",
          "muted",
          liveText(
            "当前 Studio 部署在远程服务器，但该实机没有配置公开访问地址（public_url）。请在「服主台 → 实例设置」中填写该服务器的公开 URL（如 https://spacestation14cn.com/play/），或通过「连接服主台实例」重新附加。",
            "Studio is hosted remotely, but this live target has no public_url configured. Set public_url in Operator → Instance Settings (e.g. https://your-domain/play/) and re-attach via the Operator instance button.",
          ),
        ),
      );
      return;
    }
    this.splitNoticeEl.hidden = true;
    this.iframeEl.hidden = false;
    this.splitOpenTabLink.hidden = false;
    const clientUrl = buildLiveClientUrl(this.httpUrl);
    this.splitUrlBadge.textContent = this.httpUrl;
    this.splitOpenTabLink.href = clientUrl;
    if (this.iframeLoadedUrl !== clientUrl) {
      this.iframeLoadedUrl = clientUrl;
      this.iframeEl.src = clientUrl;
    }
  }

  async fetchStatus(silent = false): Promise<void> {
    if (this.pollInFlight || this.signal.aborted || api.demo) return;
    const opSeq = this.sessionOpSeq;
    this.pollInFlight = true;
    try {
      const resp = await api.request<LiveStatusResponse>("atelier/live/status", {
        signal: this.signal,
      });
      if (this.signal.aborted || opSeq !== this.sessionOpSeq) return;
      this.applyStatus(resp ?? {});
    } catch (err) {
      if (this.signal.aborted || opSeq !== this.sessionOpSeq) return;
      if (!silent) {
        const status = (err as { status?: number }).status;
        if (status === 404 || status === 501) {
          this.stopPolling();
        }
      }
    } finally {
      this.pollInFlight = false;
    }
  }

  async startManaged(): Promise<void> {
    if (this.busyAction || this.stopping) return;
    if (api.demo) {
      toast(tr("liveDemoUnavailable"), true);
      return;
    }
    const opSeq = ++this.sessionOpSeq;
    const timed = this.createTimedSignal(START_REQUEST_TIMEOUT_MS);
    this.startAbortCtrl = timed.controller;

    this.busyAction = true;
    this.errorMsg = "";
    this.bootLogs = [];
    this.bootStartedAtMs = Date.now();
    this.elapsedMs = 0;
    this.phase = "booting";
    this.logsExpanded = true;
    this.startBootTimer();
    this.renderBar();
    this.cb.onStateChanged();
    try {
      const doc = this.cb.getDoc();
      const idx = this.cb.getIndex();
      const resp = await api.request<LiveStatusResponse>("atelier/live/start", {
        method: "POST",
        body: {
          ...(idx?.dme ? { dme: idx.dme } : {}),
          ...(doc.path ? { map_path: doc.path } : {}),
          start_paused: true,
        },
        signal: timed.controller.signal,
      });
      if (this.signal.aborted || opSeq !== this.sessionOpSeq) return;
      this.applyStatus(resp ?? { state: "booting" });
      if (this.phase === "booting" || this.phase === "ready") {
        this.startPolling();
        toast(tr("liveStartedToast"));
      }
    } catch (err) {
      if (this.signal.aborted || opSeq !== this.sessionOpSeq) return;
      this.phase = "error";
      this.errorMsg = timed.isTimedOut()
        ? `Live start request timed out after ${Math.round(START_REQUEST_TIMEOUT_MS / 1000)}s — check Studio logs or workspace .dme and retry.`
        : (err as Error).message || tr("liveStartError");
      this.stopPolling();
      this.stopBootTimer();
      toast(this.errorMsg, true);
    } finally {
      timed.cleanup();
      if (this.startAbortCtrl === timed.controller) {
        this.startAbortCtrl = null;
      }
      if (opSeq === this.sessionOpSeq) {
        this.busyAction = false;
        this.renderBar();
        this.renderVvPanel();
        this.cb.onStateChanged();
      }
    }
  }

  async attachStudioInstance(instanceId?: string): Promise<void> {
    if (this.busyAction || this.stopping) return;
    if (api.demo) {
      toast(tr("liveDemoUnavailable"), true);
      return;
    }
    const targetId = (instanceId ?? this.selectedStudioInstanceId ?? this.studioInstances[0]?.id ?? "").trim();
    if (!targetId) {
      toast(tr("liveAttachUrlHint"), true);
      return;
    }
    const opSeq = ++this.sessionOpSeq;
    const timed = this.createTimedSignal(START_REQUEST_TIMEOUT_MS);
    this.startAbortCtrl = timed.controller;

    this.busyAction = true;
    this.errorMsg = "";
    this.bootLogs = [];
    this.bootStartedAtMs = Date.now();
    this.elapsedMs = 0;
    this.phase = "booting";
    this.startBootTimer();
    this.renderBar();
    this.cb.onStateChanged();
    try {
      const resp = await api.request<LiveStatusResponse>("atelier/live/start", {
        method: "POST",
        body: { instance_id: targetId },
        signal: timed.controller.signal,
      });
      if (this.signal.aborted || opSeq !== this.sessionOpSeq) return;
      this.applyStatus(resp ?? { state: "ready" });
      if (this.phase === "booting" || this.phase === "ready") {
        this.startPolling();
        toast(tr("liveAttachedToast"));
      }
    } catch (err) {
      if (this.signal.aborted || opSeq !== this.sessionOpSeq) return;
      this.phase = "error";
      this.errorMsg = timed.isTimedOut()
        ? `Live attach request timed out after ${Math.round(START_REQUEST_TIMEOUT_MS / 1000)}s.`
        : (err as Error).message || tr("liveStartError");
      this.stopPolling();
      this.stopBootTimer();
      toast(this.errorMsg, true);
    } finally {
      timed.cleanup();
      if (this.startAbortCtrl === timed.controller) {
        this.startAbortCtrl = null;
      }
      if (opSeq === this.sessionOpSeq) {
        this.busyAction = false;
        this.renderBar();
        this.renderVvPanel();
        this.cb.onStateChanged();
      }
    }
  }

  async attachExisting(): Promise<void> {
    if (this.busyAction || this.stopping) return;
    if (api.demo) {
      toast(tr("liveDemoUnavailable"), true);
      return;
    }
    const targetUrl = this.attachUrlValue.trim();
    if (!targetUrl) {
      toast(tr("liveAttachUrlHint"), true);
      return;
    }
    const opSeq = ++this.sessionOpSeq;
    const timed = this.createTimedSignal(START_REQUEST_TIMEOUT_MS);
    this.startAbortCtrl = timed.controller;

    this.busyAction = true;
    this.errorMsg = "";
    this.bootLogs = [];
    this.bootStartedAtMs = Date.now();
    this.elapsedMs = 0;
    this.phase = "booting";
    this.startBootTimer();
    this.renderBar();
    this.cb.onStateChanged();
    try {
      const resp = await api.request<LiveStatusResponse>("atelier/live/start", {
        method: "POST",
        body: {
          target_url: targetUrl,
          ...(this.attachTokenValue.trim() ? { admin_token: this.attachTokenValue.trim() } : {}),
        },
        signal: timed.controller.signal,
      });
      if (this.signal.aborted || opSeq !== this.sessionOpSeq) return;
      this.applyStatus(resp ?? { state: "ready", http_url: targetUrl });
      if (this.phase === "booting" || this.phase === "ready") {
        this.startPolling();
        toast(tr("liveAttachedToast"));
      }
    } catch (err) {
      if (this.signal.aborted || opSeq !== this.sessionOpSeq) return;
      this.phase = "error";
      this.errorMsg = timed.isTimedOut()
        ? `Live attach request timed out after ${Math.round(START_REQUEST_TIMEOUT_MS / 1000)}s.`
        : (err as Error).message || tr("liveStartError");
      this.stopPolling();
      this.stopBootTimer();
      toast(this.errorMsg, true);
    } finally {
      timed.cleanup();
      if (this.startAbortCtrl === timed.controller) {
        this.startAbortCtrl = null;
      }
      if (opSeq === this.sessionOpSeq) {
        this.busyAction = false;
        this.renderBar();
        this.renderVvPanel();
        this.cb.onStateChanged();
      }
    }
  }

  async stop(): Promise<void> {
    if (this.stopping) return;
    this.sessionOpSeq++;
    this.stopping = true;
    this.stopPolling();
    this.stopBootTimer();
    this.startAbortCtrl?.abort();
    this.startAbortCtrl = null;
    this.busyAction = true;
    this.renderBar();
    const timed = this.createTimedSignal(STOP_REQUEST_TIMEOUT_MS);
    try {
      if (!api.demo) {
        if (this.isAttachedExternal() && this.paused) {
          try {
            await api.request("atelier/live/resume", {
              method: "POST",
              body: {},
              signal: timed.controller.signal,
            });
            this.paused = false;
            toast(
              liveText(
                "断开挂载前已自动恢复在线服务器运行",
                "Automatically resumed attached live server before detaching",
              ),
            );
          } catch {
            // best-effort resume before detach
          }
        }
        await api.request("atelier/live/stop", {
          method: "POST",
          body: {},
          signal: timed.controller.signal,
        });
      }
    } catch (err) {
      if (!this.signal.aborted && !timed.isTimedOut()) {
        toast((err as Error).message || tr("error"), true);
      }
    } finally {
      timed.cleanup();
      this.stopping = false;
      this.busyAction = false;
      this.phase = "idle";
      this.paused = true;
      this.tick = 0;
      this.bootStartedAtMs = 0;
      this.elapsedMs = 0;
      this.httpUrl = "";
      this.iframeLoadedUrl = "";
      this.iframeEl.src = "about:blank";
      this.bootLogs = [];
      this.stationZLevels = [];
      this.liveCurrentMap = null;
      this.liveZLevels = [];
      this.errorMsg = "";
      this.splitOpen = false;
      this.splitPaneEl.hidden = true;
      this.splitResizerEl.hidden = true;
      this.vvAtoms = [];
      this.vvSelectedId = null;
      this.vvSelectedObj = null;
      this.renderBar();
      this.renderVvPanel();
      this.cb.onStateChanged();
      toast(tr("liveStoppedToast"));
    }
  }

  private async runLivePost(
    endpoint: string,
    body: Record<string, unknown> = {},
    successMsg?: string,
  ): Promise<unknown> {
    if (this.busyAction || this.signal.aborted) return undefined;
    this.busyAction = true;
    this.renderBar();
    try {
      const resp = await api.request<LiveStatusResponse & Record<string, unknown>>(endpoint, {
        method: "POST",
        body,
        signal: this.signal,
      });
      if (this.signal.aborted) return undefined;
      if (resp && typeof resp === "object") {
        if (typeof resp.paused === "boolean") this.paused = resp.paused;
        const nextTick = resp.tick ?? resp.ticks ?? resp.tick_count;
        if (typeof nextTick === "number" && Number.isFinite(nextTick)) this.tick = nextTick;
        if (Array.isArray(resp.snapshots)) this.snapshots = resp.snapshots;
      }
      if (successMsg) toast(successMsg);
      return resp;
    } catch (err) {
      if (!this.signal.aborted) {
        toast((err as Error).message || tr("error"), true);
      }
      return undefined;
    } finally {
      this.busyAction = false;
      this.renderBar();
    }
  }

  private isAttachedExternal(): boolean {
    return this.phase === "ready" && this.sessionMode === "attached";
  }

  private confirmExternalPauseAction(kind: "pause" | "step", ticks = 1): Promise<boolean> {
    if (!this.isAttachedExternal() || this.paused) {
      return Promise.resolve(true);
    }
    const targetLabel = this.instanceName || this.instanceId || this.httpUrl || liveText("在线服务器", "Live Server");
    const onlineCount = this.liveClients.length;
    const actionLabel = kind === "step"
      ? liveText(`单步推进 (+${ticks} tick 并进入暂停)`, `Step (+${ticks} tick & pause)`)
      : liveText("暂停世界仿真", "Pause world simulation");

    return new Promise<boolean>((resolve) => {
      let settled = false;
      const done = (ok: boolean) => {
        if (settled) return;
        settled = true;
        resolve(ok);
      };
      const cancelBtn = el("button", "wb-live-btn", liveText("取消", "Cancel"));
      cancelBtn.type = "button";
      const confirmBtn = el("button", "wb-live-btn danger", liveText("确认暂停该服务器", "Confirm Pause Server"));
      confirmBtn.type = "button";

      const desc = el(
        "p",
        "",
        liveText(
          `即将对当前挂载的在线服务器「${targetLabel}」执行「${actionLabel}」。暂停后整个世界的 tick 会立即冻结，所有在线玩家（当前已知 ${onlineCount} 人）会停止响应，新玩家也无法进服，直到您手动点击「继续」恢复！`,
          `You are about to run "${actionLabel}" on attached live server "${targetLabel}". Pausing immediately freezes all world ticks (${onlineCount} connected clients) and blocks new player logins until you click Resume!`,
        ),
      );
      const hint = muted(
        liveText(
          "如果只是想推送地图修改、查看变量或拉取区块，无需暂停服务器，直接操作即可。",
          "Tip: Pushing map patches, inspecting variables (VV), or pulling tiles does NOT require pausing the server.",
        ),
      );
      const d = modal(
        liveText("⚠ 确认暂停在线服务器？", "⚠ Pause Attached Live Server?"),
        el("div", "stack", desc, hint, row(cancelBtn, confirmBtn)),
      );
      d.classList.add("wb-dialog");
      cancelBtn.onclick = () => {
        done(false);
        d.close();
      };
      confirmBtn.onclick = () => {
        done(true);
        d.close();
      };
      d.addEventListener("close", () => done(false), { once: true });
    });
  }

  async togglePauseResume(): Promise<void> {
    if (this.paused) {
      const r = await this.runLivePost("atelier/live/resume", {});
      if (r !== undefined) {
        this.paused = false;
        this.renderBar();
      }
    } else {
      const confirmed = await this.confirmExternalPauseAction("pause");
      if (!confirmed) return;
      const r = await this.runLivePost("atelier/live/pause", {});
      if (r !== undefined) {
        this.paused = true;
        this.renderBar();
      }
    }
  }

  // --- SS14-Style Character & Camera Control ---

  private resolveLiveZ(editorZ: number): number {
    const doc = this.cb.getDoc();
    if (doc.isLiveSnapshot && typeof doc.liveZ === "number" && doc.liveZ >= 1) {
      return doc.liveZ;
    }
    if (this.stationZLevels.length > 0) {
      const idx = Math.max(0, Math.min(this.stationZLevels.length - 1, Math.round(editorZ) - 1));
      return this.stationZLevels[idx];
    }
    return editorZ;
  }

  private resolveLiveTileCoords(x: number, y: number, editorZ: number): { x: number; y: number; z: number } {
    const doc = this.cb.getDoc();
    const ox = doc.isLiveSnapshot ? Math.max(1, doc.liveOriginX || 1) : 1;
    const oy = doc.isLiveSnapshot ? Math.max(1, doc.liveOriginY || 1) : 1;
    const maxX = this.liveMaxX > 0 ? this.liveMaxX : 1024;
    const maxY = this.liveMaxY > 0 ? this.liveMaxY : 1024;
    const maxZ = this.liveMaxZ > 0 ? this.liveMaxZ : 256;
    return {
      x: Math.max(1, Math.min(maxX, Math.round(x) + ox - 1)),
      y: Math.max(1, Math.min(maxY, Math.round(y) + oy - 1)),
      z: Math.max(1, Math.min(maxZ, this.resolveLiveZ(editorZ))),
    };
  }

  private getEffectiveLiveZLevels(): LiveZLevelInfo[] {
    if (this.liveZLevels.length > 0) return this.liveZLevels;
    const count = Math.max(1, this.liveMaxZ);
    const out: LiveZLevelInfo[] = [];
    for (let z = 1; z <= count; z++) {
      const isStation = this.stationZLevels.includes(z);
      out.push({
        z,
        name: isStation ? liveText(`主站 Z${z}`, `Station Z${z}`) : `Z${z}`,
        traits: isStation ? ["Station"] : [],
        is_station: isStation,
      });
    }
    return out;
  }

  private resolveEditorZ(liveZ: number, fallbackEditorZ: number): number {
    if (this.stationZLevels.length > 0) {
      const idx = this.stationZLevels.indexOf(liveZ);
      if (idx >= 0) return idx + 1;
    }
    if (liveZ === this.resolveLiveZ(fallbackEditorZ)) {
      return fallbackEditorZ;
    }
    return liveZ;
  }

  private resolveControlTargetCoords(): { x: number; y: number; z: number } {
    const doc = this.cb.getDoc();
    if (this.cb.getControlTargetTile) {
      const target = this.cb.getControlTargetTile();
      return {
        x: Math.max(1, Math.min(doc.width, Math.round(target.x))),
        y: Math.max(1, Math.min(doc.height, Math.round(target.y))),
        z: target.z || doc.z,
      };
    }
    const sel = this.cb.getSelectedTile();
    const explicit = this.cb.isSelectedTileExplicit ? this.cb.isSelectedTileExplicit() : Boolean(sel);
    if (explicit && sel) {
      return {
        x: Math.max(1, Math.min(doc.width, Math.round(sel.x))),
        y: Math.max(1, Math.min(doc.height, Math.round(sel.y))),
        z: doc.z,
      };
    }
    const b = this.cb.getViewportCaptureBounds();
    const cx = Math.round(b.x + Math.max(0, b.width - 1) / 2);
    const cy = Math.round(b.y + Math.max(0, b.height - 1) / 2);
    return {
      x: Math.max(1, Math.min(doc.width, cx)),
      y: Math.max(1, Math.min(doc.height, cy)),
      z: b.z || doc.z,
    };
  }

  private focusLiveIframe(): void {
    if (!this.splitOpen) return;
    requestAnimationFrame(() => {
      if (this.signal.aborted || !this.splitOpen) return;
      try {
        this.iframeEl.focus();
        this.iframeEl.contentWindow?.focus();
      } catch {
        // Cross-origin contentWindow focus may throw; iframeEl.focus() is sufficient.
      }
    });
  }

  private async waitForLiveClientConnected(timeoutMs = CLIENT_CONNECT_WAIT_MS): Promise<boolean> {
    const deadline = Date.now() + timeoutMs;
    while (!this.signal.aborted && Date.now() < deadline) {
      try {
        const resp = await api.request<LiveClientsResponse>("atelier/live/clients", {
          signal: this.signal,
        });
        if (Array.isArray(resp?.clients) && resp.clients.length > 0) {
          return true;
        }
      } catch {
        // Ignore transient poll errors while client boots.
      }
      await new Promise<void>((resolve) => {
        const timer = window.setTimeout(resolve, CLIENT_CONNECT_POLL_MS);
        const onAbort = () => {
          clearTimeout(timer);
          resolve();
        };
        if (this.signal.aborted) {
          clearTimeout(timer);
          resolve();
        } else {
          this.signal.addEventListener("abort", onAbort, { once: true });
        }
      });
    }
    return false;
  }

  private isNoConnectedClientError(err: unknown): boolean {
    if (!err || typeof err !== "object") return false;
    const status = (err as { status?: number }).status;
    const msg = err instanceof Error ? err.message : String(err);
    return status === 409 && msg.includes("no_connected_client");
  }

  private isTargetClientRequiredError(err: unknown): boolean {
    if (!err || typeof err !== "object") return false;
    const status = (err as { status?: number }).status;
    const msg = err instanceof Error ? err.message : String(err);
    return status === 400 && msg.includes("target_client_required");
  }

  private getSelectedClientInfo(): LiveClientInfo | null {
    if (!this.selectedClientCkey) return null;
    return this.liveClients.find((c) => c.ckey === this.selectedClientCkey) ?? null;
  }

  private resolveSafeControlCkey(): { ok: true; ckey?: string } | { ok: false } {
    if (this.selectedClientCkey) {
      return { ok: true, ckey: this.selectedClientCkey };
    }
    if (this.sessionMode === "managed" && this.liveClients.length <= 1) {
      return { ok: true, ckey: this.liveClients[0]?.ckey };
    }
    this.actorToolsOpen = true;
    void this.refreshLiveClients(true);
    this.renderBar(true);
    toast(
      liveText(
        "请先在「角色工具」中明确选择目标玩家，避免误操作影响其他在线玩家。",
        "Select a target player in Actor Tools first so other online players are not affected.",
      ),
      true,
    );
    return { ok: false };
  }

  async refreshLiveClients(force = false): Promise<void> {
    if (this.phase !== "ready" || api.demo || this.signal.aborted) return;
    if (this.clientsFetchInFlight && !force) return;
    this.clientsFetchInFlight = true;
    this.lastClientsFetchMs = Date.now();
    try {
      const resp = await api.request<LiveClientsResponse>("atelier/live/clients", {
        signal: this.signal,
      });
      if (this.signal.aborted || this.phase !== "ready") return;
      const nextClients = Array.isArray(resp?.clients) ? resp.clients : [];
      const prevSig = this.liveClients
        .map((c) => `${c.ckey}:${c.mob_id ?? ""}:${c.x ?? ""},${c.y ?? ""},${c.z ?? ""}`)
        .join("|");
      const nextSig = nextClients
        .map((c) => `${c.ckey}:${c.mob_id ?? ""}:${c.x ?? ""},${c.y ?? ""},${c.z ?? ""}`)
        .join("|");
      this.liveClients = nextClients;

      // Clear target selection if that client disconnected; only auto-select in solo managed sandbox.
      const stillPresent = this.selectedClientCkey &&
        nextClients.some((c) => c.ckey === this.selectedClientCkey);
      if (!stillPresent) {
        this.selectedClientCkey =
          this.sessionMode === "managed" && nextClients.length === 1
            ? nextClients[0].ckey
            : "";
      }

      if (prevSig !== nextSig || this.actorToolsOpen) {
        this.renderBar(false);
        this.renderVvPanel();
      }
    } catch {
      // Ignore transient poll failures.
    } finally {
      this.clientsFetchInFlight = false;
    }
  }

  locateSelectedClientOnMap(): void {
    const target = this.getSelectedClientInfo();
    if (!target) {
      toast(
        liveText("请先选择要定位的玩家。", "Select a player to locate first."),
        true,
      );
      return;
    }
    if (typeof target.x !== "number" || typeof target.y !== "number" || typeof target.z !== "number") {
      toast(
        liveText(
          `${target.key || target.ckey} 当前不在地图格上（可能在容器或大厅中）。`,
          `${target.key || target.ckey} is not currently on a map tile.`,
        ),
        true,
      );
      return;
    }
    const doc = this.cb.getDoc();
    if (doc.isLiveSnapshot) {
      const ox = Math.max(1, doc.liveOriginX || 1);
      const oy = Math.max(1, doc.liveOriginY || 1);
      const liveZ = doc.liveZ ?? 1;
      const inBounds =
        target.z === liveZ &&
        target.x >= ox &&
        target.x < ox + doc.width &&
        target.y >= oy &&
        target.y < oy + doc.height;
      if (!inBounds) {
        toast(
          liveText(
            `${target.key || target.ckey} 当前位于 (${target.x}, ${target.y}, Z${target.z})，不在当前拉取快照范围内（${ox}..${ox + doc.width - 1}, ${oy}..${oy + doc.height - 1}, Z${liveZ}）。`,
            `${target.key || target.ckey} is at (${target.x}, ${target.y}, Z${target.z}), outside this snapshot (${ox}..${ox + doc.width - 1}, ${oy}..${oy + doc.height - 1}, Z${liveZ}).`,
          ),
          true,
        );
        return;
      }
    }
    const maxEditorZ = doc.zLevels.length > 0 ? Math.max(...doc.zLevels) : 1;
    const editorZ = doc.isLiveSnapshot ? 1 : Math.max(1, Math.min(maxEditorZ, this.resolveEditorZ(target.z, doc.z)));
    const ex = Math.max(1, Math.min(doc.width, Math.round(target.x) - (doc.isLiveSnapshot ? (doc.liveOriginX || 1) - 1 : 0)));
    const ey = Math.max(1, Math.min(doc.height, Math.round(target.y) - (doc.isLiveSnapshot ? (doc.liveOriginY || 1) - 1 : 0)));
    this.cb.onJumpToTile?.(ex, ey, editorZ);
    void this.inspectLiveTile(ex, ey, editorZ);
    toast(
      liveText(
        `已定位到 ${target.key || target.ckey} (${target.x}, ${target.y}, Z${target.z})`,
        `Located ${target.key || target.ckey} at (${target.x}, ${target.y}, Z${target.z})`,
      ),
    );
  }

  private async invokeLiveControl(
    payload: {
      action: "human" | "ghost" | "possess" | "teleport";
      ckey?: string;
      x?: number;
      y?: number;
      z?: number;
      relative_z?: boolean;
      mob_id?: number;
      resume?: boolean;
    },
    opts: {
      retryLabel: string;
      formatSuccess: (resp: LiveControlResponse) => string;
      ensureSplitVisibleIfLoaded?: boolean;
    },
  ): Promise<void> {
    if (this.busyAction || this.signal.aborted || this.phase !== "ready") return;
    const resolved = payload.ckey
      ? { ok: true as const, ckey: payload.ckey }
      : this.resolveSafeControlCkey();
    if (!resolved.ok) return;
    const reqPayload = resolved.ckey ? { ...payload, ckey: resolved.ckey } : payload;

    if (opts.ensureSplitVisibleIfLoaded && this.iframeLoadedUrl && !this.splitOpen && this.httpUrl) {
      this.setSplitOpen(true);
    }

    const applySuccess = (resp: LiveControlResponse) => {
      if (typeof resp?.paused === "boolean") {
        this.paused = resp.paused;
      }
      toast(opts.formatSuccess(resp));
      if (this.splitOpen) {
        this.focusLiveIframe();
      }
      if (this.vvTile) {
        void this.inspectLiveTile(this.vvTile.x, this.vvTile.y, this.vvTile.z);
      }
      void this.refreshLiveClients(true);
    };

    this.busyAction = true;
    this.renderBar();
    this.renderVvPanel();
    try {
      const resp = await api.request<LiveControlResponse>("atelier/live/control", {
        method: "POST",
        body: reqPayload,
        signal: this.signal,
      });
      if (this.signal.aborted) return;
      applySuccess(resp ?? {});
    } catch (err) {
      if (this.signal.aborted) return;
      if (this.isTargetClientRequiredError(err)) {
        this.actorToolsOpen = true;
        void this.refreshLiveClients(true);
        toast(
          liveText(
            "当前有多个在线玩家，请先在「角色工具」中指定目标玩家后再操作。",
            "Multiple players are online — choose an explicit target player in Actor Tools first.",
          ),
          true,
        );
        return;
      }
      if (this.isNoConnectedClientError(err) && this.sessionMode === "managed") {
        const useNativeWindow = isEmbeddedInNativeApp() && Boolean(this.httpUrl);
        if (useNativeWindow) {
          this.openNativeGameWindow();
        } else {
          if (this.httpUrl && !this.splitOpen) {
            this.setSplitOpen(true);
          }
          toast(
            liveText(
              "已打开实时画面，正在等待客户端自动连入…",
              "Opened Live View — waiting for client to auto-connect…",
            ),
          );
        }
        const connected = await this.waitForLiveClientConnected(
          useNativeWindow ? Math.max(CLIENT_CONNECT_WAIT_MS, 12_000) : CLIENT_CONNECT_WAIT_MS,
        );
        if (this.signal.aborted) return;
        if (connected) {
          try {
            const retryResp = await api.request<LiveControlResponse>("atelier/live/control", {
              method: "POST",
              body: reqPayload,
              signal: this.signal,
            });
            if (this.signal.aborted) return;
            applySuccess(retryResp ?? {});
            return;
          } catch (retryErr) {
            if (!this.signal.aborted) {
              toast((retryErr as Error).message || tr("error"), true);
            }
            return;
          }
        }
        toast(
          liveText(
            `实时客户端尚未连入，请等待画面连接后再点击一次「${opts.retryLabel}」`,
            `No live client connected yet — click "${opts.retryLabel}" again once Live View connects.`,
          ),
          true,
        );
        return;
      }
      toast((err as Error).message || tr("error"), true);
    } finally {
      this.busyAction = false;
      this.renderBar();
      this.renderVvPanel();
    }
  }

  async controlHumanAtTarget(): Promise<void> {
    const doc = this.cb.getDoc();
    const pos = this.resolveControlTargetCoords();
    const mapped = this.resolveLiveTileCoords(pos.x, pos.y, pos.z);
    const relativeZ = !doc.isLiveSnapshot && this.stationZLevels.length === 0;
    await this.invokeLiveControl(
      { action: "human", x: mapped.x, y: mapped.y, z: mapped.z, ...(relativeZ ? { relative_z: true } : {}), resume: true },
      {
        retryLabel: liveText("操控角色", "Control Character"),
        ensureSplitVisibleIfLoaded: true,
        formatSuccess: (r) =>
          liveText(
            `已切换操控角色 ${r.mob_path || "/mob"} @ (${r.x ?? mapped.x}, ${r.y ?? mapped.y}, Z${r.z ?? mapped.z}) — 可直接使用 WASD 移动`,
            `Controlling ${r.mob_path || "/mob"} @ (${r.x ?? mapped.x}, ${r.y ?? mapped.y}, Z${r.z ?? mapped.z}) — use WASD to move`,
          ),
      },
    );
  }

  async controlGhostAtTarget(): Promise<void> {
    const doc = this.cb.getDoc();
    const pos = this.resolveControlTargetCoords();
    const mapped = this.resolveLiveTileCoords(pos.x, pos.y, pos.z);
    const relativeZ = !doc.isLiveSnapshot && this.stationZLevels.length === 0;
    await this.invokeLiveControl(
      { action: "ghost", x: mapped.x, y: mapped.y, z: mapped.z, ...(relativeZ ? { relative_z: true } : {}), resume: true },
      {
        retryLabel: liveText("自由视角", "Free Ghost"),
        ensureSplitVisibleIfLoaded: true,
        formatSuccess: (r) =>
          liveText(
            `已切换自由观察视角 @ (${r.x ?? mapped.x}, ${r.y ?? mapped.y}, Z${r.z ?? mapped.z})`,
            `Free Ghost camera active @ (${r.x ?? mapped.x}, ${r.y ?? mapped.y}, Z${r.z ?? mapped.z})`,
          ),
      },
    );
  }

  async teleportToSelectedTile(): Promise<void> {
    const doc = this.cb.getDoc();
    const pos = this.resolveControlTargetCoords();
    const mapped = this.resolveLiveTileCoords(pos.x, pos.y, pos.z);
    const relativeZ = !doc.isLiveSnapshot && this.stationZLevels.length === 0;
    await this.invokeLiveControl(
      { action: "teleport", x: mapped.x, y: mapped.y, z: mapped.z, ...(relativeZ ? { relative_z: true } : {}), resume: false },
      {
        retryLabel: liveText("传送到此格", "Teleport Here"),
        ensureSplitVisibleIfLoaded: true,
        formatSuccess: (r) =>
          liveText(
            `已传送到 (${r.x ?? mapped.x}, ${r.y ?? mapped.y}, Z${r.z ?? mapped.z})`,
            `Teleported to (${r.x ?? mapped.x}, ${r.y ?? mapped.y}, Z${r.z ?? mapped.z})`,
          ),
      },
    );
  }

  async possessLiveMob(id: string | number): Promise<void> {
    const mobId = Number(id);
    if (!Number.isFinite(mobId)) return;
    await this.invokeLiveControl(
      { action: "possess", mob_id: mobId, resume: true },
      {
        retryLabel: liveText("附身控制", "Possess"),
        ensureSplitVisibleIfLoaded: true,
        formatSuccess: (r) =>
          liveText(
            `已附身控制 #${r.mob_id ?? mobId} (${r.mob_path || "/mob"})`,
            `Possessing #${r.mob_id ?? mobId} (${r.mob_path || "/mob"})`,
          ),
      },
    );
  }

  openNativeGameWindow(): void {
    if (!this.httpUrl || !isEmbeddedInNativeApp()) return;
    if (isUnreachableRemoteLoopback(this.httpUrl)) {
      toast(
        liveText(
          "当前远程实机仅绑定回环地址，未配置 public_url。请在服主台设置公开地址后再打开原生窗口。",
          "Remote instance has no public_url configured — set public_url in Operator first.",
        ),
        true,
      );
      return;
    }
    const remote = isRemoteStudioOrigin();
    const payload: Record<string, unknown> = {
      type: "dmrun:open-native-game",
      url: this.httpUrl,
      title: this.instanceName || "DMRun Live Mapping",
    };
    if (!remote) {
      payload.playerName = "Mapper";
    }
    window.parent.postMessage(payload, window.location.origin);
    toast(
      remote
        ? liveText(
            `已打开原生客户端窗口（${this.instanceName || this.httpUrl}）`,
            `Opened native client window (${this.instanceName || this.httpUrl})`,
          )
        : liveText(
            "已打开原生客户端窗口（Mapper）",
            "Opened native client window (Mapper)",
          ),
    );
  }

  async stepTicks(ticks: number): Promise<void> {
    const confirmed = await this.confirmExternalPauseAction("step", ticks);
    if (!confirmed) return;
    const r = await this.runLivePost("atelier/live/step", { ticks });
    if (r !== undefined) {
      this.paused = true;
      await this.fetchStatus(true);
      if (this.vvTile) void this.inspectLiveTile(this.vvTile.x, this.vvTile.y, this.vvTile.z);
    }
  }

  async saveCheckpoint(): Promise<void> {
    const rawName = this.checkpointInputValue.trim();
    const name = rawName || `pre-test-${this.checkpointSeq++}`;
    const r = await this.runLivePost(
      "atelier/live/snapshot/save",
      { name },
      tr("liveCheckpointSaved").replace("{name}", name),
    );
    if (r !== undefined) {
      if (!this.snapshots.includes(name)) {
        this.snapshots = [...this.snapshots, name];
      }
      this.selectedSnapshot = name;
      this.checkpointInputValue = "";
      this.renderBar();
    }
  }

  async rewindCheckpoint(): Promise<void> {
    const name = this.selectedSnapshot || this.snapshots[this.snapshots.length - 1];
    if (!name) {
      toast(tr("liveNoCheckpoint"), true);
      return;
    }
    const r = await this.runLivePost(
      "atelier/live/snapshot/restore",
      { name },
      tr("liveRewound").replace("{name}", name),
    );
    if (r !== undefined) {
      this.paused = true;
      await this.fetchStatus(true);
      if (this.vvTile) void this.inspectLiveTile(this.vvTile.x, this.vvTile.y, this.vvTile.z);
    }
  }

  async pushEditsToLive(): Promise<void> {
    const doc = this.cb.getDoc();
    let edits: SaveTileEdit[] = doc.buildDiffEdits(false);

    // If no dirty diff tiles, fall back to pushing the active selection rectangle or selected tile
    if (edits.length === 0) {
      const sel = this.cb.getSelectionRect();
      if (sel) {
        const w = Math.min(MAX_CAPTURE_DIM, sel.width);
        const h = Math.min(MAX_CAPTURE_DIM, sel.height);
        for (let dy = 0; dy < h; dy++) {
          for (let dx = 0; dx < w; dx++) {
            const x = sel.x + dx;
            const y = sel.y + dy;
            const stack = doc.getStack(x, y);
            if (stack) edits.push({ x, y, z: doc.z, stack: stack.map(clonePrefab) });
          }
        }
      } else {
        const tPos = this.cb.getSelectedTile();
        if (tPos) {
          const stack = doc.getStack(tPos.x, tPos.y);
          if (stack) edits.push({ x: tPos.x, y: tPos.y, z: doc.z, stack: stack.map(clonePrefab) });
        }
      }
    }

    if (edits.length === 0) {
      toast(tr("liveNothingToPush"));
      return;
    }

    const liveEdits = edits.map((edit) => {
      const mapped = this.resolveLiveTileCoords(edit.x, edit.y, edit.z);
      return {
        ...edit,
        x: mapped.x,
        y: mapped.y,
        z: mapped.z,
        ...(edit.repeat
          ? {
            repeat: edit.repeat.map(([rx, ry, rz]): [number, number, number] => {
              const rm = this.resolveLiveTileCoords(rx, ry, rz);
              return [rm.x, rm.y, rm.z];
            }),
          }
          : {}),
      };
    });

    const r = await this.runLivePost(
      "atelier/live/patch",
      { edits: liveEdits },
      tr("livePushedToast").replace("{n}", String(liveEdits.length)),
    );
    if (r !== undefined && this.vvTile) {
      void this.inspectLiveTile(this.vvTile.x, this.vvTile.y, this.vvTile.z);
    }
  }

  private async openLiveServerMap(): Promise<void> {
    const files = this.liveCurrentMap?.map_files?.filter((f) => Boolean(f && f.trim())) ?? [];
    if (files.length === 0 || !this.cb.onOpenWorkspaceMap) {
      toast(
        liveText(
          "当前实机未上报源码 .dmm 路径，可直接用「↓ 从实机拉回」拉取整层快照。",
          "Live server did not report a source .dmm file path; use Pull from Live to capture a snapshot.",
        ),
        true,
      );
      return;
    }
    try {
      await this.cb.onOpenWorkspaceMap(files[0]);
    } catch (err) {
      if (!this.signal.aborted) {
        toast((err as Error).message || tr("error"), true);
      }
    }
  }

  private async captureRectChunked(opts: {
    x: number;
    y: number;
    z: number;
    width: number;
    height: number;
    stripRuntimeNoise: boolean;
    onProgress?: (done: number, total: number) => void;
    cancelSignal?: AbortSignal;
  }): Promise<{ tiles: (PrefabDto[] | null)[]; capturedCount: number }> {
    const maxX = Math.max(1, this.liveMaxX);
    const maxY = Math.max(1, this.liveMaxY);
    const x0 = Math.max(1, Math.min(maxX, Math.round(opts.x)));
    const y0 = Math.max(1, Math.min(maxY, Math.round(opts.y)));
    const w = Math.max(1, Math.min(maxX - x0 + 1, Math.round(opts.width)));
    const h = Math.max(1, Math.min(maxY - y0 + 1, Math.round(opts.height)));
    const grid = new Array<PrefabDto[] | null>(w * h).fill(null);

    const chunks: { cx: number; cy: number; cw: number; ch: number }[] = [];
    for (let dy = 0; dy < h; dy += MAX_CAPTURE_DIM) {
      for (let dx = 0; dx < w; dx += MAX_CAPTURE_DIM) {
        chunks.push({
          cx: x0 + dx,
          cy: y0 + dy,
          cw: Math.min(MAX_CAPTURE_DIM, w - dx),
          ch: Math.min(MAX_CAPTURE_DIM, h - dy),
        });
      }
    }

    let capturedCount = 0;
    for (let i = 0; i < chunks.length; i++) {
      if (this.signal.aborted || opts.cancelSignal?.aborted) {
        throw new Error(liveText("已取消拉回", "Live capture cancelled"));
      }
      const ch = chunks[i];
      opts.onProgress?.(i, chunks.length);
      const body: Record<string, unknown> = {
        x: ch.cx,
        y: ch.cy,
        z: opts.z,
        width: ch.cw,
        height: ch.ch,
      };
      if (opts.stripRuntimeNoise) {
        body.strip_runtime_noise = true;
      }
      const resp = await api.request<Record<string, unknown>>("atelier/live/capture", {
        method: "POST",
        body,
        signal: opts.cancelSignal ?? this.signal,
      });
      const tileList = Array.isArray(resp?.tiles)
        ? resp.tiles
        : Array.isArray(resp?.edits)
        ? resp.edits
        : [];
      for (let t = 0; t < tileList.length; t++) {
        const item = tileList[t];
        if (!item || Array.isArray(item) || typeof item !== "object" || !("stack" in item)) continue;
        const rec = item as Record<string, unknown>;
        const tx = Number(rec.x);
        const ty = Number(rec.y);
        if (!Number.isFinite(tx) || !Number.isFinite(ty)) continue;
        const lx = Math.round(tx) - x0;
        const ly = Math.round(ty) - y0;
        if (lx < 0 || lx >= w || ly < 0 || ly >= h) continue;
        const rawStack = Array.isArray(rec.stack) ? rec.stack : [];
        const stack = rawStack.map(normalizePrefab).filter((p): p is PrefabDto => p !== null);
        if (stack.length > 0) {
          grid[ly * w + lx] = stack;
          capturedCount++;
        }
      }
      opts.onProgress?.(i + 1, chunks.length);
    }

    return { tiles: grid, capturedCount };
  }

  openLivePullDialog(): void {
    if (this.busyAction || this.signal.aborted || this.phase !== "ready") return;
    void this.refreshLiveClients(false);

    const doc = this.cb.getDoc();
    const zLevels = this.getEffectiveLiveZLevels();
    const defaultLiveZ = this.resolveLiveZ(doc.z);
    const vpBounds = this.cb.getViewportCaptureBounds();
    const vpLiveOrigin = this.resolveLiveTileCoords(vpBounds.x, vpBounds.y, vpBounds.z || doc.z);
    const vpW = Math.max(1, Math.min(this.liveMaxX - vpLiveOrigin.x + 1, Math.round(vpBounds.width)));
    const vpH = Math.max(1, Math.min(this.liveMaxY - vpLiveOrigin.y + 1, Math.round(vpBounds.height)));

    let selectedZ = zLevels.some((z) => z.z === defaultLiveZ)
      ? defaultLiveZ
      : (zLevels[0]?.z ?? 1);
    let pullMode: "full_z" | "ruin_area" | "around_player" | "viewport" = "ruin_area";
    let destMode: "virtual" | "current" = "virtual";
    let stripNoise = false;
    let playerRadius = 64;
    let ruinPad = 2;
    let selectedArea: LiveAreaInfo | null = null;
    let areaFilter = "";
    let areasLoading = false;
    let areasError = "";
    let areasList: LiveAreaInfo[] = [];
    let pulling = false;
    let pullAbort: AbortController | null = null;

    const mapBanner = el("div", "wb-pull-banner");
    const mapTitle = this.liveCurrentMap?.name
      ? liveText(
        `当前实机地图：${this.liveCurrentMap.name}（${this.liveMaxX}×${this.liveMaxY}，共 ${this.liveMaxZ} 个 Z 层）`,
        `Live Map: ${this.liveCurrentMap.name} (${this.liveMaxX}×${this.liveMaxY}, ${this.liveMaxZ} Z-levels)`,
      )
      : liveText(
        `当前实机：${this.instanceName || this.instanceId || "Live"}（${this.liveMaxX}×${this.liveMaxY}，共 ${this.liveMaxZ} 个 Z 层）`,
        `Live Server: ${this.instanceName || this.instanceId || "Live"} (${this.liveMaxX}×${this.liveMaxY}, ${this.liveMaxZ} Z-levels)`,
      );
    mapBanner.append(
      el("span", "wb-pull-banner-title", mapTitle),
      ...(this.liveCurrentMap?.map_path
        ? [el("span", "mono muted wb-pull-banner-path", this.liveCurrentMap.map_path)]
        : []),
    );

    const previewCanvas = document.createElement("canvas");
    previewCanvas.className = "wb-pull-preview-canvas";
    previewCanvas.width = 256;
    previewCanvas.height = 256;
    const previewCaption = el("div", "wb-pull-preview-caption mono muted", liveText("点击预览中的色块可直接选中对应遗迹或区域", "Click any box on the Z-level preview to select an area/ruin"));
    const previewWrap = el("div", "wb-pull-preview-wrap", previewCanvas, previewCaption);
    let hoveredArea: LiveAreaInfo | null = null;

    const zSel = select(
      zLevels.map((zl): [string, string] => {
        const traitStr = zl.traits?.length ? ` [${zl.traits.slice(0, 3).join(", ")}]` : "";
        return [String(zl.z), `Z${zl.z} · ${zl.name}${traitStr}`];
      }),
      String(selectedZ),
    );
    zSel.className = "mono";

    const modeSel = select(
      [
        ["ruin_area", liveText("按遗迹 / 区域拉回（适合拉瓦兰、太空遗迹）", "By Ruin / Area (Lavaland & Space Ruins)")],
        ["full_z", liveText(`整层快照 (${this.liveMaxX}×${this.liveMaxY})`, `Full Z-Level Snapshot (${this.liveMaxX}×${this.liveMaxY})`)],
        ["around_player", liveText("以在线玩家为中心拉回", "Around Online Player")],
        ["viewport", liveText(`当前选区 / 视口 (${vpLiveOrigin.x}..${vpLiveOrigin.x + vpW - 1}, ${vpLiveOrigin.y}..${vpLiveOrigin.y + vpH - 1})`, `Current Selection / Viewport (${vpLiveOrigin.x}..${vpLiveOrigin.x + vpW - 1}, ${vpLiveOrigin.y}..${vpLiveOrigin.y + vpH - 1})`)],
      ],
      pullMode,
    );

    const filterSel = select(
      [
        ["debug", liveText("调试模式：原样拉回（保留生物、物品、血迹用于复现问题）", "Debug: Full Live State (keep mobs, items, blood)")],
        ["mapping", liveText("制图模式：过滤运行期噪点（排除生物、血迹、子弹、特效）", "Mapping: Clean Runtime Noise (strip mobs, blood, effects)")],
      ],
      "debug",
    );
    filterSel.onchange = () => {
      stripNoise = filterSel.value === "mapping";
    };

    const destSel = select(
      [
        ["virtual", liveText("打开为独立虚拟快照（仅导出，绝不覆盖原图）", "Open as Virtual Snapshot (Export-Only, safe)")],
        ["current", liveText("合并到当前画布对应坐标（便于看修改差异）", "Apply onto Current Canvas (same coords, shows diff)")],
      ],
      destMode,
    );
    destSel.onchange = () => {
      destMode = destSel.value === "current" ? "current" : "virtual";
      updateSummary();
    };

    // Per-mode dynamic options containers
    const ruinBox = el("div", "wb-pull-section");
    const ruinSearch = input("", "search");
    ruinSearch.placeholder = liveText("筛选遗迹或区域名、路径…", "Filter ruin or area name / path…");
    const ruinPadSel = select(
      [
        ["0", liveText("边距 0 格", "Padding 0")],
        ["2", liveText("边距 +2 格", "Padding +2")],
        ["4", liveText("边距 +4 格", "Padding +4")],
      ],
      "2",
    );
    ruinPadSel.onchange = () => {
      ruinPad = Number(ruinPadSel.value) || 0;
      updateSummary();
    };
    const ruinRefreshBtn = el("button", "", "↻");
    ruinRefreshBtn.type = "button";
    const ruinListEl = el("div", "wb-pull-area-list");
    ruinBox.append(row(ruinSearch, ruinPadSel, ruinRefreshBtn), ruinListEl);

    const playerBox = el("div", "wb-pull-section");
    const playerSel = el("select", "mono");
    const playerSizeSel = select(
      [
        ["32", "32×32"],
        ["64", "64×64"],
        ["96", "96×96"],
      ],
      "64",
    );
    playerSizeSel.onchange = () => {
      playerRadius = Number(playerSizeSel.value) || 64;
      updateSummary();
    };
    playerBox.append(
      row(
        field(liveText("选择在线玩家", "Online Player"), playerSel),
        field(liveText("拉取尺寸", "Region Size"), playerSizeSel),
      ),
    );

    const summaryEl = el("div", "wb-pull-summary mono");
    const progressEl = el("div", "wb-pull-progress");
    progressEl.hidden = true;
    const progressBarFill = el("div", "wb-pull-progress-fill");
    const progressText = el("span", "mono");
    progressEl.append(el("div", "wb-pull-progress-track", progressBarFill), progressText);

    const pullBtn = el("button", "primary", liveText("开始拉回", "Pull from Live"));
    pullBtn.type = "button";
    const cancelBtn = el("button", "", tr("cancel"));
    cancelBtn.type = "button";

    const rebuildPlayerOptions = () => {
      const prev = playerSel.value || this.selectedClientCkey;
      playerSel.replaceChildren();
      if (this.liveClients.length === 0) {
        playerSel.add(new Option(liveText("暂无在线玩家", "No online players"), ""));
      } else {
        for (const c of this.liveClients) {
          const loc = typeof c.x === "number" && typeof c.y === "number" && typeof c.z === "number"
            ? ` (${c.x}, ${c.y}, Z${c.z})`
            : "";
          playerSel.add(new Option(`${c.key || c.ckey}${c.mob_name ? ` · ${c.mob_name}` : ""}${loc}`, c.ckey));
        }
        playerSel.value = this.liveClients.some((c) => c.ckey === prev) ? prev : this.liveClients[0].ckey;
      }
    };
    rebuildPlayerOptions();
    playerSel.onchange = () => {
      const found = this.liveClients.find((c) => c.ckey === playerSel.value);
      if (found && typeof found.z === "number" && found.z >= 1) {
        selectedZ = found.z;
        zSel.value = String(selectedZ);
      }
      updateSummary();
    };

    const getEffectiveRect = (): { x: number; y: number; z: number; width: number; height: number; label: string } | null => {
      const zInfo = zLevels.find((z) => z.z === selectedZ);
      const zName = zInfo ? zInfo.name : `Z${selectedZ}`;
      if (pullMode === "full_z") {
        return {
          x: 1,
          y: 1,
          z: selectedZ,
          width: this.liveMaxX,
          height: this.liveMaxY,
          label: `Live-Z${selectedZ}-${zName}`,
        };
      }
      if (pullMode === "ruin_area") {
        if (!selectedArea) return null;
        const x1 = Math.max(1, selectedArea.min_x - ruinPad);
        const y1 = Math.max(1, selectedArea.min_y - ruinPad);
        const x2 = Math.min(this.liveMaxX, selectedArea.max_x + ruinPad);
        const y2 = Math.min(this.liveMaxY, selectedArea.max_y + ruinPad);
        return {
          x: x1,
          y: y1,
          z: selectedZ,
          width: Math.max(1, x2 - x1 + 1),
          height: Math.max(1, y2 - y1 + 1),
          label: `Live-Z${selectedZ}-${selectedArea.name}`,
        };
      }
      if (pullMode === "around_player") {
        const c = this.liveClients.find((x) => x.ckey === playerSel.value);
        if (!c || typeof c.x !== "number" || typeof c.y !== "number" || typeof c.z !== "number") {
          return null;
        }
        const half = Math.floor(playerRadius / 2);
        const x1 = Math.max(1, Math.min(this.liveMaxX - playerRadius + 1, Math.round(c.x) - half));
        const y1 = Math.max(1, Math.min(this.liveMaxY - playerRadius + 1, Math.round(c.y) - half));
        const w = Math.min(playerRadius, this.liveMaxX - x1 + 1);
        const h = Math.min(playerRadius, this.liveMaxY - y1 + 1);
        return {
          x: x1,
          y: y1,
          z: c.z,
          width: Math.max(1, w),
          height: Math.max(1, h),
          label: `Live-Z${c.z}-${c.key || c.ckey}`,
        };
      }
      return {
        x: vpLiveOrigin.x,
        y: vpLiveOrigin.y,
        z: selectedZ,
        width: vpW,
        height: vpH,
        label: `Live-Z${selectedZ}-Region`,
      };
    };

    const drawPreview = () => {
      const ctx = previewCanvas.getContext("2d");
      if (!ctx) return;
      const cw = previewCanvas.width;
      const ch = previewCanvas.height;
      const maxX = Math.max(1, this.liveMaxX);
      const maxY = Math.max(1, this.liveMaxY);
      const toCx = (tx: number) => ((tx - 1) / maxX) * cw;
      const toCy = (ty: number) => ((maxY - ty) / maxY) * ch;

      ctx.fillStyle = "#0b111b";
      ctx.fillRect(0, 0, cw, ch);

      // Subtle 32-tile grid
      ctx.strokeStyle = "rgba(148, 163, 184, 0.1)";
      ctx.lineWidth = 1;
      for (let gx = 32; gx < maxX; gx += 32) {
        const x = Math.round(toCx(gx)) + 0.5;
        ctx.beginPath();
        ctx.moveTo(x, 0);
        ctx.lineTo(x, ch);
        ctx.stroke();
      }
      for (let gy = 32; gy < maxY; gy += 32) {
        const y = Math.round(toCy(gy)) + 0.5;
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(cw, y);
        ctx.stroke();
      }

      // Draw area / ruin bounding boxes
      const nonSpace = areasList.filter((a) => !a.is_default_space);
      for (const a of nonSpace) {
        const rx = toCx(a.min_x);
        const ry = toCy(a.max_y);
        const rw = Math.max(2, ((a.max_x - a.min_x + 1) / maxX) * cw);
        const rh = Math.max(2, ((a.max_y - a.min_y + 1) / maxY) * ch);
        const isSel = selectedArea?.area_id === a.area_id;
        const isHov = hoveredArea?.area_id === a.area_id;
        if (isSel) {
          ctx.fillStyle = "rgba(56, 189, 248, 0.42)";
          ctx.strokeStyle = "#7dd3fc";
          ctx.lineWidth = 1.5;
        } else if (isHov) {
          ctx.fillStyle = a.is_ruin ? "rgba(251, 191, 36, 0.45)" : "rgba(56, 189, 248, 0.34)";
          ctx.strokeStyle = a.is_ruin ? "#fde68a" : "#bae6fd";
          ctx.lineWidth = 1.25;
        } else if (a.is_ruin) {
          ctx.fillStyle = "rgba(245, 158, 11, 0.28)";
          ctx.strokeStyle = "rgba(251, 191, 36, 0.72)";
          ctx.lineWidth = 1;
        } else {
          ctx.fillStyle = "rgba(45, 212, 191, 0.2)";
          ctx.strokeStyle = "rgba(45, 212, 191, 0.55)";
          ctx.lineWidth = 1;
        }
        ctx.fillRect(rx, ry, rw, rh);
        ctx.strokeRect(rx + 0.5, ry + 0.5, Math.max(1, rw - 1), Math.max(1, rh - 1));
      }

      // Draw online players on this Z-level
      for (const c of this.liveClients) {
        if (c.z !== selectedZ || typeof c.x !== "number" || typeof c.y !== "number") continue;
        const px = toCx(c.x + 0.5);
        const py = toCy(c.y - 0.5);
        ctx.fillStyle = "#22c55e";
        ctx.beginPath();
        ctx.arc(px, py, 3.5, 0, Math.PI * 2);
        ctx.fill();
        ctx.strokeStyle = "#052e16";
        ctx.lineWidth = 1;
        ctx.stroke();
      }

      // Draw effective pull rectangle
      const rect = getEffectiveRect();
      if (rect && rect.z === selectedZ) {
        const rx = toCx(rect.x);
        const ry = toCy(rect.y + rect.height - 1);
        const rw = Math.max(3, (rect.width / maxX) * cw);
        const rh = Math.max(3, (rect.height / maxY) * ch);
        ctx.save();
        ctx.strokeStyle = "#38bdf8";
        ctx.lineWidth = 2;
        ctx.setLineDash([4, 3]);
        ctx.strokeRect(rx + 1, ry + 1, Math.max(2, rw - 2), Math.max(2, rh - 2));
        ctx.restore();
      }

      // Corner orientation badge
      ctx.fillStyle = "rgba(226, 232, 240, 0.75)";
      ctx.font = "10px ui-monospace, SFMono-Regular, monospace";
      const zInfo = zLevels.find((z) => z.z === selectedZ);
      ctx.fillText(`Z${selectedZ}${zInfo && zInfo.name !== `Z${selectedZ}` ? ` · ${zInfo.name}` : ""}`, 6, 13);
      if (areasLoading) {
        ctx.fillStyle = "rgba(15, 23, 42, 0.72)";
        ctx.fillRect(0, ch / 2 - 14, cw, 28);
        ctx.fillStyle = "#cbd5e1";
        ctx.textAlign = "center";
        ctx.fillText(liveText("正在扫描 Z 层区域分布…", "Scanning Z-level areas…"), cw / 2, ch / 2 + 4);
        ctx.textAlign = "start";
      } else if (nonSpace.length === 0 && !areasError) {
        ctx.fillStyle = "rgba(148, 163, 184, 0.75)";
        ctx.textAlign = "center";
        ctx.fillText(liveText("该层无命名区域（可拉整层）", "No named areas (pull full Z)"), cw / 2, ch / 2 + 4);
        ctx.textAlign = "start";
      }
    };

    const pickAreaAtCanvasEvent = (ev: MouseEvent): LiveAreaInfo | null => {
      const bounds = previewCanvas.getBoundingClientRect();
      if (!bounds.width || !bounds.height) return null;
      const nx = (ev.clientX - bounds.left) / bounds.width;
      const ny = (ev.clientY - bounds.top) / bounds.height;
      const tx = 1 + nx * this.liveMaxX;
      const ty = this.liveMaxY - ny * this.liveMaxY;
      // Prefer smallest matching non-space area so nested ruins win over outer zones
      let best: LiveAreaInfo | null = null;
      let bestSpan = Infinity;
      for (const a of areasList) {
        if (a.is_default_space) continue;
        if (tx >= a.min_x - 2 && tx <= a.max_x + 2 && ty >= a.min_y - 2 && ty <= a.max_y + 2) {
          const span = a.width * a.height;
          if (span < bestSpan) {
            best = a;
            bestSpan = span;
          }
        }
      }
      return best;
    };

    previewCanvas.onmousemove = (ev) => {
      const hit = pickAreaAtCanvasEvent(ev);
      if (hit?.area_id !== hoveredArea?.area_id) {
        hoveredArea = hit;
        drawPreview();
      }
      if (hit) {
        previewCanvas.style.cursor = "pointer";
        previewCaption.textContent = `${hit.is_ruin ? "[遗迹] " : ""}${hit.name} (${hit.min_x}..${hit.max_x}, ${hit.min_y}..${hit.max_y})`;
      } else {
        previewCanvas.style.cursor = "default";
        previewCaption.textContent = liveText(
          "点击预览中的色块可直接选中对应遗迹或区域",
          "Click any box on the Z-level preview to select an area/ruin",
        );
      }
    };
    previewCanvas.onmouseleave = () => {
      if (hoveredArea) {
        hoveredArea = null;
        drawPreview();
      }
    };
    previewCanvas.onclick = (ev) => {
      const hit = pickAreaAtCanvasEvent(ev);
      if (!hit) return;
      selectedArea = hit;
      if (pullMode !== "ruin_area") {
        pullMode = "ruin_area";
        modeSel.value = "ruin_area";
        updateModeVisibility();
      }
      renderRuinList();
      updateSummary();
    };

    const renderRuinList = () => {
      ruinListEl.replaceChildren();
      if (areasLoading) {
        ruinListEl.append(muted(liveText("正在扫描该 Z 层的所有遗迹与区域…", "Scanning areas & ruins on this Z-level…")));
        return;
      }
      if (areasError) {
        const quickFullBtn = el("button", "wb-mini-btn", liveText("改用「整层快照」拉回", "Switch to Full Z-Level"));
        quickFullBtn.type = "button";
        quickFullBtn.onclick = () => {
          pullMode = "full_z";
          modeSel.value = "full_z";
          updateModeVisibility();
        };
        const quickPlayerBtn = el("button", "wb-mini-btn", liveText("改用「以玩家为中心」", "Switch to Around Player"));
        quickPlayerBtn.type = "button";
        quickPlayerBtn.onclick = () => {
          pullMode = "around_player";
          modeSel.value = "around_player";
          updateModeVisibility();
        };
        ruinListEl.append(
          el("div", "wb-pull-area-err muted", areasError),
          row(quickFullBtn, quickPlayerBtn),
        );
        return;
      }
      const q = areaFilter.trim().toLowerCase();
      const filtered = areasList.filter((a) => {
        if (!q) return !a.is_default_space;
        return a.name.toLowerCase().includes(q) || a.path.toLowerCase().includes(q);
      });
      if (filtered.length === 0) {
        ruinListEl.append(
          muted(
            q
              ? liveText("未找到匹配的区域。", "No matching areas found.")
              : liveText("该 Z 层没有检测到特殊遗迹/命名区域，可切换「整层快照」直接拉满整层。", "No named areas/ruins found on this Z-level; switch to Full Z-Level Snapshot."),
          ),
        );
        return;
      }
      for (const area of filtered.slice(0, 160)) {
        const isSel = selectedArea?.area_id === area.area_id;
        const item = el(
          "button",
          `wb-pull-area-item ${isSel ? "is-selected" : ""}`,
          el(
            "div",
            "wb-pull-area-top",
            area.is_ruin ? el("span", "wb-pull-ruin-tag", liveText("遗迹", "RUIN")) : null,
            el("strong", "", area.name),
            el("span", "wb-pull-area-dim mono", `${area.width}×${area.height} · ${area.tile_count}格`),
          ),
          el(
            "div",
            "wb-pull-area-sub mono muted",
            `${area.path}  (${area.min_x}..${area.max_x}, ${area.min_y}..${area.max_y})`,
          ),
        );
        item.type = "button";
        item.onclick = () => {
          selectedArea = area;
          renderRuinList();
          updateSummary();
        };
        ruinListEl.append(item);
      }
    };

    const loadAreasForZ = async (z: number) => {
      areasLoading = true;
      areasError = "";
      areasList = [];
      selectedArea = null;
      renderRuinList();
      updateSummary();
      try {
        const resp = await api.request<{ areas?: LiveAreaInfo[] }>("atelier/live/areas", {
          query: { z },
          signal: this.signal,
        });
        if (this.signal.aborted) return;
        areasList = Array.isArray(resp?.areas) ? resp.areas : [];
        selectedArea = areasList.find((a) => !a.is_default_space) ?? areasList[0] ?? null;
      } catch (err) {
        if (this.signal.aborted) return;
        const st = (err as { status?: number }).status;
        const msg = (err as Error).message || "";
        const isLegacyServer = st === 404 || st === 405 || /POST required/i.test(msg);
        areasError = isLegacyServer
          ? liveText(
            "当前运行中的游戏服务端尚未重启加载 /admin/map/areas 接口（本局结束或重启后会自动列出所有 Z 层名称与拉瓦兰/太空遗迹）。现在可点击下方按钮直接使用「整层快照」或「以玩家为中心」拉回：",
            "Running game server binary does not expose /admin/map/areas yet (restart/next round enables Z-level names & ruin listing). Use Full Z-Level or Around Player below:",
          )
          : msg || tr("error");
      } finally {
        areasLoading = false;
        renderRuinList();
        updateSummary();
      }
    };

    const updateModeVisibility = () => {
      ruinBox.hidden = pullMode !== "ruin_area";
      playerBox.hidden = pullMode !== "around_player";
      zSel.disabled = pullMode === "around_player";
      if (pullMode === "full_z" || pullMode === "ruin_area") {
        destMode = "virtual";
        destSel.value = "virtual";
      }
      if (pullMode === "around_player") {
        rebuildPlayerOptions();
        const c = this.liveClients.find((x) => x.ckey === playerSel.value);
        if (c && typeof c.z === "number" && c.z >= 1) {
          selectedZ = c.z;
          zSel.value = String(selectedZ);
        }
      }
      updateSummary();
    };

    const updateSummary = () => {
      const rect = getEffectiveRect();
      if (!rect) {
        summaryEl.textContent = liveText("请先选择要拉回的目标区域或在线玩家。", "Select a target area or online player first.");
        pullBtn.disabled = true;
        drawPreview();
        return;
      }
      const chunksX = Math.ceil(rect.width / MAX_CAPTURE_DIM);
      const chunksY = Math.ceil(rect.height / MAX_CAPTURE_DIM);
      const totalChunks = chunksX * chunksY;
      const canMergeCurrent =
        !doc.isLiveSnapshot &&
        rect.x + rect.width - 1 <= doc.width &&
        rect.y + rect.height - 1 <= doc.height;
      const currentOpt = destSel.querySelector('option[value="current"]') as HTMLOptionElement | null;
      if (currentOpt) currentOpt.disabled = !canMergeCurrent;
      if (!canMergeCurrent && destMode === "current") {
        destMode = "virtual";
        destSel.value = "virtual";
      }
      summaryEl.textContent = liveText(
        `拉取坐标：X ${rect.x}..${rect.x + rect.width - 1}, Y ${rect.y}..${rect.y + rect.height - 1}, Z=${rect.z} (${rect.width}×${rect.height}，分 ${totalChunks} 块无卡顿拉取)`,
        `Target: X ${rect.x}..${rect.x + rect.width - 1}, Y ${rect.y}..${rect.y + rect.height - 1}, Z=${rect.z} (${rect.width}×${rect.height}, ${totalChunks} chunk${totalChunks > 1 ? "s" : ""})`,
      );
      pullBtn.disabled = pulling;
      drawPreview();
    };

    zSel.onchange = () => {
      selectedZ = Number(zSel.value) || 1;
      void loadAreasForZ(selectedZ);
    };
    modeSel.onchange = () => {
      pullMode = modeSel.value as typeof pullMode;
      updateModeVisibility();
      if (areasList.length === 0 && !areasLoading && !areasError) {
        void loadAreasForZ(selectedZ);
      }
    };
    ruinSearch.oninput = () => {
      areaFilter = ruinSearch.value;
      renderRuinList();
    };
    ruinRefreshBtn.onclick = () => void loadAreasForZ(selectedZ);

    const d = modal(
      liveText("从实机世界拉回地图", "Pull Map from Live Server"),
      el(
        "div",
        "wb-pull-modal stack",
        mapBanner,
        row(
          field(liveText("目标实机 Z 层", "Target Live Z-Level"), zSel),
          field(liveText("拉回方式", "Pull Scope"), modeSel),
        ),
        el(
          "div",
          "wb-pull-body",
          el("div", "wb-pull-controls stack", ruinBox, playerBox),
          previewWrap,
        ),
        row(
          field(liveText("实体过滤", "Capture Filter"), filterSel),
          field(liveText("打开方式", "Destination"), destSel),
        ),
        summaryEl,
        progressEl,
        row(cancelBtn, pullBtn),
      ),
    );
    d.classList.add("wb-dialog", "wb-pull-dialog");

    cancelBtn.onclick = () => {
      pullAbort?.abort();
      d.close();
    };
    d.addEventListener("close", () => {
      pullAbort?.abort();
    });

    pullBtn.onclick = async () => {
      const rect = getEffectiveRect();
      if (!rect || pulling) return;
      pulling = true;
      this.busyAction = true;
      pullAbort = new AbortController();
      pullBtn.disabled = true;
      progressEl.hidden = false;
      progressBarFill.style.width = "0%";
      progressText.textContent = liveText("准备拉取…", "Starting capture…");
      this.renderBar();

      try {
        const { tiles, capturedCount } = await this.captureRectChunked({
          x: rect.x,
          y: rect.y,
          z: rect.z,
          width: rect.width,
          height: rect.height,
          stripRuntimeNoise: stripNoise,
          cancelSignal: pullAbort.signal,
          onProgress: (done, total) => {
            const pct = total > 0 ? Math.round((done / total) * 100) : 100;
            progressBarFill.style.width = `${pct}%`;
            progressText.textContent = liveText(
              `正在拉回区块 ${done} / ${total} (${pct}%)…`,
              `Capturing chunk ${done} / ${total} (${pct}%)…`,
            );
          },
        });
        if (this.signal.aborted || pullAbort.signal.aborted) return;

        if (destMode === "virtual" && this.cb.onAdoptVirtualDoc) {
          const zInfo = zLevels.find((z) => z.z === rect.z);
          const vdoc = MapDocument.createLiveSnapshot({
            width: rect.width,
            height: rect.height,
            liveZ: rect.z,
            liveOriginX: rect.x,
            liveOriginY: rect.y,
            title: `${rect.label} (${rect.x},${rect.y} Z${rect.z})`,
            zLabel: zInfo ? `Z${rect.z} · ${zInfo.name}` : `Live Z${rect.z}`,
            tiles,
          });
          await this.cb.onAdoptVirtualDoc(vdoc);
          toast(
            liveText(
              `已将实机 Z${rect.z} (${rect.width}×${rect.height}，${capturedCount} 格) 打开为只读导出快照`,
              `Opened live Z${rect.z} (${rect.width}×${rect.height}, ${capturedCount} tiles) as export-only snapshot`,
            ),
          );
        } else {
          const targetZ = this.resolveEditorZ(rect.z, doc.z);
          let applied = 0;
          doc.beginBatch("live_capture");
          try {
            for (let dy = 0; dy < rect.height; dy++) {
              for (let dx = 0; dx < rect.width; dx++) {
                const stack = tiles[dy * rect.width + dx];
                if (stack && doc.hasZLoaded(targetZ)) {
                  if (doc.setTileStack(rect.x + dx, rect.y + dy, stack, targetZ)) applied++;
                }
              }
            }
          } finally {
            doc.commitBatch();
          }
          if (applied > 0) this.cb.onDocMutated();
          toast(
            liveText(
              `已拉回 ${applied} 格到当前画布 (X ${rect.x}..${rect.x + rect.width - 1}, Y ${rect.y}..${rect.y + rect.height - 1}, Z${rect.z})`,
              `Pulled ${applied} tiles into canvas (X ${rect.x}..${rect.x + rect.width - 1}, Y ${rect.y}..${rect.y + rect.height - 1}, Z${rect.z})`,
            ),
          );
        }
        d.close();
      } catch (err) {
        if (!this.signal.aborted && !pullAbort.signal.aborted) {
          toast((err as Error).message || tr("error"), true);
        }
      } finally {
        pulling = false;
        this.busyAction = false;
        pullAbort = null;
        progressEl.hidden = true;
        pullBtn.disabled = false;
        this.renderBar();
      }
    };

    updateModeVisibility();
    void loadAreasForZ(selectedZ);
  }

  async captureFromLive(): Promise<void> {
    this.openLivePullDialog();
  }

  private applyCaptureResponse(
    doc: MapDocument,
    resp: Record<string, unknown> | null | undefined,
    originX: number,
    originY: number,
    originZ: number,
    width: number,
    height: number,
  ): number {
    if (!resp || typeof resp !== "object") return 0;

    let applied = 0;
    doc.beginBatch("live_capture");
    try {
      const tileList = Array.isArray(resp.tiles)
        ? resp.tiles
        : Array.isArray(resp.edits)
        ? resp.edits
        : null;

      if (tileList) {
        for (let i = 0; i < tileList.length; i++) {
          const item = tileList[i];
          if (!item) continue;

          // Format A: { x, y, z?, stack: PrefabDto[] }
          if (!Array.isArray(item) && typeof item === "object" && "stack" in item) {
            const rec = item as Record<string, unknown>;
            const tx = Number(rec.x);
            const ty = Number(rec.y);
            const tz = rec.z !== undefined ? this.resolveEditorZ(Number(rec.z), originZ) : originZ;
            const rawStack = Array.isArray(rec.stack) ? rec.stack : [];
            const stack = rawStack.map(normalizePrefab).filter((p): p is PrefabDto => p !== null);
            if (Number.isFinite(tx) && Number.isFinite(ty) && stack.length > 0 && doc.hasZLoaded(tz)) {
              if (doc.setTileStack(tx, ty, stack, tz)) applied++;
            }
            continue;
          }

          // Format B: row-major grid of PrefabDto[] stacks matching (width * height)
          if (Array.isArray(item) && i < width * height) {
            const dx = i % width;
            const dy = Math.floor(i / width);
            const tx = originX + dx;
            const ty = originY + dy;
            const stack = item.map(normalizePrefab).filter((p): p is PrefabDto => p !== null);
            if (stack.length > 0 && doc.hasZLoaded(originZ)) {
              if (doc.setTileStack(tx, ty, stack, originZ)) applied++;
            }
          }
        }
      }
    } finally {
      doc.commitBatch();
    }
    return applied;
  }

  // --- Live VV Mutations ---

  private async setLiveVar(id: string, varName: string, rawValue: string): Promise<void> {
    if (!varName.trim()) return;
    try {
      await api.request("atelier/live/vv/set", {
        method: "POST",
        body: { id: /^\d+$/.test(id) ? Number(id) : id, var: varName.trim(), value: rawValue },
        signal: this.signal,
      });
      if (this.signal.aborted) return;
      toast(`VV ${varName.trim()} = ${rawValue}`);
      await this.inspectLiveObj(id);
    } catch (err) {
      if (!this.signal.aborted) toast((err as Error).message || tr("error"), true);
    }
  }

  private async spawnActiveBrushLive(): Promise<void> {
    if (!this.vvTile) return;
    const brush = this.cb.getActiveBrush();
    try {
      const liveCoords = this.resolveLiveTileCoords(this.vvTile.x, this.vvTile.y, this.vvTile.z);
      await api.request("atelier/live/vv/spawn", {
        method: "POST",
        body: {
          path: brush.path,
          x: liveCoords.x,
          y: liveCoords.y,
          z: liveCoords.z,
          ...(brush.vars.length ? { vars: brush.vars } : {}),
        },
        signal: this.signal,
      });
      if (this.signal.aborted) return;
      toast(tr("liveVvSpawned").replace("{path}", brush.path));
      await this.inspectLiveTile(this.vvTile.x, this.vvTile.y, this.vvTile.z);
    } catch (err) {
      if (!this.signal.aborted) toast((err as Error).message || tr("error"), true);
    }
  }

  private async deleteLiveAtom(id: string | number): Promise<void> {
    try {
      await api.request("atelier/live/vv/delete", {
        method: "POST",
        body: { id: typeof id === "string" && /^\d+$/.test(id) ? Number(id) : id },
        signal: this.signal,
      });
      if (this.signal.aborted) return;
      if (this.vvSelectedId === String(id)) {
        this.vvSelectedId = null;
        this.vvSelectedObj = null;
      }
      toast(tr("liveVvDeleted").replace("{id}", String(id)));
      if (this.vvTile) {
        await this.inspectLiveTile(this.vvTile.x, this.vvTile.y, this.vvTile.z);
      }
    } catch (err) {
      if (!this.signal.aborted) toast((err as Error).message || tr("error"), true);
    }
  }

  // --- UI Renderers ---

  private renderBar(forceRebuild = true): void {
    // Preserve input/select focus during background 1.5s status polls when phase hasn't changed
    if (!forceRebuild && this.renderedPhase === this.phase) {
      const activeEl = document.activeElement;
      const focusedInside = activeEl !== null && this.barEl.contains(activeEl) &&
        (activeEl instanceof HTMLInputElement || activeEl instanceof HTMLSelectElement);
      if (this.phase === "ready" && focusedInside && this.statusPillEl) {
        const statusText = (this.paused ? tr("livePausedStatus") : tr("liveRunningStatus"))
          .replace("{tick}", String(this.tick));
        this.statusPillEl.textContent = statusText;
        this.statusPillEl.className = `wb-live-pill ${this.paused ? "is-paused" : "is-running"} mono`;
        if (this.pushBtnEl) {
          const dirtyCount = this.cb.getDoc().totalChangedTiles;
          const pushLabel = dirtyCount > 0 ? `${tr("livePushMap")} (${dirtyCount})` : tr("livePushMap");
          this.pushBtnEl.textContent = "↑ " + pushLabel;
        }
        return;
      }
      if (this.phase === "booting" && this.bootTailEl) {
        if (this.bootPillEl) {
          this.bootPillEl.textContent = this.formatBootPillText();
        }
        this.bootTailEl.textContent = this.bootLogs[this.bootLogs.length - 1] ?? "";
        if (this.bootLogsEl) {
          this.bootLogsEl.textContent = this.bootLogs.length ? this.bootLogs.join("\n") : tr("liveBootingWait");
          this.bootLogsEl.scrollTop = this.bootLogsEl.scrollHeight;
        }
        return;
      }
    }

    this.renderedPhase = this.phase;
    this.statusPillEl = null;
    this.pushBtnEl = null;
    this.bootPillEl = null;
    this.bootTailEl = null;
    this.bootLogsEl = null;
    this.barEl.dataset.phase = this.phase;

    if (this.phase === "idle") {
      const hasLinked = this.studioInstances.length > 0;
      const linkedControls: (Node | null)[] = [];
      if (hasLinked) {
        if (this.studioInstances.length > 1) {
          const instSel = el("select", "wb-live-snap-sel mono");
          for (const inst of this.studioInstances) {
            instSel.add(new Option(inst.name || inst.id, inst.id));
          }
          instSel.value = this.selectedStudioInstanceId || this.studioInstances[0].id;
          instSel.onchange = () => {
            this.selectedStudioInstanceId = instSel.value;
          };
          linkedControls.push(instSel);
        }
        const activeInst = this.studioInstances.find((i) => i.id === this.selectedStudioInstanceId)
          ?? this.studioInstances[0];
        const linkLabel = this.studioInstances.length === 1 && activeInst?.name
          ? `${tr("liveLinkStudioBtn")}: ${activeInst.name}`
          : tr("liveLinkStudioBtn");
        const linkBtn = el("button", "wb-live-btn primary", linkLabel);
        linkBtn.type = "button";
        linkBtn.title = tr("liveLinkStudioTip");
        linkBtn.disabled = this.busyAction;
        linkBtn.onclick = () => void this.attachStudioInstance(activeInst?.id);
        linkedControls.push(linkBtn, el("span", "wb2-sep"));
      }

      const startBtn = el("button", `wb-live-btn ${hasLinked ? "" : "primary"}`, tr("liveLaunchManaged"));
      startBtn.type = "button";
      startBtn.disabled = this.busyAction;
      startBtn.onclick = () => void this.startManaged();

      const urlInp = input(this.attachUrlValue, "text");
      urlInp.className = "wb-live-url-inp mono";
      urlInp.placeholder = "http://127.0.0.1:8380";
      urlInp.oninput = () => {
        this.attachUrlValue = urlInp.value;
      };

      const tokInp = input(this.attachTokenValue, "password");
      tokInp.className = "wb-live-tok-inp mono";
      tokInp.placeholder = tr("liveAdminTokenOpt");
      tokInp.oninput = () => {
        this.attachTokenValue = tokInp.value;
      };

      const attachBtn = el("button", "wb-live-btn", tr("liveAttachBtn"));
      attachBtn.type = "button";
      attachBtn.disabled = this.busyAction;
      attachBtn.onclick = () => void this.attachExisting();

      urlInp.onkeydown = tokInp.onkeydown = (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          void this.attachExisting();
        }
      };

      const closeBtn = el("button", "wb-icon-mini", "×");
      closeBtn.type = "button";
      closeBtn.title = tr("close");
      closeBtn.onclick = () => {
        this.barOpen = false;
        this.barEl.hidden = true;
        this.cb.onStateChanged();
      };

      const dmeHint = this.cb.getIndex()?.dme;
      const hintChip = dmeHint
        ? el("span", "wb-live-dme-hint mono", dmeHint.split(/[\\/]/).at(-1) || dmeHint)
        : null;

      this.barEl.replaceChildren(
        el(
          "div",
          "wb-live-bar-row",
          el("span", "wb-live-pill is-idle", tr("liveMode")),
          ...linkedControls,
          startBtn,
          hintChip,
          el("span", "wb2-sep"),
          el("span", "wb-live-lbl", tr("liveAttachLabel")),
          urlInp,
          tokInp,
          attachBtn,
          el("span", "wb-live-spacer"),
          closeBtn,
        ),
      );
      return;
    }

    if (this.phase === "booting") {
      const logToggleBtn = el(
        "button",
        "wb-live-btn",
        this.logsExpanded ? tr("liveHideLogs") : tr("liveShowLogs"),
      );
      logToggleBtn.type = "button";
      logToggleBtn.onclick = () => {
        this.logsExpanded = !this.logsExpanded;
        this.renderBar();
      };

      const stopBtn = el("button", "wb-live-btn danger", tr("liveStop"));
      stopBtn.type = "button";
      stopBtn.disabled = this.stopping;
      stopBtn.onclick = () => void this.stop();

      const bootPill = el("span", "wb-live-pill is-booting", this.formatBootPillText());
      const logText = this.bootLogs.length ? this.bootLogs.join("\n") : tr("liveBootingWait");
      const tailEl = el("span", "wb-live-boot-tail mono", this.bootLogs[this.bootLogs.length - 1] ?? "");
      const logsDrawer = this.logsExpanded
        ? el("pre", "wb-live-logs mono", logText)
        : null;
      this.bootPillEl = bootPill;
      this.bootTailEl = tailEl;
      this.bootLogsEl = logsDrawer;

      const rowNode = el(
        "div",
        "wb-live-bar-row",
        el("span", "wb-live-spinner"),
        bootPill,
        tailEl,
        el("span", "wb-live-spacer"),
        logToggleBtn,
        stopBtn,
      );
      if (logsDrawer) {
        this.barEl.replaceChildren(rowNode, logsDrawer);
      } else {
        this.barEl.replaceChildren(rowNode);
      }
      if (logsDrawer) logsDrawer.scrollTop = logsDrawer.scrollHeight;
      return;
    }

    if (this.phase === "error") {
      const retryBtn = el("button", "wb-live-btn primary", tr("liveRetry"));
      retryBtn.type = "button";
      retryBtn.onclick = () => void this.startManaged();

      const resetBtn = el("button", "wb-live-btn", tr("liveBackIdle"));
      resetBtn.type = "button";
      resetBtn.onclick = () => {
        this.phase = "idle";
        this.errorMsg = "";
        this.renderBar();
        this.cb.onStateChanged();
      };

      const logsDrawer = this.bootLogs.length
        ? el("pre", "wb-live-logs mono", this.bootLogs.slice(-30).join("\n"))
        : null;

      const errRow = el(
        "div",
        "wb-live-bar-row",
        el("span", "wb-live-pill is-error", tr("liveError")),
        el("span", "wb-live-err-msg", this.errorMsg),
        el("span", "wb-live-spacer"),
        retryBtn,
        resetBtn,
      );
      if (logsDrawer) {
        this.barEl.replaceChildren(errRow, logsDrawer);
      } else {
        this.barEl.replaceChildren(errRow);
      }
      return;
    }

    // phase === "ready"
    const statusText = (this.paused ? tr("livePausedStatus") : tr("liveRunningStatus"))
      .replace("{tick}", String(this.tick));
    const statusPill = el(
      "span",
      `wb-live-pill ${this.paused ? (this.isAttachedExternal() ? "is-error" : "is-paused") : "is-running"} mono`,
      this.paused && this.isAttachedExternal()
        ? liveText(`⚠ 在线服已暂停 · ${statusText}`, `⚠ LIVE SERVER PAUSED · ${statusText}`)
        : statusText,
    );
    this.statusPillEl = statusPill;

    const playPauseBtn = el(
      "button",
      `wb-live-btn ${this.paused ? "primary" : ""}`,
      this.paused && this.isAttachedExternal()
        ? liveText("立即恢复运行", "Resume Live Server")
        : (this.paused ? tr("liveResume") : tr("livePause")),
    );
    playPauseBtn.type = "button";
    playPauseBtn.disabled = this.busyAction;
    playPauseBtn.onclick = () => void this.togglePauseResume();

    const step1Btn = el("button", "wb-live-btn mono", "+1");
    step1Btn.type = "button";
    step1Btn.title = tr("liveStep1Tip");
    step1Btn.disabled = this.busyAction;
    step1Btn.onclick = () => void this.stepTicks(1);

    const step10Btn = el("button", "wb-live-btn mono", "+10");
    step10Btn.type = "button";
    step10Btn.title = tr("liveStep10Tip");
    step10Btn.disabled = this.busyAction;
    step10Btn.onclick = () => void this.stepTicks(10);

    // Snapshot / Time-Rewind controls
    const ckInp = input(this.checkpointInputValue, "text");
    ckInp.className = "wb-live-ck-inp mono";
    ckInp.placeholder = `pre-test-${this.checkpointSeq}`;
    ckInp.oninput = () => {
      this.checkpointInputValue = ckInp.value;
    };

    const saveCkBtn = el("button", "wb-live-btn", tr("liveSaveCheckpoint"));
    saveCkBtn.type = "button";
    saveCkBtn.disabled = this.busyAction;
    saveCkBtn.onclick = () => void this.saveCheckpoint();

    const snapSel = el("select", "wb-live-snap-sel mono");
    if (this.snapshots.length === 0) {
      snapSel.add(new Option(tr("liveNoSnapshotsOpt"), ""));
      snapSel.disabled = true;
    } else {
      for (const s of this.snapshots) {
        snapSel.add(new Option(s, s));
      }
      if (!this.selectedSnapshot || !this.snapshots.includes(this.selectedSnapshot)) {
        this.selectedSnapshot = this.snapshots[this.snapshots.length - 1];
      }
      snapSel.value = this.selectedSnapshot;
      snapSel.onchange = () => {
        this.selectedSnapshot = snapSel.value;
      };
    }

    const rewindBtn = el("button", "wb-live-btn wb-live-rewind", tr("liveRewind"));
    rewindBtn.type = "button";
    rewindBtn.disabled = this.busyAction || this.snapshots.length === 0;
    rewindBtn.onclick = () => void this.rewindCheckpoint();

    // Two-Way Map Sync controls (primary workflow)
    const dirtyCount = this.cb.getDoc().totalChangedTiles;
    const pushLabel = dirtyCount > 0 ? `${tr("livePushMap")} (${dirtyCount})` : tr("livePushMap");
    const pushBtn = el("button", `wb-live-btn ${dirtyCount > 0 ? "primary" : ""}`, "↑ " + pushLabel);
    pushBtn.type = "button";
    pushBtn.title = tr("livePushTip");
    pushBtn.disabled = this.busyAction;
    pushBtn.onclick = () => void this.pushEditsToLive();
    this.pushBtnEl = pushBtn;

    const captureBtn = el("button", "wb-live-btn", "↓ " + tr("liveCaptureMap"));
    captureBtn.type = "button";
    captureBtn.title = tr("liveCaptureTip");
    captureBtn.disabled = this.busyAction;
    captureBtn.onclick = () => void this.captureFromLive();

    // Actor Tools toggle (replaces the old emoji buttons; requires explicit target client)
    const actorCountSuffix = this.liveClients.length > 0 ? ` (${this.liveClients.length})` : "";
    const actorToolsBtn = el(
      "button",
      "wb-live-btn",
      liveText(`角色工具${actorCountSuffix}`, `Actor Tools${actorCountSuffix}`) + (this.actorToolsOpen ? " ▴" : " ▾"),
    );
    actorToolsBtn.type = "button";
    actorToolsBtn.setAttribute("aria-pressed", String(this.actorToolsOpen));
    actorToolsBtn.title = liveText(
      "按指定玩家执行定位、传送、观察者切换或生成测试角色（不会误操作其他在线玩家）",
      "Locate, teleport, switch ghost, or spawn a test character for an explicitly selected player",
    );
    actorToolsBtn.onclick = () => {
      this.actorToolsOpen = !this.actorToolsOpen;
      if (this.actorToolsOpen) {
        void this.refreshLiveClients(true);
      }
      this.renderBar(true);
      this.cb.onStateChanged();
    };

    const unreachableLoopback = isUnreachableRemoteLoopback(this.httpUrl);
    const nativeBtn = isEmbeddedInNativeApp()
      ? el("button", "wb-live-btn wb-live-ctrl-native", liveText("原生窗口", "Native Window"))
      : null;
    if (nativeBtn) {
      nativeBtn.type = "button";
      nativeBtn.title = unreachableLoopback
        ? liveText(
            "当前远程实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）",
            "Remote target is bound to loopback without a public_url (configure public_url in Operator)",
          )
        : liveText(
            "在独立原生 wgpu 客户端窗口中运行实时映射测试",
            "Open Live Mapping in native wgpu client window",
          );
      nativeBtn.disabled = !this.httpUrl || unreachableLoopback;
      nativeBtn.onclick = () => this.openNativeGameWindow();
    }

    // Split-Pane WebGPU & Session controls
    const splitBtn = el("button", "wb-live-btn", tr("liveSplitToggle"));
    splitBtn.type = "button";
    splitBtn.setAttribute("aria-pressed", String(this.splitOpen));
    splitBtn.disabled = !this.httpUrl;
    splitBtn.onclick = () => this.setSplitOpen(!this.splitOpen);

    const openTabBtn = el("a", "wb-live-btn wb-live-link", "↗ " + tr("liveOpenTab"));
    if (this.httpUrl && !unreachableLoopback) {
      openTabBtn.href = buildLiveClientUrl(this.httpUrl);
      openTabBtn.target = "_blank";
      openTabBtn.rel = "noopener noreferrer";
      openTabBtn.onclick = (e) => {
        if (isEmbeddedInNativeApp()) {
          e.preventDefault();
          const href = openTabBtn.href;
          if (href) {
            const targetOrigin = window.location.origin && window.location.origin !== "null" ? window.location.origin : "*";
            window.parent.postMessage({ type: "dmrun:open-external-url", url: href }, targetOrigin);
          }
        }
      };
    } else {
      openTabBtn.setAttribute("aria-disabled", "true");
      if (unreachableLoopback) {
        openTabBtn.title = liveText(
          "当前实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）",
          "Target is bound to loopback without a public_url (configure public_url in Operator)",
        );
      }
    }

    const vvFocusBtn = el("button", "wb-live-btn", tr("liveVvBtn"));
    vvFocusBtn.type = "button";
    vvFocusBtn.onclick = () => {
      this.cb.onRequestVvFocus();
      const sel = this.cb.getSelectedTile();
      if (sel) void this.inspectLiveTile(sel.x, sel.y, this.cb.getDoc().z);
    };

    const stopBtn = el(
      "button",
      "wb-live-btn danger",
      this.sessionMode === "attached" ? tr("liveDetach") : tr("liveStop"),
    );
    stopBtn.type = "button";
    stopBtn.disabled = this.busyAction;
    stopBtn.onclick = () => void this.stop();

    const instanceChip = this.instanceName
      ? el("span", "wb-live-dme-hint mono", this.instanceName)
      : null;

    const liveMapFiles = this.liveCurrentMap?.map_files?.filter((f) => Boolean(f && f.trim())) ?? [];
    const openLiveMapBtn = liveMapFiles.length > 0 && this.cb.onOpenWorkspaceMap
      ? (() => {
        const label = this.liveCurrentMap?.name || liveMapFiles[0].split("/").at(-1) || liveMapFiles[0];
        const b = el(
          "button",
          "wb-live-btn",
          liveText(`打开实机图: ${label}`, `Open Live Map: ${label}`),
        );
        b.type = "button";
        b.disabled = this.busyAction;
        b.title = liveText(
          `打开实机当前加载的源码地图：${liveMapFiles[0]}`,
          `Open the active live station source map: ${liveMapFiles[0]}`,
        );
        b.onclick = () => void this.openLiveServerMap();
        return b;
      })()
      : null;

    const zSummaryChip = this.liveMaxZ > 1
      ? el(
        "span",
        "wb-live-dme-hint mono",
        liveText(`${this.liveMaxZ} 层 Z`, `${this.liveMaxZ} Z-lvls`),
      )
      : null;

    const mainRow = el(
      "div",
      "wb-live-bar-row",
      statusPill,
      instanceChip,
      zSummaryChip,
      openLiveMapBtn,
      el("div", "wb-live-grp", pushBtn, captureBtn),
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", splitBtn, openTabBtn, nativeBtn, vvFocusBtn),
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", playPauseBtn, step1Btn, step10Btn),
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", ckInp, saveCkBtn, snapSel, rewindBtn),
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", actorToolsBtn, stopBtn),
    );

    if (!this.actorToolsOpen) {
      this.barEl.replaceChildren(mainRow);
      return;
    }

    // Secondary explicit-target Actor Tools drawer
    const clientSel = el("select", "wb-live-snap-sel wb-live-client-sel mono");
    clientSel.add(
      new Option(
        this.liveClients.length === 0
          ? liveText("暂无在线客户端", "No connected clients")
          : liveText("— 请选择目标玩家 —", "— Select target player —"),
        "",
      ),
    );
    for (const c of this.liveClients) {
      const locText = typeof c.x === "number" && typeof c.y === "number" && typeof c.z === "number"
        ? ` (${c.x},${c.y},Z${c.z})`
        : "";
      const roleText = c.mob_name ? ` · ${c.mob_name}` : "";
      clientSel.add(new Option(`${c.key || c.ckey}${roleText}${locText}`, c.ckey));
    }
    clientSel.value = this.selectedClientCkey;
    clientSel.onchange = () => {
      this.selectedClientCkey = clientSel.value;
      this.renderBar(true);
      this.renderVvPanel();
    };

    const refreshClientsBtn = el("button", "wb-live-btn", "↻");
    refreshClientsBtn.type = "button";
    refreshClientsBtn.title = liveText("刷新在线玩家列表", "Refresh connected clients");
    refreshClientsBtn.onclick = () => void this.refreshLiveClients(true);

    const selectedInfo = this.getSelectedClientInfo();
    const canActOnTarget = !this.busyAction && Boolean(this.httpUrl) &&
      (Boolean(this.selectedClientCkey) || (this.sessionMode === "managed" && this.liveClients.length <= 1));

    const locateBtn = el("button", "wb-live-btn", liveText("定位到地图", "Locate on Map"));
    locateBtn.type = "button";
    locateBtn.disabled = !selectedInfo;
    locateBtn.title = selectedInfo
      ? liveText(`将 2D 地图视角跳转到 ${selectedInfo.key || selectedInfo.ckey} 当前位置（只读）`, `Pan map editor to ${selectedInfo.key || selectedInfo.ckey} (read-only)`)
      : liveText("先选择一名在线玩家", "Select an online player first");
    locateBtn.onclick = () => this.locateSelectedClientOnMap();

    const teleportBtn = el("button", "wb-live-btn wb-live-ctrl-tp", liveText("传送目标至此格", "Teleport Here"));
    teleportBtn.type = "button";
    teleportBtn.disabled = !canActOnTarget;
    teleportBtn.onclick = () => void this.teleportToSelectedTile();

    const controlGhostBtn = el("button", "wb-live-btn wb-live-ctrl-ghost", liveText("切为自由视角", "Free Ghost"));
    controlGhostBtn.type = "button";
    controlGhostBtn.disabled = !canActOnTarget;
    controlGhostBtn.onclick = () => void this.controlGhostAtTarget();

    const controlHumanBtn = el("button", "wb-live-btn wb-live-ctrl-human", liveText("生成并操控角色", "Spawn Human"));
    controlHumanBtn.type = "button";
    controlHumanBtn.disabled = !canActOnTarget;
    controlHumanBtn.onclick = () => void this.controlHumanAtTarget();

    const updateCtrlTitles = () => {
      const tc = this.resolveControlTargetCoords();
      const mapped = this.resolveLiveTileCoords(tc.x, tc.y, tc.z);
      const who = selectedInfo ? (selectedInfo.key || selectedInfo.ckey) : liveText("当前目标玩家", "selected player");
      const pickFirst = liveText("请先在左侧选择目标玩家", "Select a target player on the left first");
      teleportBtn.title = canActOnTarget
        ? liveText(`将 ${who} 传送到 (${mapped.x}, ${mapped.y}, Z${mapped.z})`, `Teleport ${who} to (${mapped.x}, ${mapped.y}, Z${mapped.z})`)
        : pickFirst;
      controlGhostBtn.title = canActOnTarget
        ? liveText(`将 ${who} 切换为自由观察者视角 @ (${mapped.x}, ${mapped.y}, Z${mapped.z})`, `Switch ${who} to Free Ghost camera @ (${mapped.x}, ${mapped.y}, Z${mapped.z})`)
        : pickFirst;
      controlHumanBtn.title = canActOnTarget
        ? liveText(`在 (${mapped.x}, ${mapped.y}, Z${mapped.z}) 为 ${who} 生成可操控角色（将脱离其原身体）`, `Spawn & control a new human for ${who} at (${mapped.x}, ${mapped.y}, Z${mapped.z})`)
        : pickFirst;
    };
    updateCtrlTitles();
    controlHumanBtn.onmouseenter = controlGhostBtn.onmouseenter = teleportBtn.onmouseenter = updateCtrlTitles;

    const actorRow = el(
      "div",
      "wb-live-bar-row wb-live-actor-row",
      el("span", "wb-live-lbl", liveText("目标玩家:", "Target:")),
      clientSel,
      refreshClientsBtn,
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", locateBtn, teleportBtn, controlGhostBtn, controlHumanBtn),
      !selectedInfo && this.liveClients.length > 0
        ? el(
          "span",
          "wb-live-dme-hint",
          liveText("需显式选择目标玩家才可执行角色操作", "Select a target player before running actor actions"),
        )
        : null,
    );

    this.barEl.replaceChildren(mainRow, actorRow);
  }

  refreshLocale(): void {
    this.renderBar(true);
    this.renderVvPanel();
  }

  private renderVvPanel(): void {
    if (this.phase !== "ready") {
      const openBtn = el("button", "wb-mini-btn primary", tr("liveOpenControls"));
      openBtn.type = "button";
      openBtn.onclick = () => this.openBar();

      this.vvHeadEl.replaceChildren(
        el("div", "wb-insp-head-top", el("strong", "", tr("liveVvTitle"))),
        muted(tr("liveVvInactiveHint")),
      );
      this.vvAtomsEl.replaceChildren(openBtn);
      this.vvVarsEl.replaceChildren();
      return;
    }

    const tile = this.vvTile ?? (this.cb.getSelectedTile() ? { ...this.cb.getSelectedTile()!, z: this.cb.getDoc().z } : null);
    const refreshBtn = el("button", "wb-mini-btn", "↻");
    refreshBtn.type = "button";
    refreshBtn.title = tr("liveVvRefresh");
    refreshBtn.disabled = !tile || this.vvTileLoading;
    refreshBtn.onclick = () => {
      if (tile) void this.inspectLiveTile(tile.x, tile.y, tile.z);
    };

    const spawnBtn = el("button", "wb-mini-btn primary-ghost", "+ " + tr("liveVvSpawnBrush"));
    spawnBtn.type = "button";
    spawnBtn.title = this.cb.getActiveBrush().path;
    spawnBtn.disabled = !tile;
    spawnBtn.onclick = () => void this.spawnActiveBrushLive();

    const liveTile = tile ? this.resolveLiveTileCoords(tile.x, tile.y, tile.z) : null;
    this.vvHeadEl.replaceChildren(
      el(
        "div",
        "wb-insp-head-top",
        el("strong", "", tr("liveVvTitle")),
        tile && liveTile
          ? mono(
            liveTile.x !== tile.x || liveTile.y !== tile.y
              ? `(${liveTile.x}, ${liveTile.y}, Z${liveTile.z})`
              : liveTile.z !== tile.z
              ? `(${tile.x}, ${tile.y}, Z${tile.z}→${liveTile.z})`
              : `(${tile.x}, ${tile.y}, Z${tile.z})`,
          )
          : muted(tr("selectTileHint")),
      ),
      el("div", "wb-insp-head-meta", refreshBtn, spawnBtn),
    );

    // Live Tile Atoms Section
    const atomsList = el("div", "wb-stack-list wb-vv-atom-list");
    if (this.vvTileLoading) {
      atomsList.append(muted(tr("loading")));
    } else if (this.vvError) {
      atomsList.append(el("div", "wb-vv-err", this.vvError));
    } else if (!tile) {
      atomsList.append(muted(tr("liveVvClickTileHint")));
    } else if (this.vvAtoms.length === 0) {
      atomsList.append(muted(tr("liveVvEmptyTile")));
    } else {
      for (const atom of this.vvAtoms) {
        const idStr = String(atom.id);
        const path = atom.path || atom.type || "/datum";
        const kind = atom.kind || inferAtomKind(path);
        const selected = idStr === this.vvSelectedId;
        const canDelete = kind !== "turf" && kind !== "area";

        const delBtn = canDelete ? el("button", "wb-icon-mini danger", "×") : null;
        if (delBtn) {
          delBtn.type = "button";
          delBtn.title = tr("liveVvDeleteTip");
          delBtn.onclick = (e) => {
            e.stopPropagation();
            void this.deleteLiveAtom(atom.id);
          };
        }

        const item = el(
          "div",
          "wb-stack-item wb-vv-atom" + (selected ? " is-selected" : ""),
          el("span", "wb-vv-id mono", `#${idStr}`),
          el(
            "div",
            "wb-stack-info",
            el("div", "wb-stack-name", atom.name || path.split("/").at(-1) || path),
            el("div", "wb-stack-path mono", path),
          ),
          delBtn,
        );
        item.onclick = () => void this.inspectLiveObj(idStr);
        atomsList.append(item);
      }
    }

    this.vvAtomsEl.replaceChildren(
      el("div", "wb-section-bar", el("h3", "", `${tr("liveVvAtoms")} (${this.vvAtoms.length})`)),
      atomsList,
    );

    // Live Object Vars Section
    if (!this.vvSelectedId) {
      this.vvVarsEl.replaceChildren(muted(tr("liveVvPickAtomHint")));
      return;
    }

    const obj = this.vvSelectedObj;
    const filterInp = input(this.vvVarFilter, "search");
    filterInp.className = "wb-var-filter";
    filterInp.placeholder = tr("filterVars");
    filterInp.oninput = () => {
      this.vvVarFilter = filterInp.value;
      this.renderVvVarRows(rowsWrap);
    };

    const objRefreshBtn = el("button", "wb-icon-mini", "↻");
    objRefreshBtn.type = "button";
    objRefreshBtn.title = tr("liveVvRefresh");
    objRefreshBtn.onclick = () => {
      if (this.vvSelectedId) void this.inspectLiveObj(this.vvSelectedId);
    };

    const rowsWrap = el("div", "wb-var-rows");
    if (this.vvObjLoading && !obj) {
      rowsWrap.append(muted(tr("loading")));
    } else {
      this.renderVvVarRows(rowsWrap);
    }

    // Inline set-any-var form
    const newVarKey = input("", "text");
    newVarKey.className = "mono";
    newVarKey.placeholder = tr("varKey");
    const newVarVal = input("", "text");
    newVarVal.className = "mono";
    newVarVal.placeholder = tr("varValue");
    const applyNewBtn = el("button", "wb-mini-btn primary", "✓");
    applyNewBtn.type = "button";
    applyNewBtn.title = tr("liveVvSetVar");
    const submitNewVar = () => {
      if (!this.vvSelectedId) return;
      const k = newVarKey.value.trim();
      if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(k)) {
        toast(tr("invalidVarName"), true);
        return;
      }
      void this.setLiveVar(this.vvSelectedId, k, newVarVal.value.trim() || "null");
      newVarKey.value = "";
      newVarVal.value = "";
    };
    applyNewBtn.onclick = submitNewVar;
    newVarVal.onkeydown = (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        submitNewVar();
      }
    };

    const vvVarChildren: Node[] = [
      el(
        "div",
        "wb-section-bar",
        el("h3", "", `${tr("liveVvVars")} #${this.vvSelectedId}`),
        objRefreshBtn,
      ),
    ];
    if (obj?.path) vvVarChildren.push(el("div", "wb-var-target mono", obj.path));
    if (obj && (obj.path.startsWith("/mob") || obj.kind === "mob")) {
      const targetInfo = this.getSelectedClientInfo();
      const possessLabel = targetInfo
        ? liveText(`附身控制（${targetInfo.key || targetInfo.ckey}）`, `Possess (${targetInfo.key || targetInfo.ckey})`)
        : liveText("附身控制（需先选目标玩家）", "Possess (select target first)");
      const possessBtn = el(
        "button",
        "wb-live-btn wb-live-possess-btn",
        possessLabel,
      );
      possessBtn.type = "button";
      possessBtn.title = targetInfo
        ? liveText(
          `将 ${targetInfo.key || targetInfo.ckey} 切换到此生物 #${obj.id} (${obj.path})`,
          `Switch ${targetInfo.key || targetInfo.ckey} to possess #${obj.id} (${obj.path})`,
        )
        : liveText(
          `点击前请先在「角色工具」中选择目标玩家，避免影响其他在线玩家`,
          `Choose a target player in Actor Tools first so other online players are not affected`,
        );
      possessBtn.disabled = this.busyAction || !Number.isFinite(Number(obj.id));
      possessBtn.onclick = () => void this.possessLiveMob(obj.id);
      vvVarChildren.push(el("div", "wb-live-vv-actions", possessBtn));
    }
    vvVarChildren.push(
      filterInp,
      rowsWrap,
      el("div", "wb-var-add-row", newVarKey, newVarVal, applyNewBtn),
    );
    this.vvVarsEl.replaceChildren(...vvVarChildren);
  }

  private renderVvVarRows(container: HTMLElement): void {
    const obj = this.vvSelectedObj;
    if (!obj) {
      container.replaceChildren(muted(tr("loading")));
      return;
    }

    const q = this.vvVarFilter.trim().toLowerCase();
    const filtered = q
      ? obj.vars.filter(
        (v) => v.name.toLowerCase().includes(q) || v.value.toLowerCase().includes(q),
      )
      : obj.vars;

    const ownVars = filtered.filter((v) => v.isOwn);
    const defVars = filtered.filter((v) => !v.isOwn);
    const frag = document.createDocumentFragment();

    const appendVarRow = (entry: LiveVvVarEntry) => {
      const valInp = input(entry.value, "text");
      valInp.className = "mono wb-vv-val-inp";

      const setBtn = el("button", "wb-icon-mini", "✓");
      setBtn.type = "button";
      setBtn.title = tr("liveVvSetVar");
      const commit = () => {
        if (!this.vvSelectedId) return;
        const nextVal = valInp.value.trim();
        if (nextVal !== entry.value) {
          void this.setLiveVar(this.vvSelectedId, entry.name, nextVal || "null");
        }
      };
      setBtn.onclick = commit;
      valInp.onkeydown = (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          commit();
        }
      };

      const rowEl = el(
        "div",
        "wb-var-row" + (entry.isOwn ? " is-edited" : ""),
        el(
          "div",
          "wb-var-head",
          el("span", "wb-var-name mono", entry.name),
          entry.defaultValue !== undefined && entry.isOwn
            ? el("span", "wb-var-def mono", `= ${entry.defaultValue}`)
            : null,
        ),
        el("div", "wb-var-ctrl wb-vv-var-ctrl", valInp, setBtn),
      );
      frag.append(rowEl);
    };

    if (ownVars.length > 0) {
      frag.append(el("div", "wb-var-group-title", `${tr("liveVvOwnVars")} (${ownVars.length})`));
      for (const v of ownVars) appendVarRow(v);
    }

    if (defVars.length > 0) {
      frag.append(el("div", "wb-var-group-title", `${tr("liveVvDefaultVars")} (${defVars.length})`));
      const cap = q ? 120 : 60;
      for (const v of defVars.slice(0, cap)) appendVarRow(v);
      if (defVars.length > cap) {
        frag.append(muted(tr("moreVarsHint").replace("{n}", String(defVars.length - cap))));
      }
    }

    if (filtered.length === 0) {
      frag.append(muted(tr("noMatchingVars")));
    }

    container.replaceChildren(frag);
  }

  private wireSplitResizer(): void {
    let dragging = false;
    let startX = 0;
    let startW = 0;

    this.splitResizerEl.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      dragging = true;
      startX = e.clientX;
      startW = this.splitPaneEl.getBoundingClientRect().width || 420;
      this.splitResizerEl.setPointerCapture(e.pointerId);
      this.splitResizerEl.classList.add("is-dragging");
      // Prevent iframe from stealing mouse events while dragging resizer
      this.iframeEl.style.pointerEvents = "none";
    }, { signal: this.signal });

    this.splitResizerEl.addEventListener("pointermove", (e) => {
      if (!dragging) return;
      const hostEl = this.splitPaneEl.closest(".wb2") as HTMLElement | null;
      if (!hostEl) return;
      const delta = startX - e.clientX;
      const maxW = Math.max(320, Math.round(hostEl.getBoundingClientRect().width * 0.65));
      const next = Math.max(260, Math.min(maxW, Math.round(startW + delta)));
      hostEl.style.setProperty("--wb-live-w", `${next}px`);
    }, { signal: this.signal });

    const finish = () => {
      if (!dragging) return;
      dragging = false;
      this.splitResizerEl.classList.remove("is-dragging");
      this.iframeEl.style.pointerEvents = "";
    };
    this.splitResizerEl.addEventListener("pointerup", finish, { signal: this.signal });
    this.splitResizerEl.addEventListener("pointercancel", finish, { signal: this.signal });
  }
}
