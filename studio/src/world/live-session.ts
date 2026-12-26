import { api, toast } from "../tools-host";
import {
  isEmbeddedInNativeApp, isRemoteStudioOrigin, isUnreachableRemoteLoopback, type LiveAreaInfo, type LiveClientInfo,
  type LiveClientsResponse, type LiveControlResponse, type LiveCurrentMapInfo, type LiveSessionPhase, type LiveStatusResponse, type LiveVvAtomSummary,
  type LiveVvObject, type LiveZLevelInfo, normalizePrefab, parseLiveVvObjResponse, parseLiveVvTileResponse, resolveLiveClientDisplayUrl,
  type StudioLiveInstanceInfo,
} from "./live-api";
import type { LiveText, LiveValues } from "./live-copy";
import { LiveFrame } from "./live-frame";
import { type MapFile, type MapRelation, relationOf } from "./live-home";
import { levelsOf, type LiveSpace, toLiveTile, toLiveZ, toMapZ } from "./live-space";
import { clonePrefab, type MapDocument, type SaveTileEdit } from "./map-doc";
import type { PrefabDto, ProjectIndexV2 } from "./project-types";

const POLL_INTERVAL_MS = 1500;
const CLIENTS_INTERVAL_MS = 3000;
const START_REQUEST_TIMEOUT_MS = 25_000;
const STOP_REQUEST_TIMEOUT_MS = 10_000;
const CLIENT_CONNECT_WAIT_MS = 5_000;
const CLIENT_CONNECT_POLL_MS = 250;
export const MAX_CAPTURE_DIM = 64;

type Point = { x: number; y: number };
type Tile = Point & { z: number };
export type Area = Point & { width: number; height: number };

export interface LiveMappingCallbacks {
  getDoc: () => MapDocument;
  getIndex: () => ProjectIndexV2 | undefined;
  getActiveBrush: () => PrefabDto;
  getSelectedTile: () => Point | null;
  isSelectedTileExplicit?: () => boolean;
  getControlTargetTile?: () => Tile;
  getSelectionRect: () => Area | null;
  getViewportCaptureBounds: () => Area & { z: number };
  onDocMutated: () => void;
  onStateChanged: () => void;
  onRequestVvFocus: () => void;
  onJumpToTile?: (x: number, y: number, z: number) => void;
  onOpenWorkspaceMap?: (relPath: string) => Promise<void>;
  onAdoptVirtualDoc?: (doc: MapDocument) => Promise<void> | void;
  isWorkspaceReadonly?: () => boolean;
}

export type LiveQuestion =
  | { do: "pause" }
  | { do: "step"; ticks: number }
  | { do: "rewind"; name: string }
  | { do: "delete"; id: string }
  | { do: "end" }
  | { do: "replace" };
export type LivePart = "players" | "objects";

export interface LiveView {
  /** Objects are not asked for tiles of a map the game does not run */
  readonly onlyItsMap?: boolean;
  text(key: LiveText, values?: LiveValues): string;
  ask(question: LiveQuestion): Promise<boolean>;
  open(): void;
  /** Without `rebuild` a field that is being typed in stays */
  drawControls(rebuild?: boolean): void;
  drawBoot(): void;
  drawGame(): void;
  drawObjects(): void;
  drawPlayers(changed: boolean): void;
  askForPlayer(): void;
  ended(worked: boolean): void;
  begins?(): void;
  drawConnection?(): void;
  rewound?(checkpoint: string): void;
  pulled?(doc: MapDocument, rect: Area & { z: number }): void;
}

export class LiveSession {
  readonly frame: LiveFrame;
  view!: LiveView;

  phase: LiveSessionPhase = "idle";
  mode: "managed" | "attached" | "" = "";
  paused = true;
  /** The first answer after attaching does not say it */
  pauseKnown = false;
  tick = 0;
  url = "";
  error = "";
  logs: string[] = [];
  busy = false;
  stopping = false;
  gameOpen = false;

  instanceId = "";
  instanceName = "";
  instances: StudioLiveInstanceInfo[] = [];
  wantedInstance = "";
  address = "http://127.0.0.1:8380";

  space: LiveSpace = { maxX: 255, maxY: 255, maxZ: 1, stationZ: [] };
  currentMap: LiveCurrentMapInfo | null = null;
  private levels: LiveZLevelInfo[] = [];

  snapshots: string[] = [];
  snapshot = "";
  nextSnapshot = 1;

  clients: LiveClientInfo[] = [];
  player = "";
  playersOpen = false;

  tile: Tile | null = null;
  atoms: LiveVvAtomSummary[] = [];
  objectId: string | null = null;
  object: LiveVvObject | null = null;
  tileLoading = false;
  objectLoading = false;
  tileError = "";

  /** Answers of the server that it does not know a request */
  readonly missing = new Set<LivePart>();
  /** Polls in a row that the Studio did not answer */
  missed = 0;
  sessionId = "";
  /** The map a test server was started with */
  private startedMap = "";
  private wasReady = false;
  private pulledMaps = new WeakSet<MapFile>();
  private following?: { wanted?: Tile };
  private tileSeq = 0;
  private inspectedDoc?: MapDocument;
  private inspectedRelation?: MapRelation;
  private inspectedLive?: Tile;

  private asked = false;
  private pendingInstance = "";
  private clientsInFlight = false;
  private clientsAskedAt = 0;
  private pollTimer = 0;
  private pollInFlight = false;
  private bootTimer = 0;
  private bootStartedAt = 0;
  private elapsed = 0;
  private startAbort: AbortController | null = null;
  private operation = 0;

  constructor(readonly cb: LiveMappingCallbacks, readonly signal: AbortSignal) {
    this.frame = new LiveFrame(signal, (key, values) => this.view.text(key, values));
    signal.addEventListener("abort", () => {
      this.stopPolling();
      this.stopBootTimer();
      this.startAbort?.abort();
      this.startAbort = null;
    }, { once: true });
    window.addEventListener("beforeunload", (e) => {
      if (!this.attached || !this.paused) return;
      e.preventDefault();
      e.returnValue = this.view.text("leavePaused");
    }, { signal });
    window.addEventListener("dmrun-studio-attach-instance", (e) => {
      const { instanceId } = (e as CustomEvent<{ instanceId?: string }>).detail ?? {};
      if (typeof instanceId === "string" && instanceId.trim()) this.requestInstance(instanceId.trim());
    }, { signal });
    const wanted = document.documentElement.dataset.pendingLiveInstance?.trim() || instanceFromAddress();
    if (wanted) {
      delete document.documentElement.dataset.pendingLiveInstance;
      queueMicrotask(() => {
        if (!signal.aborted) this.requestInstance(wanted);
      });
    }
  }

  get active(): boolean {
    return this.phase === "booting" || this.phase === "ready";
  }

  get ready(): boolean {
    return this.phase === "ready";
  }

  /** It answered before and does not any more */
  get lost(): boolean {
    return this.phase === "booting" && this.wasReady;
  }

  get attached(): boolean {
    return this.phase === "ready" && this.mode === "attached";
  }

  get gameShown(): boolean {
    return this.gameOpen && this.phase === "ready" && Boolean(this.url);
  }

  get mapFiles(): string[] {
    return this.currentMap?.map_files?.filter((file) => Boolean(file?.trim())) ?? [];
  }

  relation(doc: MapFile = this.cb.getDoc()): MapRelation {
    const files = this.mapFiles;
    return relationOf(files.length || !this.startedMap ? files : [this.startedMap], doc, this.pulledMaps.has(doc));
  }

  adopted(doc: MapFile): void {
    this.pulledMaps.add(doc);
  }

  /** The player of the game view, when that one joined by itself */
  get ownPlayer(): LiveClientInfo | undefined {
    if (!this.gameShown || !this.frame.joinsAs) return;
    const name = this.frame.joinsAs.toLowerCase();
    return this.clients.find(({ ckey }) => ckey === name);
  }

  get zLevels(): LiveZLevelInfo[] {
    return levelsOf(this.space, this.levels, (z) => this.view.text("station", { z }));
  }

  get bootSeconds(): number {
    const ms = this.bootStartedAt > 0 ? Math.max(this.elapsed, Date.now() - this.bootStartedAt) : this.elapsed;
    return Math.max(0, Math.floor(ms / 1000));
  }

  get selectedClient(): LiveClientInfo | null {
    return this.clients.find(({ ckey }) => ckey === this.player) ?? null;
  }

  get canControl(): boolean {
    return !this.busy && Boolean(this.url) && (Boolean(this.player) || (this.mode === "managed" && this.clients.length <= 1));
  }

  /** Asks for a session that is already there, once or as long as there is none */
  look(): void {
    if ((this.asked && this.phase !== "idle") || api.demo) return;
    this.asked = true;
    void this.fetchStatus(true);
  }

  requestInstance(id: string): void {
    const target = id.trim();
    if (!target || this.signal.aborted) return;
    if (document.documentElement.dataset.pendingLiveInstance === target) delete document.documentElement.dataset.pendingLiveInstance;
    this.wantedInstance = target;
    this.view.open();
    if (api.demo) return;
    if (this.phase === "ready" && this.instanceId === target) {
      this.pendingInstance = "";
      return;
    }
    if (!this.asked) {
      this.pendingInstance = target;
      this.asked = true;
      void this.fetchStatus(true);
      return;
    }
    if (this.pollInFlight) {
      this.pendingInstance = target;
      return;
    }
    this.pendingInstance = "";
    void this.attachInstance(target);
  }

  startManaged(): Promise<void> {
    const doc = this.cb.getDoc(), dme = this.cb.getIndex()?.dme;
    return this.begin(
      { ...(dme ? { dme } : {}), ...(doc.path ? { map_path: doc.path } : {}), start_paused: true },
      { state: "booting" }, "started", "startTimeout",
    );
  }

  async attachInstance(id?: string): Promise<void> {
    if (this.busy || this.stopping || this.refusesDemo()) return;
    const target = (id ?? this.wantedInstance ?? this.instances[0]?.id ?? "").trim();
    if (!target) return toast(this.view.text("addressMissing"), true);
    await this.begin({ instance_id: target }, { state: "ready" }, "attached", "attachTimeout");
  }

  async attachAddress(address: string, token: string): Promise<void> {
    if (this.busy || this.stopping || this.refusesDemo()) return;
    const target = address.trim(), secret = token.trim();
    if (!target) return toast(this.view.text("addressMissing"), true);
    await this.begin(
      { target_url: target, ...(secret ? { admin_token: secret } : {}) },
      { state: "ready", http_url: target }, "attached", "attachTimeout",
    );
  }

  private refusesDemo(): boolean {
    if (api.demo) toast(this.view.text("demo"), true);
    return Boolean(api.demo);
  }

  private async begin(
    body: Record<string, unknown>, assumed: LiveStatusResponse, done: "started" | "attached", timeout: "startTimeout" | "attachTimeout",
  ): Promise<void> {
    if (this.busy || this.stopping || this.refusesDemo()) return;
    if (this.active && !(await this.view.ask({ do: "replace" }))) return;
    if (this.busy || this.stopping || this.signal.aborted) return;
    const operation = ++this.operation;
    this.forget();
    const timed = this.timedSignal(START_REQUEST_TIMEOUT_MS);
    this.startAbort = timed.controller;
    this.busy = true;
    this.error = "";
    this.logs = [];
    this.bootStartedAt = Date.now();
    this.elapsed = 0;
    this.phase = "booting";
    this.view.begins?.();
    this.startBootTimer();
    this.view.drawControls();
    this.cb.onStateChanged();
    try {
      const resp = await api.request<LiveStatusResponse>("atelier/live/start", { method: "POST", body, signal: timed.controller.signal });
      if (this.signal.aborted || operation !== this.operation) return;
      this.applyStatus(resp ?? assumed);
      if (this.active) {
        this.startPolling();
        toast(this.view.text(done));
      }
    } catch (err) {
      if (this.signal.aborted || operation !== this.operation) return;
      this.phase = "error";
      this.error = timed.isTimedOut()
        ? this.view.text(timeout, { n: Math.round(START_REQUEST_TIMEOUT_MS / 1000) })
        : (err as Error).message || this.view.text("startFailed");
      this.stopPolling();
      this.stopBootTimer();
      toast(this.error, true);
    } finally {
      timed.cleanup();
      if (this.startAbort === timed.controller) this.startAbort = null;
      if (operation === this.operation) {
        this.busy = false;
        this.view.drawControls();
        this.view.drawObjects();
        this.cb.onStateChanged();
      }
    }
  }

  dismissError(): void {
    this.phase = "idle";
    this.error = "";
    this.view.drawControls();
    this.cb.onStateChanged();
  }

  async stop(): Promise<void> {
    if (this.stopping || !(await this.view.ask({ do: "end" })) || this.stopping) return;
    this.operation++;
    this.stopping = true;
    this.stopPolling();
    this.stopBootTimer();
    this.startAbort?.abort();
    this.startAbort = null;
    this.busy = true;
    this.view.drawControls();
    const timed = this.timedSignal(STOP_REQUEST_TIMEOUT_MS), { signal } = timed.controller;
    let worked = false;
    try {
      if (!api.demo) {
        if (this.attached && this.paused) {
          try {
            await api.request("atelier/live/resume", { method: "POST", body: {}, signal });
            this.paused = false;
            toast(this.view.text("resumedBeforeDetach"));
          } catch {
            // Detaching goes on when the server does not answer
          }
        }
        await api.request("atelier/live/stop", { method: "POST", body: {}, signal });
      }
      worked = true;
    } catch (err) {
      if (!timed.isTimedOut()) this.fail(err);
    } finally {
      timed.cleanup();
      this.stopping = this.busy = false;
      this.reset();
      this.view.drawControls();
      this.view.drawObjects();
      this.cb.onStateChanged();
      this.view.ended(worked);
    }
  }

  private reset(): void {
    this.phase = "idle";
    this.paused = true;
    this.tick = 0;
    this.bootStartedAt = 0;
    this.elapsed = 0;
    this.url = "";
    this.frame.clear();
    this.logs = [];
    this.space.stationZ = [];
    this.currentMap = null;
    this.levels = [];
    this.error = "";
    this.closeGame();
    this.forgetTile();
    this.forget();
  }

  private forgetTile(): void {
    this.atoms = [];
    this.objectId = null;
    this.object = null;
  }

  private forget(): void {
    this.wasReady = this.pauseKnown = false;
    this.startedMap = "";
    this.missed = 0;
    this.missing.clear();
    this.pulledMaps = new WeakSet();
    this.tileSeq++;
    this.inspectedDoc = this.inspectedRelation = this.inspectedLive = undefined;
  }

  showGame(open: boolean): void {
    this.gameOpen = open && this.phase === "ready" && Boolean(this.url);
    this.view.drawGame();
    if (this.gameOpen) this.frame.show(this.url);
    this.view.drawControls();
    this.cb.onStateChanged();
  }

  private closeGame(): void {
    if (!this.gameOpen) return;
    this.gameOpen = false;
    this.view.drawGame();
  }

  async fetchStatus(silent = false): Promise<void> {
    if (this.pollInFlight || this.signal.aborted || api.demo) return;
    const operation = this.operation;
    this.pollInFlight = true;
    try {
      const resp = await api.request<LiveStatusResponse>("atelier/live/status", { signal: this.signal });
      if (this.signal.aborted || operation !== this.operation) return;
      this.missed = 0;
      this.applyStatus(resp ?? {});
    } catch (err) {
      if (this.signal.aborted || operation !== this.operation) return;
      this.missed++;
      this.view.drawConnection?.();
      if (silent) return;
      const { status } = err as { status?: number };
      if (status === 404 || status === 501) this.stopPolling();
    } finally {
      this.pollInFlight = false;
    }
  }

  private applyStatus(resp: LiveStatusResponse): void {
    const state = (resp.state ?? resp.status ?? "").toLowerCase();
    const before = { phase: this.phase, key: this.drawnKey(), relation: this.relation() };
    const gone = state === "idle" || resp.active === false;

    if (Array.isArray(resp.studio_instances)) this.takeInstances(resp.studio_instances);
    if (resp.mode === "attached" || resp.mode === "managed") this.mode = resp.mode;
    else if (gone) this.mode = "";
    if (typeof resp.instance_id === "string") this.instanceId = resp.instance_id;
    else if (gone) this.instanceId = "";
    if (typeof resp.instance_name === "string") this.instanceName = resp.instance_name;
    else if (gone) this.instanceName = "";
    if (typeof resp.session_id === "string") this.sessionId = resp.session_id;
    if (typeof resp.map_path === "string" && resp.mode === "managed") this.startedMap = resp.map_path;
    const logs = resp.boot_logs ?? resp.logs;
    if (Array.isArray(logs)) this.logs = logs.slice(-200);

    if (state === "exited") {
      const { exit_code: code } = resp;
      this.end("error", resp.error || (code !== undefined && code !== null ? this.view.text("exited", { code }) : this.view.text("startFailed")));
    } else if (state === "error" || state === "failed" || resp.error) {
      this.end("error", resp.error || this.view.text("startFailed"));
    } else if (state === "starting" || state === "booting" || state === "compiling") {
      this.phase = "booting";
      this.error = "";
      if (typeof resp.elapsed_ms === "number" && Number.isFinite(resp.elapsed_ms) && resp.elapsed_ms >= 0) {
        this.elapsed = resp.elapsed_ms;
        this.bootStartedAt = Date.now() - resp.elapsed_ms;
      } else if (!this.bootStartedAt) {
        this.bootStartedAt = Date.now();
      }
      this.startPolling();
      this.startBootTimer();
    } else if (state === "ready" || state === "paused" || state === "running" || resp.active === true) {
      this.phase = "ready";
      this.wasReady = true;
      this.error = "";
      this.stopBootTimer();
      this.bootStartedAt = 0;
      this.elapsed = 0;
      this.startPolling();
    } else {
      this.end("idle", "");
    }

    if (typeof resp.paused === "boolean") this.paused = resp.paused;
    else if (state === "paused") this.paused = true;
    else if (state === "running" || resp.running === true) this.paused = false;
    if (typeof resp.paused === "boolean" || state === "paused" || state === "running") this.pauseKnown = true;
    this.takeTick(resp);

    const instance = this.instances.find(({ id, base_url }) =>
      (this.instanceId && id === this.instanceId) || (resp.http_url && base_url && bare(base_url) === bare(resp.http_url))
    );
    const url = resolveLiveClientDisplayUrl(resp, instance);
    if (url) {
      this.url = url;
    } else if (this.phase === "idle") {
      this.url = "";
      this.frame.clear();
    }

    const snapshots = resp.snapshots ?? resp.checkpoints;
    if (Array.isArray(snapshots)) {
      this.snapshots = snapshots;
      if (snapshots.length > 0 && !snapshots.includes(this.snapshot)) this.snapshot = snapshots[snapshots.length - 1];
    }
    this.takeWorld(resp);
    if (this.gameOpen && this.phase === "ready" && this.url) this.frame.show(this.url);
    if (this.phase === "idle" || this.phase === "error") {
      this.clients = [];
      this.player = "";
      this.playersOpen = false;
    }
    if (before.phase !== "ready" && this.phase === "ready") {
      const tile = this.cb.getSelectedTile();
      if (tile) void this.inspectTile(tile.x, tile.y);
      void this.refreshClients(true);
    } else if (this.phase === "ready" && before.relation !== this.relation()) {
      const tile = this.cb.getSelectedTile() ?? this.tile;
      if (tile) void this.inspectTile(tile.x, tile.y);
    }

    this.view.drawControls(before.phase !== this.phase || before.key !== this.drawnKey());
    if (before.phase !== this.phase || before.relation !== this.relation()) {
      this.view.drawObjects();
      if (before.phase !== this.phase) this.cb.onStateChanged();
    }
    this.attachPending();
  }

  private drawnKey(): string {
    return [
      this.url, this.currentMap?.name ?? "", this.relation(), this.levels.length, this.space.maxZ, ...this.instances.map(({ id, name }) => `${id}:${name}`),
    ].join("|");
  }

  private takeInstances(instances: StudioLiveInstanceInfo[]): void {
    this.instances = instances.filter((item) => Boolean(item?.id));
    if (!this.instances.length) return;
    if (!this.instances.some(({ id }) => id === this.wantedInstance)) this.wantedInstance = this.instances[0].id;
    if (this.address === "http://127.0.0.1:8380") this.address = this.instances[0].base_url || this.address;
  }

  private takeTick(resp: LiveStatusResponse): void {
    const tick = resp.tick ?? resp.ticks ?? resp.tick_count;
    if (typeof tick === "number" && Number.isFinite(tick)) this.tick = tick;
  }

  private takeWorld(resp: LiveStatusResponse): void {
    const { space } = this, idle = this.phase === "idle";
    if (Array.isArray(resp.station_z_levels)) space.stationZ = resp.station_z_levels.map(Number).filter((z) => Number.isFinite(z) && z >= 1);
    else if (idle) space.stationZ = [];
    space.maxX = size(resp.maxx ?? resp.world_maxx) ?? space.maxX;
    space.maxY = size(resp.maxy ?? resp.world_maxy) ?? space.maxY;
    space.maxZ = size(resp.maxz ?? resp.world_maxz) ?? space.maxZ;
    if (resp.current_map && typeof resp.current_map === "object") this.currentMap = resp.current_map;
    else if (idle) this.currentMap = null;
    if (Array.isArray(resp.z_levels) && resp.z_levels.length > 0) {
      this.levels = resp.z_levels.filter((level) => level && size(level.z)).map((level) => ({
        z: Math.floor(level.z),
        name: String(level.name || `Z${level.z}`),
        traits: Array.isArray(level.traits) ? level.traits.map(String) : [],
        is_station: Boolean(level.is_station),
      }));
    } else if (idle) {
      this.levels = [];
    }
  }

  private end(phase: "error" | "idle", error: string): void {
    this.phase = phase;
    this.wasReady = false;
    this.error = error;
    this.stopPolling();
    this.stopBootTimer();
    this.bootStartedAt = 0;
    this.elapsed = 0;
    this.closeGame();
  }

  private attachPending(): void {
    if (!this.pendingInstance || api.demo || this.signal.aborted) return;
    const target = this.pendingInstance;
    this.pendingInstance = "";
    if (this.phase === "ready" && this.instanceId === target) return;
    this.wantedInstance = target;
    void this.attachInstance(target);
  }

  private startPolling(): void {
    if (this.pollTimer || this.signal.aborted) return;
    this.pollTimer = window.setInterval(() => {
      if (this.signal.aborted || !this.active) return this.stopPolling();
      void this.fetchStatus(false);
      if (this.phase === "ready" && Date.now() - this.clientsAskedAt >= CLIENTS_INTERVAL_MS) void this.refreshClients(false);
    }, POLL_INTERVAL_MS);
  }

  private stopPolling(): void {
    clearInterval(this.pollTimer);
    this.pollTimer = 0;
  }

  private startBootTimer(): void {
    if (this.bootTimer || this.signal.aborted) return;
    this.bootTimer = window.setInterval(() => {
      if (this.signal.aborted || this.phase !== "booting") return this.stopBootTimer();
      this.view.drawBoot();
    }, 1000);
  }

  private stopBootTimer(): void {
    clearInterval(this.bootTimer);
    this.bootTimer = 0;
  }

  private timedSignal(timeout: number) {
    const controller = new AbortController();
    let timedOut = false;
    const onAbort = () => controller.abort();
    if (this.signal.aborted) controller.abort();
    else this.signal.addEventListener("abort", onAbort, { once: true });
    const timer = window.setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeout);
    return {
      controller,
      isTimedOut: () => timedOut,
      cleanup: () => {
        clearTimeout(timer);
        this.signal.removeEventListener("abort", onAbort);
      },
    };
  }

  async togglePause(): Promise<void> {
    const pause = !this.paused;
    if (pause && !(await this.mayPause({ do: "pause" }))) return;
    if (!(await this.post(pause ? "pause" : "resume"))) return;
    this.paused = pause;
    this.view.drawControls();
  }

  async step(ticks: number): Promise<void> {
    if (!(await this.mayPause({ do: "step", ticks })) || !(await this.post("step", { ticks }))) return;
    this.paused = true;
    await this.fetchStatus(true);
    this.inspectAgain();
  }

  private async mayPause(question: LiveQuestion): Promise<boolean> {
    return !this.attached || this.paused || this.view.ask(question);
  }

  async saveCheckpoint(wanted: string): Promise<boolean> {
    const name = wanted.trim() || `pre-test-${this.nextSnapshot++}`;
    if (!(await this.post("snapshot/save", { name }, this.view.text("checkpointSaved", { name })))) return false;
    if (!this.snapshots.includes(name)) this.snapshots = [...this.snapshots, name];
    this.snapshot = name;
    return true;
  }

  async rewind(name = this.snapshot || this.snapshots[this.snapshots.length - 1]): Promise<void> {
    if (!name) return toast(this.view.text("noCheckpoint"), true);
    if (!(await this.view.ask({ do: "rewind", name }))) return;
    if (!(await this.post("snapshot/restore", { name }, this.view.text("rewound", { name })))) return;
    this.paused = true;
    this.view.rewound?.(name);
    await this.fetchStatus(true);
    this.inspectAgain();
  }

  async push(): Promise<void> {
    const edits = this.editsToPush();
    if (edits.length === 0) return toast(this.view.text("nothingToPush"));
    await this.send(edits);
  }

  async send(edits: SaveTileEdit[], quiet = false): Promise<boolean> {
    const live = edits.map((edit) => ({
      ...edit,
      ...this.toLive(edit.x, edit.y, edit.z),
      ...(edit.repeat && {
        repeat: edit.repeat.map(([x, y, z]): [number, number, number] => {
          const at = this.toLive(x, y, z);
          return [at.x, at.y, at.z];
        }),
      }),
    }));
    const sent = await this.post("patch", { edits: live }, quiet ? undefined : this.view.text("pushed", { n: live.length }));
    if (sent) this.inspectAgain();
    return sent;
  }

  // Without changes the selection or the selected tile is sent
  private editsToPush(): SaveTileEdit[] {
    const doc = this.cb.getDoc(), edits = doc.buildDiffEdits(false);
    if (edits.length > 0) return edits;
    const tile = this.cb.getSelectedTile();
    const area = this.cb.getSelectionRect() ?? (tile && { ...tile, width: 1, height: 1 });
    if (!area) return [];
    for (let dy = 0; dy < Math.min(MAX_CAPTURE_DIM, area.height); dy++) {
      for (let dx = 0; dx < Math.min(MAX_CAPTURE_DIM, area.width); dx++) {
        const x = area.x + dx, y = area.y + dy, stack = doc.getStack(x, y);
        if (stack) edits.push({ x, y, z: doc.z, stack: stack.map(clonePrefab) });
      }
    }
    return edits;
  }

  private async post(endpoint: string, body: Record<string, unknown> = {}, success?: string): Promise<boolean> {
    if (this.busy || this.signal.aborted) return false;
    this.busy = true;
    this.view.drawControls();
    try {
      const resp = await api.request<LiveStatusResponse>("atelier/live/" + endpoint, { method: "POST", body, signal: this.signal });
      if (this.signal.aborted) return false;
      if (resp && typeof resp === "object") {
        if (typeof resp.paused === "boolean") this.paused = resp.paused;
        this.takeTick(resp);
        if (Array.isArray(resp.snapshots)) this.snapshots = resp.snapshots;
      }
      if (success) toast(success);
      return true;
    } catch (err) {
      this.fail(err);
      return false;
    } finally {
      this.busy = false;
      this.view.drawControls();
    }
  }

  async openServerMap(): Promise<void> {
    const [file] = this.mapFiles;
    if (!file || !this.cb.onOpenWorkspaceMap) return toast(this.view.text("noMapReported"), true);
    try {
      await this.cb.onOpenWorkspaceMap(file);
    } catch (err) {
      this.fail(err);
    }
  }

  async areas(z: number): Promise<LiveAreaInfo[]> {
    const resp = await api.request<{ areas?: LiveAreaInfo[] }>("atelier/live/areas", { query: { z }, signal: this.signal });
    return Array.isArray(resp?.areas) ? resp.areas : [];
  }

  async capture(opts: Area & {
    z: number;
    stripRuntimeNoise: boolean;
    onProgress: (done: number, total: number) => void;
    signal: AbortSignal;
  }): Promise<{ tiles: (PrefabDto[] | null)[]; captured: number }> {
    const maxX = Math.max(1, this.space.maxX), maxY = Math.max(1, this.space.maxY);
    const x0 = Math.max(1, Math.min(maxX, Math.round(opts.x)));
    const y0 = Math.max(1, Math.min(maxY, Math.round(opts.y)));
    const w = Math.max(1, Math.min(maxX - x0 + 1, Math.round(opts.width)));
    const h = Math.max(1, Math.min(maxY - y0 + 1, Math.round(opts.height)));
    const tiles = new Array<PrefabDto[] | null>(w * h).fill(null);
    const parts: Area[] = [];
    for (let dy = 0; dy < h; dy += MAX_CAPTURE_DIM) {
      for (let dx = 0; dx < w; dx += MAX_CAPTURE_DIM) {
        parts.push({ x: x0 + dx, y: y0 + dy, width: Math.min(MAX_CAPTURE_DIM, w - dx), height: Math.min(MAX_CAPTURE_DIM, h - dy) });
      }
    }
    let captured = 0;
    for (const [i, part] of parts.entries()) {
      if (this.signal.aborted || opts.signal.aborted) throw new Error(this.view.text("cancel"));
      opts.onProgress(i, parts.length);
      const resp = await api.request<Record<string, unknown>>("atelier/live/capture", {
        method: "POST",
        body: { x: part.x, y: part.y, z: opts.z, width: part.width, height: part.height, ...(opts.stripRuntimeNoise && { strip_runtime_noise: true }) },
        signal: opts.signal,
      });
      const found = Array.isArray(resp?.tiles) ? resp.tiles : Array.isArray(resp?.edits) ? resp.edits : [];
      for (const item of found) {
        if (!item || Array.isArray(item) || typeof item !== "object" || !("stack" in item)) continue;
        const { x, y, stack: raw } = item as Record<string, unknown>;
        const lx = Math.round(Number(x)) - x0, ly = Math.round(Number(y)) - y0;
        if (!(lx >= 0 && lx < w && ly >= 0 && ly < h)) continue;
        const stack = (Array.isArray(raw) ? raw : []).map(normalizePrefab).filter((prefab): prefab is PrefabDto => prefab !== null);
        if (!stack.length) continue;
        tiles[ly * w + lx] = stack;
        captured++;
      }
      opts.onProgress(i + 1, parts.length);
    }
    return { tiles, captured };
  }

  toLive(x: number, y: number, z: number): Tile {
    return toLiveTile(this.space, this.cb.getDoc(), x, y, z);
  }

  toLiveZ(z: number): number {
    return toLiveZ(this.space, this.cb.getDoc(), z);
  }

  toMapZ(liveZ: number, fallback: number): number {
    return toMapZ(this.space, this.cb.getDoc(), liveZ, fallback);
  }

  async refreshClients(force = false): Promise<void> {
    if (this.phase !== "ready" || api.demo || this.signal.aborted || (this.clientsInFlight && !force)) return;
    this.clientsInFlight = true;
    this.clientsAskedAt = Date.now();
    try {
      const resp = await api.request<LiveClientsResponse>("atelier/live/clients", { signal: this.signal });
      if (this.signal.aborted || this.phase !== "ready") return;
      const before = clientsKey(this.clients);
      this.clients = Array.isArray(resp?.clients) ? resp.clients : [];
      // Only the single player of a test server is chosen without asking
      if (!this.selectedClient) this.player = this.mode === "managed" && this.clients.length === 1 ? this.clients[0].ckey : "";
      this.view.drawPlayers(before !== clientsKey(this.clients));
      this.missing.delete("players");
    } catch (err) {
      // The next poll tries again
      this.noteMissing("players", err);
    } finally {
      this.clientsInFlight = false;
    }
  }

  private noteMissing(part: LivePart, err: unknown): boolean {
    const { status } = err as { status?: number };
    if (status !== 404 && status !== 405 && status !== 501) return false;
    this.missing.add(part);
    this.view.drawConnection?.();
    return true;
  }

  locate(): void {
    const target = this.selectedClient;
    if (!target) return toast(this.view.text("pickToLocate"), true);
    const who = target.key || target.ckey, { x, y, z } = target;
    if (typeof x !== "number" || typeof y !== "number" || typeof z !== "number") return toast(this.view.text("notOnTile", { who }), true);
    const doc = this.cb.getDoc();
    const ox = doc.isLiveSnapshot ? Math.max(1, doc.liveOriginX || 1) : 1, oy = doc.isLiveSnapshot ? Math.max(1, doc.liveOriginY || 1) : 1;
    if (doc.isLiveSnapshot) {
      const x2 = ox + doc.width - 1, y2 = oy + doc.height - 1, liveZ = doc.liveZ ?? 1;
      if (z !== liveZ || x < ox || x > x2 || y < oy || y > y2) {
        return toast(this.view.text("outsideSnapshot", { who, x, y, z, x1: ox, x2, y1: oy, y2, liveZ }), true);
      }
    }
    const top = doc.zLevels.length > 0 ? Math.max(...doc.zLevels) : 1;
    const mapZ = doc.isLiveSnapshot ? 1 : Math.max(1, Math.min(top, this.toMapZ(z, doc.z)));
    const mapX = Math.max(1, Math.min(doc.width, Math.round(x) - ox + 1)), mapY = Math.max(1, Math.min(doc.height, Math.round(y) - oy + 1));
    this.cb.onJumpToTile?.(mapX, mapY, mapZ);
    void this.inspectTile(mapX, mapY, mapZ);
    toast(this.view.text("located", { who, x, y, z }));
  }

  control(action: "human" | "ghost" | "teleport"): Promise<void> {
    const at = this.controlTarget(), relative = !this.cb.getDoc().isLiveSnapshot && this.space.stationZ.length === 0;
    return this.invoke(
      { action, ...at, ...(relative ? { relative_z: true } : {}), resume: action !== "teleport" },
      this.view.text(action),
      (resp) => this.view.text(`${action}Done`, { path: resp.mob_path || "/mob", x: resp.x ?? at.x, y: resp.y ?? at.y, z: resp.z ?? at.z }),
    );
  }

  /** Takes the player of the game view along with the map, always to the last wanted place */
  async follow(x: number, y: number, z: number): Promise<void> {
    if (this.following) {
      this.following.wanted = { x, y, z };
      return;
    }
    const player = this.ownPlayer;
    if (!player || this.busy || this.signal.aborted || this.relation() === "other") return;
    const state: { wanted?: Tile } = this.following = {};
    try {
      const relative = !this.cb.getDoc().isLiveSnapshot && this.space.stationZ.length === 0;
      await api.request("atelier/live/control", {
        method: "POST", signal: this.signal,
        body: { action: "teleport", ckey: player.ckey, ...this.toLive(x, y, z), ...(relative ? { relative_z: true } : {}), resume: false },
      });
    } catch {
      // The next move of the map tries again
    } finally {
      this.following = undefined;
    }
    if (state.wanted) await this.follow(state.wanted.x, state.wanted.y, state.wanted.z);
  }

  controlTarget(): Tile {
    const doc = this.cb.getDoc(), { x, y, z } = this.targetTile();
    return this.toLive(Math.max(1, Math.min(doc.width, Math.round(x))), Math.max(1, Math.min(doc.height, Math.round(y))), z || doc.z);
  }

  private targetTile(): Tile {
    if (this.cb.getControlTargetTile) return this.cb.getControlTargetTile();
    const { z } = this.cb.getDoc(), tile = this.cb.getSelectedTile();
    if (tile && (this.cb.isSelectedTileExplicit?.() ?? true)) return { ...tile, z };
    const view = this.cb.getViewportCaptureBounds();
    return { x: view.x + Math.max(0, view.width - 1) / 2, y: view.y + Math.max(0, view.height - 1) / 2, z: view.z };
  }

  async possess(id: string | number): Promise<void> {
    const mob = Number(id);
    if (!Number.isFinite(mob)) return;
    await this.invoke(
      { action: "possess", mob_id: mob, resume: true },
      this.view.text("possess"),
      (resp) => this.view.text("possessDone", { id: resp.mob_id ?? mob, path: resp.mob_path || "/mob" }),
    );
  }

  private async invoke(payload: Record<string, unknown>, label: string, done: (resp: LiveControlResponse) => string): Promise<void> {
    if (this.busy || this.signal.aborted || this.phase !== "ready") return;
    const ckey = this.player || (this.mode === "managed" && this.clients.length <= 1 ? this.clients[0]?.ckey ?? "" : undefined);
    if (ckey === undefined) return this.askForPlayer("pickPlayer");
    const body = ckey ? { ...payload, ckey } : payload;
    const send = async () => {
      const resp = await api.request<LiveControlResponse>("atelier/live/control", { method: "POST", body, signal: this.signal }) ?? {};
      if (this.signal.aborted) return;
      if (typeof resp.paused === "boolean") this.paused = resp.paused;
      toast(done(resp));
      this.frame.focus(() => this.gameOpen);
      this.inspectAgain();
      void this.refreshClients(true);
    };
    if (this.frame.loadedUrl && !this.gameOpen && this.url) this.showGame(true);

    this.busy = true;
    this.view.drawControls();
    this.view.drawObjects();
    try {
      await send();
    } catch (err) {
      if (this.signal.aborted) return;
      if (isError(err, 400, "target_client_required")) {
        this.askForPlayer("manyPlayers");
      } else if (isError(err, 409, "no_connected_client") && this.mode === "managed") {
        await this.controlOnceConnected(send, label);
      } else {
        this.fail(err);
      }
    } finally {
      this.busy = false;
      this.view.drawControls();
      this.view.drawObjects();
    }
  }

  private askForPlayer(reason: "pickPlayer" | "manyPlayers"): void {
    this.playersOpen = true;
    void this.refreshClients(true);
    this.view.askForPlayer();
    toast(this.view.text(reason), true);
  }

  private async controlOnceConnected(send: () => Promise<void>, action: string): Promise<void> {
    const native = isEmbeddedInNativeApp() && Boolean(this.url);
    if (native) {
      this.openNativeWindow();
    } else {
      if (this.url && !this.gameOpen) this.showGame(true);
      toast(this.view.text("waitingForClient"));
    }
    const connected = await this.clientConnected(native ? 12_000 : CLIENT_CONNECT_WAIT_MS);
    if (this.signal.aborted) return;
    if (!connected) return toast(this.view.text("noClientYet", { action }), true);
    try {
      await send();
    } catch (err) {
      this.fail(err);
    }
  }

  private async clientConnected(timeout: number): Promise<boolean> {
    const deadline = Date.now() + timeout;
    while (!this.signal.aborted && Date.now() < deadline) {
      try {
        const resp = await api.request<LiveClientsResponse>("atelier/live/clients", { signal: this.signal });
        if (Array.isArray(resp?.clients) && resp.clients.length > 0) return true;
      } catch {
        // The client may still be starting
      }
      await new Promise<void>((resolve) => {
        const timer = window.setTimeout(resolve, CLIENT_CONNECT_POLL_MS);
        this.signal.addEventListener("abort", () => {
          clearTimeout(timer);
          resolve();
        }, { once: true });
      });
    }
    return false;
  }

  openNativeWindow(): void {
    if (!this.url || !isEmbeddedInNativeApp()) return;
    if (isUnreachableRemoteLoopback(this.url)) return toast(this.view.text("nativeNoAddress"), true);
    const remote = isRemoteStudioOrigin();
    window.parent.postMessage({
      type: "dmrun:open-native-game",
      url: this.url,
      title: this.instanceName || "DMRun Live Mapping",
      ...(remote ? {} : { playerName: "Mapper" }),
    }, window.location.origin);
    toast(this.view.text("nativeOpened", { name: remote ? this.instanceName || this.url : "Mapper" }));
  }

  documentChanged(): void {
    const tile = this.cb.getSelectedTile() ?? this.tile;
    if (tile) this.selectTile(tile);
    else this.view.drawObjects();
  }

  selectTile(tile: Point | null): void {
    if (!tile) return;
    const doc = this.cb.getDoc(), { z } = doc, relation = this.relation(doc), liveAt = this.toLive(tile.x, tile.y, z);
    const changed = this.tile?.x !== tile.x || this.tile.y !== tile.y || this.tile.z !== z
      || this.inspectedDoc !== doc || this.inspectedRelation !== relation
      || this.inspectedLive?.x !== liveAt.x || this.inspectedLive?.y !== liveAt.y || this.inspectedLive?.z !== liveAt.z;
    this.tile = { x: tile.x, y: tile.y, z };
    if (!changed) return;
    if (this.phase === "ready") void this.inspectTile(tile.x, tile.y, z);
    else this.view.drawObjects();
  }

  private inspectAgain(): void {
    if (this.tile) void this.inspectTile(this.tile.x, this.tile.y, this.tile.z);
  }

  async inspectTile(x: number, y: number, z = this.cb.getDoc().z): Promise<void> {
    const doc = this.cb.getDoc(), relation = this.relation(doc), liveAt = this.toLive(x, y, z);
    const seq = ++this.tileSeq;
    this.tile = { x, y, z };
    if (this.phase !== "ready") return this.view.drawObjects();
    this.inspectedDoc = doc;
    this.inspectedRelation = relation;
    this.inspectedLive = liveAt;
    if (this.view.onlyItsMap && relation === "other") {
      this.forgetTile();
      this.tileLoading = false;
      this.tileError = "";
      return this.view.drawObjects();
    }
    this.tileLoading = true;
    this.tileError = "";
    this.view.drawObjects();
    try {
      const resp = await api.request<unknown>("atelier/live/vv/tile", { query: { ...liveAt }, signal: this.signal });
      if (
        this.signal.aborted || seq !== this.tileSeq
        || this.cb.getDoc() !== doc || this.relation(doc) !== relation
        || this.tile?.x !== x || this.tile.y !== y || this.tile.z !== z
      ) return;
      this.missing.delete("objects");
      this.atoms = parseLiveVvTileResponse(resp);
      const kept = this.objectId && this.atoms.some(({ id }) => String(id) === this.objectId);
      const next = kept ? this.objectId : this.atoms.length ? String(this.atoms[0].id) : null;
      this.objectId = next;
      if (next) void this.inspectObject(next);
      else this.object = null;
    } catch (err) {
      if (this.signal.aborted || seq !== this.tileSeq) return;
      this.noteMissing("objects", err);
      this.tileError = (err as Error).message || this.view.text("error");
      this.forgetTile();
    } finally {
      if (seq === this.tileSeq) {
        this.tileLoading = false;
        this.view.drawObjects();
      }
    }
  }

  async inspectObject(id: string | number): Promise<void> {
    const wanted = this.objectId = String(id);
    if (this.phase !== "ready") return;
    this.objectLoading = true;
    this.view.drawObjects();
    try {
      const resp = await api.request<unknown>("atelier/live/vv/obj", { query: { id: wanted }, signal: this.signal });
      if (this.signal.aborted || this.objectId !== wanted) return;
      this.object = parseLiveVvObjResponse(resp);
    } catch (err) {
      this.fail(err);
    } finally {
      this.objectLoading = false;
      this.view.drawObjects();
    }
  }

  async setVariable(id: string, wanted: string, value: string): Promise<void> {
    const name = wanted.trim();
    if (!name) return;
    try {
      await api.request("atelier/live/vv/set", { method: "POST", body: { id: numeric(id), var: name, value }, signal: this.signal });
      if (this.signal.aborted) return;
      toast(this.view.text("varSet", { name, value }));
      await this.inspectObject(id);
    } catch (err) {
      this.fail(err);
    }
  }

  async spawnBrush(): Promise<void> {
    if (!this.tile) return;
    const { path, vars } = this.cb.getActiveBrush(), { x, y, z } = this.tile;
    try {
      await api.request("atelier/live/vv/spawn", {
        method: "POST", body: { path, ...this.toLive(x, y, z), ...(vars.length ? { vars } : {}) }, signal: this.signal,
      });
      if (this.signal.aborted) return;
      toast(this.view.text("spawned", { path }));
      await this.inspectTile(this.tile.x, this.tile.y, this.tile.z);
    } catch (err) {
      this.fail(err);
    }
  }

  async deleteObject(id: string | number): Promise<void> {
    if (!(await this.view.ask({ do: "delete", id: String(id) }))) return;
    try {
      await api.request("atelier/live/vv/delete", { method: "POST", body: { id: numeric(id) }, signal: this.signal });
      if (this.signal.aborted) return;
      if (this.objectId === String(id)) {
        this.objectId = null;
        this.object = null;
      }
      toast(this.view.text("deleted", { id }));
      if (this.tile) await this.inspectTile(this.tile.x, this.tile.y, this.tile.z);
    } catch (err) {
      this.fail(err);
    }
  }

  fail(err: unknown): void {
    if (!this.signal.aborted) toast((err as Error).message || this.view.text("error"), true);
  }
}

function instanceFromAddress(): string {
  try {
    return new URLSearchParams(window.location.search).get("instance")?.trim() || "";
  } catch {
    return "";
  }
}

function isError(err: unknown, status: number, code: string): boolean {
  if (!err || typeof err !== "object") return false;
  return (err as { status?: number }).status === status && (err instanceof Error ? err.message : String(err)).includes(code);
}

function clientsKey(clients: LiveClientInfo[]): string {
  return clients.map((c) => `${c.ckey}:${c.mob_id ?? ""}:${c.x ?? ""},${c.y ?? ""},${c.z ?? ""}`).join("|");
}

function size(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) && value >= 1 ? Math.floor(value) : undefined;
}

function numeric(id: string | number): string | number {
  return typeof id === "string" && /^\d+$/.test(id) ? Number(id) : id;
}

const bare = (url: string) => url.replace(/\/+$/, "").toLowerCase();
