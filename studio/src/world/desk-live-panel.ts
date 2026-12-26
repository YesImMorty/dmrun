import { el, input, t, toast } from "../tools-host";
import { deskButton, deskIcon } from "../desk/buttons";
import { icon } from "../desk/icons";
import { type MenuItem, openMenu, toggles } from "../desk/menu";
import { foldSection, type SectionState } from "../desk/section";
import { isLongText, longText, valueControl, valueLine } from "../desk/values";
import { type DeskLive, put } from "./desk-live";
import { drawPush, openPull, pushButton } from "./desk-live-game";
import { deskThumb } from "./desk-look";
import { dmText, readText } from "./dm-text";
import { type LiveClientInfo, type LiveVvAtomSummary, type LiveVvVarEntry } from "./live-api";
import { inferAtomKind, makePrefab, setPrefabVar } from "./map-doc";

const SHOWN_VARIABLES = 60;
type Slot = "notices" | "tile" | "object" | "values" | "players" | "checkpoints";

/** The running game in the right dock */
export class LivePanel {
  private find = input("", "search");
  private findRow = el("div", "dk-insp-find", el("label", "dk-in", icon("search", 14), this.find));
  private slots: Record<Slot, HTMLElement> = {
    notices: el("div", "dk-live-notes"), tile: el("div"), object: el("div"), values: el("div"), players: el("div"), checkpoints: el("div"),
  };
  private keys: Partial<Record<Slot, string>> = {};
  private scroller = el(
    "div", "dk-insp-scroll", this.slots.notices, this.slots.tile, this.slots.object, this.findRow, this.slots.values, this.slots.players,
    this.slots.checkpoints,
  );
  private empty = el("div", "dk-live-empty");
  private emptyKey = "";
  private name = el("b", "dk-cut");
  private map = el("span", "dk-note dk-cut");
  private endIcon = "";
  private end = deskButton("", "", () => void this.desk.live.stop());
  private pull = deskButton("download", "", () => {});
  private push = pushButton(() => void this.desk.push());
  private show = deskIcon("monitor", "", () => this.desk.showGameView(true));
  private tools = el("div", "dk-row dk-live-tools", this.pull, this.push, el("span", "dk-gap"), this.show);
  private foot = el(
    "footer", "dk-live-foot", this.tools, el("div", "dk-row", icon("server"), this.name, this.map, el("span", "dk-gap"), this.end),
  );
  private checkpoint = input("", "text");
  private showAll = false;
  private drawnObject = "";
  private defaults: { path: string; of: Record<string, string> } = { path: "", of: {} };
  readonly root = el("div", "wb-insp-panel dk-insp dk-live", this.empty, this.scroller, this.foot);
  private sections: SectionState;

  constructor(private desk: DeskLive) {
    const bridge = desk.ed.desk;
    this.sections = {
      sections: () => bridge.layout.sections,
      onSection: (key, open) => bridge.saveLayout({ sections: { ...bridge.layout.sections, [key]: open } }),
    };
    this.find.oninput = () => this.drawValues();
    this.checkpoint.spellcheck = false;
    this.checkpoint.onkeydown = (e) => {
      if (e.key === "Enter") void this.saveCheckpoint();
    };
    toggles(this.pull, () => openPull(desk, this.pull));
  }

  relabel(): void {
    this.keys = {};
    this.emptyKey = "";
    this.find.placeholder = t("lv_find");
    this.find.setAttribute("aria-label", t("lv_find"));
    this.checkpoint.setAttribute("aria-label", t("lv_newCheckpoint"));
    put(this.pull.querySelector("span")!, t("lv_pull"));
    this.pull.title = t("lv_pullTip");
    this.show.title = t("lv_showGame");
    this.show.setAttribute("aria-label", this.show.title);
  }

  draw(): void {
    const { live } = this.desk, there = live.ready || live.lost;
    this.scroller.hidden = !there;
    this.empty.hidden = there;
    this.foot.hidden = live.phase === "idle" || live.phase === "error";
    if (!there) this.drawEmpty();
    else {
      this.drawNotices();
      this.drawTile();
      this.drawObject();
      this.drawPlayers();
      this.drawCheckpoints();
    }
    if (!this.foot.hidden) this.drawFoot();
  }

  askForPlayer(): void {
    this.sections.onSection("livePlayers", true);
    this.keys.players = "";
    this.draw();
    this.slots.players.querySelector<HTMLElement>(".dk-pick-player")?.focus();
  }

  /** False when it looks as it did before */
  private changed(slot: Slot, ...parts: unknown[]): boolean {
    const key = JSON.stringify(parts);
    if (this.keys[slot] === key) return false;
    this.keys[slot] = key;
    return true;
  }

  private section(key: string, title: string, note: string, body: () => HTMLElement[], actions: HTMLElement[] = [], open = true): HTMLElement {
    return foldSection(this.sections, key, title, note, body, actions, open);
  }

  private drawEmpty(): void {
    const { desk } = this, { live } = desk;
    const key = [live.phase, live.error, desk.isTest].join("|");
    if (key !== this.emptyKey) {
      this.emptyKey = key;
      const go = deskButton("play", t("dk_goLive"), () => desk.ed.act.goLive(), "dk-btn primary");
      const again = deskButton("refresh", t("lv_again"), () => desk.retry(again), "dk-btn primary");
      this.empty.replaceChildren(...live.phase === "idle" ? [el("p", "", t("lv_idle")), go]
        : live.phase === "error" ? [el("b"), el("p", "dk-game-error", live.error), el("div", "dk-row", again, deskButton("", t("lv_close"), () => desk.closeFailed()))]
        : [el("b")]);
    }
    const state = this.empty.querySelector("b");
    if (state) put(state, desk.stateText);
  }

  private drawNotices(): void {
    const { desk } = this, { live } = desk, relation = live.relation();
    const [file] = live.mapFiles, frozen = live.attached && live.paused && live.pauseKnown;
    if (!this.changed("notices", desk.silent, live.lost, relation, desk.itsMap, frozen, live.busy, live.pauseKnown)) return;
    const notes: HTMLElement[] = [];
    const note = (text: string, button?: HTMLElement) => notes.push(el("div", "dk-live-note", el("span", "", text), button ?? null));
    if (desk.silent) note(`${t("lv_silent")}. ${t("lv_silentHelp")}`);
    else if (live.lost) note(`${t("lv_lost")}. ${t("lv_lostHelp")}`);
    if (frozen) note(t("lv_frozen"), this.button("play", "lv_play", () => live.togglePause()));
    if (relation === "other") {
      note(t("lv_otherMap", { map: desk.itsMap }), file ? this.button("map", "", () => live.openServerMap(), t("lv_showMap", { map: desk.itsMap })) : undefined);
    } else if (relation === "unknown" && live.pauseKnown) {
      note(t("lv_runsUnknown"));
    }
    this.slots.notices.replaceChildren(...notes);
  }

  private button(picture: string, key: string, run: () => unknown, text = t(key)): HTMLButtonElement {
    const button = deskButton(picture, text, () => void run());
    button.disabled = this.desk.live.busy;
    return button;
  }

  private drawTile(): void {
    const { desk } = this, { live, ed } = desk, { tile } = live, other = live.relation() === "other", { brush } = ed.state();
    const at = tile && live.toLive(tile.x, tile.y, tile.z);
    const lacks = live.missing.has("objects");
    this.slots.tile.hidden = other;
    this.slots.tile.classList.toggle("is-waiting", live.tileLoading);
    if (live.tileLoading && live.atoms.length) return;
    const atoms = live.atoms.map(({ id, name, path, type, icon_state, dir }) => [id, name, path ?? type, icon_state, dir]);
    if (!this.changed("tile", other, at, atoms, live.tileError, live.objectId, lacks, live.tileLoading, brush.path, live.space.maxZ, live.lost)) return;
    const refresh = deskIcon("refresh", t("lv_refresh"), () => tile && void live.inspectTile(tile.x, tile.y, tile.z));
    const spawn = deskIcon("plus", t("lv_spawn", { name: ed.state().index?.types[brush.path]?.name || brush.path }), () => void live.spawnBrush());
    refresh.disabled = !tile || !live.ready;
    spawn.disabled = refresh.disabled || lacks;
    const title = at ? t(live.space.maxZ > 1 ? "lv_tileZ" : "lv_tile", { ...at }) : t("lv_noTile");
    this.slots.tile.replaceChildren(this.section("liveTile", title, "", () => {
      const text = !tile ? t("lv_noTile") : lacks ? t("lv_noObjects") : live.tileError || (atoms.length ? "" : t(live.tileLoading ? "lv_loading" : "lv_emptyTile"));
      if (text) return [el("p", "dk-live-hint", text)];
      return [el("div", "dk-list", ...live.atoms.map((atom) => this.atom(atom)))];
    }, [spawn, refresh]));
  }

  private atom(atom: LiveVvAtomSummary): HTMLElement {
    const { live, ed } = this.desk, path = atom.path || atom.type || "/datum", kind = atom.kind || inferAtomKind(path);
    const id = String(atom.id), chosen = id === live.objectId, base = kind === "turf" || kind === "area";
    let prefab = makePrefab(path);
    if (atom.icon_state) prefab = setPrefabVar(prefab, "icon_state", dmText(atom.icon_state));
    if (atom.dir) prefab = setPrefabVar(prefab, "dir", String(atom.dir));
    const name = el("button", "dk-li-name", deskThumb(ed.atlas, prefab), el("span", "dk-cut", atom.name || path.split("/").at(-1) || path));
    name.type = "button";
    name.title = `${path}\n#${id}`;
    name.setAttribute("aria-pressed", String(chosen));
    name.onclick = () => void live.inspectObject(id);
    const item = el("div", "dk-li" + (chosen ? " on" : ""), name);
    if (base) item.append(el("span", "dk-note", kind));
    if (chosen) item.append(deskIcon("pick", t("dk_useAsBrush"), () => ed.act.setBrush(makePrefab(path)), 13));
    if (chosen && !base) item.append(deskIcon("trash", t("lv_delete"), () => void live.deleteObject(atom.id), 13));
    return item;
  }

  private drawObject(): void {
    const { desk } = this, { live } = desk, { object } = live;
    const hide = live.relation() === "other" || !live.objectId;
    this.slots.object.hidden = this.slots.values.hidden = this.findRow.hidden = hide;
    if (hide) return;
    if (object && this.defaults.path !== object.path) void this.loadDefaults(object.path);
    if (this.drawnObject !== live.objectId) {
      this.drawnObject = live.objectId!;
      this.showAll = false;
    }
    const mob = object && (object.kind === "mob" || object.path.startsWith("/mob"));
    const who = live.selectedClient ?? (desk.isTest && live.clients.length === 1 ? live.clients[0] : null);
    if (this.changed("object", object?.id, object?.path, who?.ckey, live.busy)) {
      const possess = mob && this.button("user", "", () => live.possess(object.id), who ? t("lv_possessAs", { who: who.key || who.ckey }) : t("lv_possess"));
      this.slots.object.replaceChildren(...object ? [el("div", "dk-live-object", el("div", "dk-path", object.path), possess || null)] : []);
    }
    this.drawValues();
  }

  private async loadDefaults(path: string): Promise<void> {
    this.defaults = { path, of: {} };
    const of = (await this.desk.ed.inspector.defaultsFor([path]))(path);
    if (!of || this.defaults.path !== path || this.desk.live.signal.aborted) return;
    this.defaults = { path, of };
    this.drawValues();
  }

  private drawValues(): void {
    const { live } = this.desk, { object } = live, query = this.find.value.trim().toLowerCase();
    if (!object || object.id !== live.objectId) {
      if (this.changed("values", "loading")) this.slots.values.replaceChildren(el("p", "dk-live-hint", t("lv_loading")));
      return;
    }
    if (!this.changed("values", object, query, this.showAll, this.defaults.path === object.path && Object.keys(this.defaults.of).length)) return;
    const focused = this.slots.values.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.var : undefined;
    const top = this.scroller.scrollTop;
    this.slots.values.replaceChildren(...this.groups(object.id, object.vars, query));
    this.scroller.scrollTop = top;
    if (focused) this.slots.values.querySelector<HTMLElement>(`[data-var="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
  }

  private groups(id: string, all: LiveVvVarEntry[], query: string): HTMLElement[] {
    const lines = (list: LiveVvVarEntry[]) => list.map((entry) => this.variable(id, entry));
    const some = (list: LiveVvVarEntry[]) => {
      const rest = list.length - SHOWN_VARIABLES;
      if (this.showAll || rest <= 0) return lines(list);
      return [...lines(list.slice(0, SHOWN_VARIABLES)), deskButton("", t("lv_showAll", { n: rest }), () => {
        this.showAll = true;
        this.drawValues();
      })];
    };
    if (query) {
      const found = all.filter(({ name, value }) => `${name} ${value}`.toLowerCase().includes(query))
        .sort((a, b) => Number(b.name.toLowerCase().includes(query)) - Number(a.name.toLowerCase().includes(query)));
      return [el("div", "dk-sec", ...found.length ? some(found) : [el("p", "dk-live-hint", t("dk_nothingFound"))])];
    }
    const own = all.filter(({ isOwn }) => isOwn), rest = all.filter(({ isOwn }) => !isOwn);
    return [
      this.section("liveOwn", t("lv_own"), String(own.length), () => [...lines(own), this.addVariable(id)]),
      this.section("liveDefault", t("lv_default"), String(rest.length), () => some(rest), [], false),
    ];
  }

  private variable(id: string, { name, value, isOwn }: LiveVvVarEntry): HTMLElement {
    const { live } = this.desk, usual = this.defaults.of[name], text = readText(value);
    const save = (next: string | null) => void live.setVariable(id, name, next ?? "null");
    const reset = isOwn && usual !== undefined && usual !== value
      ? deskIcon("reset", t("lv_toDefault", { value: usual }), () => save(usual), 13) : undefined;
    if (isLongText(text) && name !== "icon_state") return longText(name, text, isOwn, save, reset);
    const line = valueLine(name, valueControl(name, value, undefined, save), isOwn);
    if (reset) line.append(reset);
    return line;
  }

  private addVariable(id: string): HTMLElement {
    const name = input("", "text"), value = input("", "text");
    name.placeholder = t("dk_variable");
    value.placeholder = t("dk_value");
    const submit = () => {
      const key = name.value.trim();
      if (!/^[A-Za-z_]\w*$/.test(key)) {
        toast(this.desk.ed.tr("invalidVarName"), true);
        name.focus();
        return;
      }
      void this.desk.live.setVariable(id, key, value.value.trim() || "null");
    };
    for (const field of [name, value]) {
      field.spellcheck = false;
      field.setAttribute("aria-label", field.placeholder);
      field.onkeydown = (e) => {
        if (e.key === "Enter") submit();
      };
    }
    return el("div", "dk-live-add", el("label", "dk-in", name), el("label", "dk-in", value), deskIcon("plus", t("lv_setVariable"), submit));
  }

  private drawPlayers(): void {
    const { desk } = this, { live } = desk, { clients, selectedClient: who } = live, lacks = live.missing.has("players");
    const other = live.relation() === "other", at = live.controlTarget();
    if (!this.changed("players", clients, live.player, live.canControl, at, lacks, live.ready, other)) return;
    this.slots.players.replaceChildren(this.section("livePlayers", t("lv_players"), clients.length ? t("lv_online", { n: clients.length }) : "", () => {
      if (lacks) return [el("p", "dk-live-hint", t("lv_noPlayerList"))];
      const pick = el("button", "dk-in dk-pick-player", icon("user", 14), el("span", "dk-cut", who ? label(who) : t(clients.length ? "lv_choosePlayer" : "lv_nobody")), icon("down", 12));
      pick.type = "button";
      pick.disabled = !clients.length;
      pick.title = who ? `${label(who)}, ${place(who)}` : "";
      toggles(pick, () => openMenu(pick, clients.map((client): MenuItem => ({
        label: label(client), note: place(client), on: client === who, run: () => {
          live.player = client.ckey;
          desk.draw();
        },
      })), { width: 290, ...(clients.length > 8 ? { search: t("dk_search") } : {}) }));
      const actor = who ? label(who) : clients[0] ? label(clients[0]) : "";
      const act = (picture: string, key: "teleport" | "ghost" | "human") => {
        const button = this.button(picture, "lv_" + key, () => live.control(key));
        button.disabled = !live.canControl || !live.ready || other;
        button.title = live.canControl && actor ? t("lv_actionAt", { action: t("lv_" + key), who: actor, x: at.x, y: at.y }) : t("lv_" + key);
        return button;
      };
      const locate = this.button("target", "lv_locate", () => live.locate());
      locate.disabled = !who || !live.ready || other;
      return [pick, el("div", "dk-live-acts", locate, act("swap", "teleport"), act("ghost", "ghost"), act("user", "human"))];
    }, [deskIcon("refresh", t("lv_refresh"), () => void live.refreshClients(true))]));
  }

  private drawCheckpoints(): void {
    const { live } = this.desk;
    this.checkpoint.placeholder = `pre-test-${live.nextSnapshot}`;
    if (!this.changed("checkpoints", live.snapshots, live.busy, live.ready)) return;
    const focused = document.activeElement === this.checkpoint;
    this.slots.checkpoints.replaceChildren(this.section("liveCheckpoints", t("lv_checkpoints"), String(live.snapshots.length || ""), () => {
      const save = this.button("", "lv_save", () => this.saveCheckpoint());
      const off = live.busy || !live.ready;
      save.disabled = off;
      return [
        el("div", "dk-row dk-live-new", el("label", "dk-in", this.checkpoint), save),
        live.snapshots.length ? el("div", "dk-list", ...live.snapshots.map((name) => {
          const rewind = deskIcon("reset", t("lv_rewindTo", { name }), () => void live.rewind(name), 13);
          rewind.disabled = off;
          return el("div", "dk-li", el("span", "dk-li-name dk-cut", icon("clock", 13), el("span", "dk-cut", name)), rewind);
        })) : el("p", "dk-live-hint", t("lv_noCheckpoints")),
      ];
    }));
    if (focused) this.checkpoint.focus({ preventScroll: true });
  }

  private async saveCheckpoint(): Promise<void> {
    if (await this.desk.saveCheckpoint(this.checkpoint.value)) this.checkpoint.value = "";
  }

  private drawFoot(): void {
    const { desk } = this, { live } = desk;
    put(this.name, desk.serverName);
    put(this.map, [desk.itsMap, live.space.maxZ > 1 && live.ready ? t("lv_levels", { n: live.space.maxZ }) : ""].filter(Boolean).join(", "));
    this.name.title = desk.serverName;
    this.map.title = live.mapFiles.join("\n");
    put(this.end.querySelector("span")!, t(desk.isTest ? "lv_stop" : "lv_detach"));
    const picture = desk.isTest ? "stop" : "unlink";
    if (this.endIcon !== picture) {
      this.endIcon = picture;
      this.end.querySelector("svg")?.remove();
      this.end.prepend(icon(picture, 14));
    }
    this.end.title = t(desk.isTest ? "lv_stopTest" : "lv_detachTip");
    this.end.disabled = live.stopping;
    this.tools.hidden = desk.ed.desk.layout.gameView || !live.ready;
    this.pull.disabled = live.busy;
    if (!this.tools.hidden) drawPush(this.push, desk);
  }
}

function label({ key, ckey }: LiveClientInfo): string {
  return key || ckey;
}

function place({ mob_name, x, y, z }: LiveClientInfo): string {
  return [mob_name, typeof x === "number" && `${x}, ${y}, Z ${z}`].filter(Boolean).join(", ");
}
