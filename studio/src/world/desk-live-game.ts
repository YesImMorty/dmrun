import { el, t } from "../tools-host";
import { deskButton, deskIcon } from "../desk/buttons";
import { icon } from "../desk/icons";
import { openMenu, toggles } from "../desk/menu";
import { type DeskLive, put } from "./desk-live";
import { buildLiveClientUrl, isEmbeddedInNativeApp, isUnreachableRemoteLoopback } from "./live-api";
import { externalLink } from "./live-frame";
import { openPullDialog, type PullScope } from "./live-pull";

/** The running game next to the map. The frame stays where it is, moving it would load the game again */
export class LiveGame {
  readonly root = el("section", "dk-game");
  private title = el("b", "dk-cut");
  private pull = deskButton("download", "", () => {});
  private push = pushButton(() => void this.desk.push());
  private follow = deskIcon("target", "", () => this.desk.setFollowing(!this.desk.following));
  private reload = deskIcon("refresh", "", () => this.desk.live.frame.reload(() => this.desk.live.gameOpen));
  private tab = externalLink(el("a", "dk-ib", icon("external")));
  private elsewhere = deskIcon("external", "");
  private close = deskIcon("close", "", () => this.desk.showGameView(false));
  private note = el("div", "dk-game-note");
  private state = el("div", "dk-game-state");
  private log = el("pre", "dk-game-log");
  private drawn = "";

  constructor(private desk: DeskLive) {
    const { frame } = desk.live, native = isEmbeddedInNativeApp();
    toggles(this.pull, () => openPull(desk, this.pull));
    this.pull.append(icon("down", 12));
    toggles(this.elsewhere, () => openMenu(this.elsewhere, [
      { label: t("lv_openWindow"), icon: "monitor", run: () => desk.live.openNativeWindow() },
      { label: t("lv_openTab"), icon: "external", run: () => this.tab.click() },
    ], { end: true, width: 240 }));
    frame.frame.className = "dk-game-frame";
    frame.notice.className = "dk-game-state dk-game-remote";
    this.log.tabIndex = 0;
    this.note.setAttribute("role", "status");
    this.root.append(
      el(
        "header", "dk-game-bar", icon("monitor"), this.title, el("span", "dk-gap"), this.pull, this.push, el("span", "dk-sep"),
        this.follow, this.reload, native ? this.elsewhere : this.tab, this.close,
      ),
      this.note, this.state, frame.notice, frame.frame,
    );
  }

  get shown(): boolean {
    return this.desk.live.phase !== "idle" && this.desk.ed.desk.layout.gameView;
  }

  relabel(): void {
    this.drawn = "";
    put(this.title, t("lv_game"));
    put(this.pull.querySelector("span")!, t("lv_pull"));
    this.pull.title = t("lv_pullTip");
    name(this.reload, t("lv_reload"));
    name(this.tab, t("lv_openTab"));
    name(this.elsewhere, t("lv_openElsewhere"));
    name(this.close, t("lv_closeGame"));
    this.desk.live.frame.frame.title = t("lv_game");
  }

  draw(): void {
    const { desk } = this, { live } = desk;
    this.root.hidden = !this.shown;
    if (!this.shown) return;
    const playing = live.gameOpen && (live.ready || live.lost), away = isUnreachableRemoteLoopback(live.url);
    this.root.classList.toggle("is-playing", playing);
    this.pull.disabled = !live.ready || live.busy;
    drawPush(this.push, desk);
    this.follow.disabled = !live.ownPlayer;
    this.follow.setAttribute("aria-pressed", String(desk.following && !this.follow.disabled));
    name(this.follow, t(live.ownPlayer ? "lv_follow" : "lv_followOff"));
    this.reload.disabled = !playing || away;
    const url = live.url && !away && (live.ready || live.lost) ? buildLiveClientUrl(live.url) : "";
    this.tab.classList.toggle("is-off", !url);
    if (url) this.tab.href = url;
    else this.tab.removeAttribute("href");
    this.elsewhere.disabled = !url;
    this.drawNote();
    this.drawState(playing);
  }

  private drawNote(): void {
    const { desk } = this, { live } = desk;
    const text = desk.silent ? `${t("lv_silent")}. ${t("lv_silentHelp")}`
      : live.lost ? `${t("lv_lost")}: ${desk.serverName}. ${t("lv_lostHelp")}` : "";
    this.note.hidden = !text;
    put(this.note, text);
  }

  private drawState(playing: boolean): void {
    const { desk } = this, { live } = desk;
    this.state.hidden = playing;
    if (playing) return;
    const starting = live.phase === "booting" && !live.lost, failed = live.phase === "error";
    const kind = [live.phase, live.lost, desk.isTest, live.error, live.stopping, live.busy, live.url].join("|");
    if (kind !== this.drawn) {
      this.drawn = kind;
      this.state.replaceChildren(...starting ? this.starting() : failed ? this.failed() : this.closed());
    }
    if (starting) put(this.state.querySelector("b")!, desk.stateText);
    if (starting || failed) this.drawLog();
  }

  private starting(): HTMLElement[] {
    const { desk } = this;
    const stop = deskButton("stop", t(desk.isTest ? "lv_stop" : "lv_cancel"), () => void desk.live.stop());
    stop.disabled = desk.live.stopping;
    return [el("div", "dk-row", el("b", "dk-cut"), el("span", "dk-gap"), stop), ...desk.isTest ? [this.log] : []];
  }

  private failed(): HTMLElement[] {
    const { desk } = this;
    const again = deskButton("refresh", t("lv_again"), () => desk.retry(again), "dk-btn primary");
    return [
      el("b", "", desk.stateText), el("p", "dk-game-error", desk.live.error),
      el("div", "dk-row", again, deskButton("", t("lv_close"), () => desk.closeFailed())),
      ...desk.live.logs.length ? [this.log] : [],
    ];
  }

  /** The game of a foreign server is only opened on demand, because that lets a player in */
  private closed(): HTMLElement[] {
    const { live } = this.desk;
    if (!live.url) return [el("p", "", t("lv_loading"))];
    const who = joinName(live.url);
    const open = deskButton("play", t("lv_joinButton"), () => live.showGame(true), "dk-btn primary");
    open.disabled = !live.ready;
    return [el("p", "", who ? t("lv_joinAs", { name: who }) : t("lv_join")), open];
  }

  private drawLog(): void {
    const { log } = this, text = this.desk.live.logs.join("\n") || t("lv_noLog");
    if (log.textContent === text) return;
    const atEnd = log.scrollHeight - log.scrollTop - log.clientHeight < 30;
    log.textContent = text;
    if (atEnd) log.scrollTop = log.scrollHeight;
  }
}

export function pushButton(run: () => void): HTMLButtonElement {
  return deskButton("upload", "", run, "dk-btn dk-push");
}

export function drawPush(button: HTMLButtonElement, desk: DeskLive): void {
  const { label, title, n } = desk.pushKind();
  put(button.querySelector("span")!, label);
  button.title = title;
  button.classList.toggle("primary", n > 0);
  button.disabled = !desk.live.ready || desk.live.busy;
}

export function openPull(desk: DeskLive, anchor: HTMLElement): void {
  const pull = (scope: PullScope) => () => openPullDialog(desk.live, scope);
  openMenu(anchor, [
    { label: t(desk.ed.state().selection ? "lv_pullSelection" : "lv_pullVisible"), icon: "region", run: pull("viewport") },
    { label: t("lv_pullOneArea"), icon: "map", run: pull("ruin_area") },
    { label: t("lv_pullAround"), icon: "user", run: pull("around_player") },
    { label: t("lv_pullAll"), icon: "full", run: pull("full_z") },
  ], { width: 220 });
}

function joinName(url: string): string {
  try {
    return new URL(buildLiveClientUrl(url)).searchParams.get("player") ?? "";
  } catch {
    return "";
  }
}

function name(node: HTMLElement, text: string): void {
  if (node.title === text) return;
  node.title = text;
  node.setAttribute("aria-label", text);
}
