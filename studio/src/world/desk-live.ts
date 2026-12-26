import { api, confirmModal, el, field, form, input, t, toast } from "../tools-host";
import type { MapTab } from "../desk/app";
import { deskIcon } from "../desk/buttons";
import { icon } from "../desk/icons";
import { type MenuHandle, type MenuItem, openMenu, openPanel, toggles } from "../desk/menu";
import { LiveGame } from "./desk-live-game";
import { LivePanel } from "./desk-live-panel";
import type { EditorHandle } from "./desk-view";
import { type AskedQuestion, type LiveFacts, liveQuestion } from "./live-ask";
import type { LiveText, LiveValues } from "./live-copy";
import { allPending, forgetEdits, pendingOf, rememberEdits } from "./live-edits";
import { type LivePending, pushParts } from "./live-pending";
import type { Area, LiveSession, LiveView } from "./live-session";
import { clonePrefab, type MapDocument, type SaveTileEdit } from "./map-doc";

const FOLLOW_DELAY_MS = 400;
const SILENT_AFTER = 3;
const RESTART_TICKS = 200;
const NOTHING: ReadonlySet<number> = new Set();

type Start = { by: "test" | "address" } | { by: "server"; id: string };
type Tone = NonNullable<MapTab["live"]>;

export class DeskLive implements LiveView {
  readonly onlyItsMap = true;
  readonly live: LiveSession;
  readonly top = el("div", "dk-row dk-live-top");
  readonly game: LiveGame;
  readonly panel: LivePanel;
  following = false;

  private play = deskIcon("play", "", () => void this.live.togglePause());
  private pause = deskIcon("pause", "", () => void this.live.togglePause());
  private step1 = deskIcon("step", "", () => void this.live.step(1));
  private step10 = deskIcon("step10", "", () => void this.live.step(10));
  private tray = el("div", "dk-tray", this.play, this.pause, this.step1, this.step10);
  private lamp = el("span", "dk-lamp");
  private state = el("span", "dk-cut");
  private tried?: Start;
  /** Waits for the answer whether it may replace the running session */
  private next?: Start;
  private menu?: { handle: MenuHandle; key: string };
  private lookedAt = "";
  private followTimer = 0;
  private wantsItsMap = false;
  private closing = false;
  private pushing = false;
  private lastTick = 0;
  private wasLost = false;
  private drawnTone?: Tone;
  private drawnPhase = "idle";
  private sure = new WeakSet<MapDocument>();

  constructor(readonly ed: EditorHandle, private showTab: () => void) {
    this.live = ed.live;
    this.live.view = this;
    this.game = new LiveGame(this);
    this.panel = new LivePanel(this);
    const { goLive } = ed.parts;
    goLive.className = "dk-btn dk-live-go";
    goLive.replaceChildren(this.lamp, this.state, icon("down", 12));
    toggles(goLive, ed.act.goLive);
    this.top.append(this.tray, goLive);
    const openedAt = forgetCount, openedSession = api.session;
    const remember = () => {
      if (openedAt !== forgetCount || openedSession !== api.session) return;
      rememberEdits((doc) => ed.isOpen(doc));
    };
    window.addEventListener("pagehide", remember, { signal: ed.signal });
    ed.signal.addEventListener("abort", () => {
      clearTimeout(this.followTimer);
      if (openedAt !== forgetCount || openedSession !== api.session) return;
      remember();
      liveLeftOpen = this.live.active;
    }, { once: true });
    liveLeftOpen = false;
    // A session from before a reload is found without a click
    queueMicrotask(() => !ed.signal.aborted && this.live.look());
    this.relabel();
  }

  get doc(): MapDocument {
    return this.ed.state().doc;
  }

  get silent(): boolean {
    return this.live.active && this.live.missed >= SILENT_AFTER;
  }

  get isTest(): boolean {
    const { live, tried } = this;
    return tried && !live.ready && !live.lost ? tried.by === "test" : live.mode === "managed";
  }

  get serverName(): string {
    const { live } = this;
    return this.isTest ? t("lv_test") : live.instanceName || live.instanceId || host(live.url) || t("lv_server");
  }

  get itsMap(): string {
    const { currentMap, mapFiles } = this.live;
    return currentMap?.name || mapFiles[0]?.split("/").at(-1) || "";
  }

  /** The shown map against the running game, nothing without one */
  get pending(): LivePending | undefined {
    const { live } = this;
    return live.sessionId && (live.ready || live.lost) ? pendingOf(live.sessionId, this.doc) : undefined;
  }

  get stateText(): string {
    const { live } = this, n = live.tick;
    if (live.phase === "idle") return t("dk_goLive");
    if (live.phase === "error") return t(this.isTest ? "lv_failed" : "lv_attachFailed");
    if (this.silent) return t("lv_silent");
    if (live.lost) return t("lv_lost");
    if (live.phase === "booting" || !live.pauseKnown) return this.isTest ? t("lv_starting", { n: live.bootSeconds }) : t("lv_attaching");
    return t(live.paused ? "lv_paused" : "lv_running", { n });
  }

  get tone(): Tone | undefined {
    const { live } = this;
    if (live.phase === "idle") return;
    if (live.phase === "error") return "bad";
    if (this.silent || live.lost) return "lost";
    return live.ready && live.pauseKnown && !live.paused ? "ok" : "warn";
  }

  text(key: LiveText, values: LiveValues = {}): string {
    return t("lv_" + key, values);
  }

  relabel(): void {
    const names: [HTMLElement, string][] = [
      [this.play, "lv_play"], [this.pause, "lv_pause"], [this.step1, "lv_step1"], [this.step10, "lv_step10"],
    ];
    for (const [button, key] of names) {
      button.title = t(key);
      button.setAttribute("aria-label", button.title);
    }
    this.game.relabel();
    this.panel.relabel();
    this.draw();
  }

  /** Everything is drawn again only where it changed, so this may be called at any time */
  draw(): void {
    const { live, tone } = this, { goLive } = this.ed.parts;
    this.noticeRestart();
    if (this.drawnPhase !== live.phase) {
      const starts = live.phase === "booting" && !live.lost;
      this.drawnPhase = live.phase;
      if (starts && !this.ed.desk.layout.gameView) this.ed.desk.saveLayout({ gameView: true });
    }
    if (this.wantsItsMap && live.ready && live.pauseKnown) this.goToItsMap();
    if (live.ready && this.isTest && live.url && !live.gameOpen && this.ed.desk.layout.gameView) {
      live.showGame(true);
      return;
    }
    this.tray.hidden = !live.ready;
    const off = live.busy || !live.pauseKnown;
    this.play.disabled = off || !live.paused;
    this.pause.disabled = off || live.paused;
    this.step1.disabled = this.step10.disabled = off;
    this.lamp.hidden = !tone;
    this.lamp.className = "dk-lamp " + tone;
    put(this.state, this.stateText);
    goLive.title = tone ? `${this.serverName}: ${this.stateText}` : t("dk_goLive");
    goLive.setAttribute("aria-label", goLive.title);
    this.game.draw();
    this.panel.draw();
    this.refreshMenu();
    if (this.drawnTone !== tone) {
      this.drawnTone = tone;
      this.ed.desk.fit();
      this.ed.desk.changed();
      this.ed.act.redraw();
    }
  }

  drawControls(): void { this.draw(); }
  drawBoot(): void { this.draw(); }
  drawGame(): void {
    if (this.live.gameOpen && !this.ed.desk.layout.gameView) this.showGameView(true);
    this.game.draw();
  }
  drawObjects(): void { this.panel.draw(); }
  drawPlayers(): void { this.draw(); }
  drawConnection(): void { this.draw(); }

  /** Somebody asked for a server from outside of the editor */
  open(): void {
    this[this.live.active ? "next" : "tried"] = { by: "server", id: this.live.wantedInstance };
    this.wantsItsMap = true;
    this.showGameView(true);
    this.showTab();
    this.draw();
  }

  askForPlayer(): void {
    this.showTab();
    this.panel.askForPlayer();
  }

  ended(worked: boolean): void {
    if (worked) forgetEdits();
    if (worked && !this.closing) toast(t("lv_stopped"));
    this.closing = false;
    this.following = false;
    this.draw();
    // The server may still be there when the request failed
    if (!worked) void this.live.fetchStatus(true);
  }

  async ask(question: AskedQuestion): Promise<boolean> {
    if (question.do === "end" && this.closing) return true;
    const asked = liveQuestion(question, this.facts(question));
    if (!asked) return true;
    const say = ([key, values]: [string, LiveValues?]) => t("lv_" + key, values);
    const sure = await confirmModal(asked.body.map(say).join("\n"), {
      title: say(asked.title), confirmLabel: t("lv_" + asked.confirm), danger: asked.danger, signal: this.live.signal,
    });
    if (question.do === "replace") {
      if (sure) this.tried = this.next;
      else this.wantsItsMap = false;
    }
    return sure;
  }

  private facts(question: AskedQuestion): LiveFacts {
    const { live } = this;
    const own = question.do === "end" || question.do === "replace" ? live.ownPlayer : undefined;
    return {
      managed: this.isTest, paused: live.paused && live.pauseKnown, lost: live.lost || this.silent, name: this.serverName,
      players: live.clients.filter((client) => client !== own).length, unpushed: this.unpushed(), checkpoints: live.snapshots.length,
      object: question.do === "delete" ? live.atoms.find(({ id }) => String(id) === question.id)?.name ?? "" : "",
    };
  }

  private unpushed(): number {
    const { live, ed } = this;
    if (!this.pending) return 0;
    return allPending(live.sessionId).reduce((sum, [doc, pending]) =>
      sum + (ed.isOpen(doc) && (live.relation(doc) === "same" || this.sure.has(doc)) ? pending.count : 0), 0);
  }

  startTest(): void {
    this.begin({ by: "test" }, () => this.live.startManaged());
  }

  attach(id: string): void {
    this.begin({ by: "server", id }, () => this.live.attachInstance(id));
  }

  retry(anchor: HTMLElement): void {
    const { tried } = this;
    if (tried?.by === "address" || (!tried && !this.isTest)) this.askAddress(anchor);
    else if (tried?.by === "server") this.attach(tried.id);
    else this.startTest();
  }

  private begin(start: Start, run: () => Promise<void>): void {
    if (this.live.active) this.next = start;
    else this.tried = start;
    void run().then(() => {
      if (this.live.ready && !this.live.pauseKnown) void this.live.fetchStatus(true);
    });
  }

  // An answer without a name would leave the name and the game of the server before
  begins(): void {
    this.live.instanceId = this.live.instanceName = "";
    this.live.frame.clear();
  }

  closeFailed(): void {
    this.closing = true;
    void this.live.stop();
  }

  showGameView(open: boolean): void {
    const { desk } = this.ed;
    if (desk.layout.gameView !== open) desk.saveLayout({ gameView: open });
    if (!open && this.live.gameOpen) this.live.showGame(false);
    else this.draw();
    desk.fit();
    this.ed.act.redraw();
  }

  openMenu(): void {
    const { goLive } = this.ed.parts;
    // Servers may have been started since the last look
    this.live.look();
    this.menu = { handle: openMenu(goLive, () => this.menuItems(), { width: 290 }), key: this.menuKey() };
  }

  private refreshMenu(): void {
    const { menu } = this;
    if (!menu) return;
    const key = this.menuKey();
    if (menu.key === key) return;
    menu.key = key;
    menu.handle.refresh();
  }

  private menuKey(): string {
    const { live } = this;
    return [live.phase, live.busy, live.instanceId, ...live.instances.map(({ id, name }) => `${id}:${name}`)].join("|");
  }

  private menuItems(): MenuItem[] {
    const { live, ed } = this, dme = ed.state().index?.dme?.split(/[\\/]/).at(-1);
    const on = live.active ? live.instanceId : "";
    const starts: MenuItem[] = [
      { label: t("lv_startTest"), note: dme, icon: "play", off: live.busy, run: () => this.startTest() },
      ...live.instances.length ? [{ label: t("lv_servers"), head: true }] : [],
      ...live.instances.map(({ id, name }): MenuItem => ({
        label: name || id, icon: "server", off: live.busy || id === on, run: () => this.attach(id), ...(id === on ? { on: true } : {}),
      })),
      { label: t("lv_byAddress"), icon: "access", off: live.busy, run: () => this.askAddress(ed.parts.goLive) },
    ];
    if (!live.active) return starts;
    return [
      { label: this.serverName, note: this.itsMap, head: true },
      { label: t("lv_showLive"), icon: "pulse", run: this.showTab },
      ...ed.desk.layout.gameView ? [] : [{ label: t("lv_showGame"), icon: "monitor", run: () => this.showGameView(true) }],
      this.endItem(),
      { line: true },
      { label: t("lv_elsewhere"), head: true },
      ...starts,
    ];
  }

  private endItem(): MenuItem {
    return this.isTest
      ? { label: t("lv_stopTest"), icon: "stop", off: this.live.stopping, run: () => this.live.stop() }
      : { label: t("lv_detach"), icon: "unlink", off: this.live.stopping, run: () => this.live.stop() };
  }

  private askAddress(anchor: HTMLElement): void {
    const { live } = this;
    const address = input(live.address, "text"), token = input("", "password");
    address.spellcheck = false;
    token.autocomplete = "off";
    address.oninput = () => {
      live.address = address.value;
      send.disabled = !address.value.trim();
    };
    const fields = form("lv_attach", [field("lv_address", address), field("lv_token", token)], () => {
      const secret = token.value;
      token.value = "";
      close();
      this.begin({ by: "address" }, () => live.attachAddress(address.value, secret));
    });
    fields.classList.add("dk-live-address");
    const send = fields.querySelector("button")!;
    const close = openPanel(anchor, fields);
    address.focus();
    address.select();
  }

  private goToItsMap(): void {
    this.wantsItsMap = false;
    if (this.live.mapFiles.length && this.live.relation() === "other") void this.live.openServerMap();
  }

  documentChanged(): void {
    this.pending?.update();
    this.live.documentChanged();
    this.draw();
  }

  /** Tiles of the shown level that the game does not have. Nothing when the map has nothing to do with it */
  marks(): ReadonlySet<number> | undefined {
    const pending = this.ownPending;
    return pending && (pending.tiles.get(this.doc.z) ?? NOTHING);
  }

  get missingTiles(): number {
    return this.ownPending?.count ?? 0;
  }

  private get ownPending(): LivePending | undefined {
    const { pending } = this;
    if (!pending) return;
    const relation = this.live.relation();
    return relation === "same" || (relation === "unknown" && !this.doc.isLiveSnapshot) || this.sure.has(this.doc) ? pending : undefined;
  }

  toneOf(map: { path?: string | null; isLiveSnapshot?: boolean } | undefined): Tone | undefined {
    return map && this.live.phase !== "error" && this.live.relation(map) === "same" ? this.tone : undefined;
  }

  /** What Push would send now */
  pushKind(): { label: string; title: string; n: number } {
    const n = this.pending?.count ?? 0;
    if (n) return { label: t("lv_pushN", { n }), title: t("lv_pushNTip", { n }), n };
    return { label: t("lv_push"), title: t(this.ed.state().selection ? "lv_pushSelection" : "lv_pushTile"), n };
  }

  async push(): Promise<void> {
    if (this.pushing || !this.live.ready) return;
    this.pushing = true;
    try {
      await this.pushMap();
    } finally {
      this.pushing = false;
    }
  }

  private async pushMap(): Promise<void> {
    const { live, doc, pending } = this;
    const wanted = pending?.edits() ?? [], edits = wanted.length ? wanted : this.chosenTiles();
    if (!edits.length) return toast(t("lv_nothingToPush"));
    const relation = live.relation(doc);
    if (relation !== "same" && !this.sure.has(doc)) {
      const map = doc.path?.split("/").at(-1) || this.ed.maps().find(({ active }) => active)?.name || t("dk_map");
      const game = relation === "other" ? this.itsMap : "";
      if (!(await this.ask({ do: "push", map, game, tiles: edits.length }))) return;
      // A map the game does not run is asked for every time
      if (relation === "unknown") this.sure.add(doc);
    }
    let sent = 0;
    for (const part of pushParts(edits)) {
      if (this.doc !== doc || !(await live.send(part, true))) break;
      pending?.pushed(part);
      sent += part.length;
    }
    if (sent) toast(t("lv_pushed", { n: sent }));
    this.draw();
    this.ed.act.redraw();
  }

  private chosenTiles(): SaveTileEdit[] {
    const { doc, selection, tile } = this.ed.state(), found: SaveTileEdit[] = [];
    const area = (selection as Area | null) ?? (tile && { ...tile, width: 1, height: 1 });
    if (!area) return found;
    for (let y = area.y; y < area.y + area.height; y++) {
      for (let x = area.x; x < area.x + area.width; x++) {
        const stack = doc.getStack(x, y);
        if (stack) found.push({ x, y, z: doc.z, stack: stack.map(clonePrefab) });
      }
    }
    return found;
  }

  pulled(doc: MapDocument, rect: Area & { z: number }): void {
    if (this.live.sessionId) pendingOf(this.live.sessionId, doc).pulled(rect);
  }

  async saveCheckpoint(name: string): Promise<boolean> {
    if (!(await this.live.saveCheckpoint(name))) return false;
    for (const [, pending] of allPending(this.live.sessionId)) pending.save(this.live.snapshot);
    this.draw();
    return true;
  }

  rewound(checkpoint: string): void {
    this.lastTick = 0;
    for (const [, pending] of allPending(this.live.sessionId)) pending.rewind(checkpoint);
    this.ed.act.redraw();
  }

  // A server that was started again has only what is in its files. An answer may be older than the one before by some ticks
  private noticeRestart(): void {
    const { live } = this;
    if (live.lost) this.wasLost = true;
    if (!live.ready) return;
    const back = this.lastTick - live.tick;
    if (back > (this.wasLost ? 0 : RESTART_TICKS)) for (const [, pending] of allPending(live.sessionId)) pending.rewind("");
    this.wasLost = false;
    this.lastTick = live.tick;
  }

  setFollowing(on: boolean): void {
    this.following = on;
    if (on) this.follow();
    this.draw();
  }

  private lookingAt(): string {
    const { camera, doc } = this.ed.state();
    return `${Math.round(camera.x)},${Math.round(camera.y)},${doc.z}`;
  }

  cameraMoved(): void {
    if (!this.following) return;
    const at = this.lookingAt();
    if (at === this.lookedAt) return;
    this.lookedAt = at;
    clearTimeout(this.followTimer);
    this.followTimer = window.setTimeout(() => this.follow(), FOLLOW_DELAY_MS);
  }

  private follow(): void {
    if (!this.following || !this.live.ownPlayer) return;
    this.lookedAt = this.lookingAt();
    const [x, y, z] = this.lookedAt.split(",").map(Number), { width, height } = this.doc;
    void this.live.follow(Math.max(1, Math.min(width, x)), Math.max(1, Math.min(height, y)), z);
  }
}

let liveLeftOpen = false;
let forgetCount = 0;

/** Clears pending live edits and resets cross-style open state on sign-out or session switch */
export function forgetLive(): void {
  forgetCount++;
  liveLeftOpen = false;
  forgetEdits();
}

/** True once after a switch of the style with a running session, the default style shows it at once then */
export function takeLeftOpen(): boolean {
  const open = liveLeftOpen;
  liveLeftOpen = false;
  return open;
}

export function put(node: HTMLElement, text: string): void {
  if (node.textContent !== text) node.textContent = text;
}

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}
