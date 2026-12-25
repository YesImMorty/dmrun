import type { Context } from "../context";
import type { ServerStatus } from "../server-state";
import type { Hot, Instance } from "../types";
import { action, btn, el, host, muted, row, run, scoped, t } from "../tools-host";
import type { ConsoleParts } from "../views/console";
import { incidentsPart } from "../views/blackbox";
import { backupsPart, playersPart, profilerPart, snapshotRow, variablesPart } from "../views/live-ops";
import { roundParts } from "../views/rounds";
import type { ConfigName } from "../views/settings";
import { icon } from "./icons";
import { locked } from "./server-choice";
import type { ServerEdits } from "./server-settings";

interface PanesOptions {
  ctx: Context;
  instance: Instance;
  path: string;
  edits: ServerEdits;
  game: () => string;
  onHot: (status?: Hot) => void;
}
interface Pane {
  id: string;
  icon: string;
  /** Everything here comes from the running game */
  live?: boolean;
  count?: number;
  build: (signal: AbortSignal) => HTMLElement;
}

const chosen = new Map<string, string>();

export function serverPanes({ ctx, instance, path, edits, game, onHot }: PanesOptions) {
  const { can, signal } = ctx, { consoleView, configEditor, configNames, listConfigs } = host.services;
  const row1 = el("div", "dk-srv-tablist"), tools = el("div", "dk-srv-tools");
  row1.setAttribute("role", "tablist");
  const tabs = el("div", "dk-srv-tabs", row1, tools), body = el("div", "dk-srv-body");
  const output = el("div", "dk-srv-pane dk-srv-console");
  let consoleTools: HTMLElement[] = [], charts: HTMLElement | undefined;
  const panes: Pane[] = [
    { id: "console", icon: "terminal", build: () => output },
    ...(can("view_players") || can("inspect_vv") ? [{ id: "players", icon: "players", live: true, build: players }] : []),
    { id: "profiler", icon: "pulse", live: true, build: profiler },
    { id: "incidents", icon: "warning", live: true, build: incidents },
    { id: "recordings", icon: "film", live: true, build: recordings },
    { id: "round", icon: "clock", live: true, build: round },
    ...(can("read_configs") ? [{ id: "files", icon: "file", build: files }] : []),
  ];
  const made = new Map<string, HTMLElement>(), off = el("p", "dk-empty", t("srv_off"));
  let active = panes.find(({ id }) => id === chosen.get(instance.id)) ?? panes[0];
  let gameLife: AbortController | undefined, rounds: ReturnType<typeof roundParts> | undefined, link = "", drawn = "";
  let fresh: ServerStatus["fresh"], open = "", drawFiles = drawTabs;
  const configs = can("read_configs") ? listConfigs(path, signal) : undefined;
  body.append(output, off);

  run(() => consoleView(instance, path, output, signal, placeConsole));
  configs?.then(countFiles, () => {});
  return { tabs, body, update, filesChanged: () => drawFiles() };

  function update(shown: Instance | undefined, status: ServerStatus) {
    const running = shown?.runtime.state === "running";
    fresh = status.fresh;
    if (gameLife && (link !== game() || shown && !running)) stopGame();
    if (running && !gameLife) startGame();
    count("players", running ? fresh?.players : undefined);
    if (rounds && shown && !locked(status) && (active.id === "recordings" || active.id === "round")) rounds.update(fresh);
    if (shown) off.textContent = t(status.review ? "interrupted" : /stopped|crashed/.test(shown.runtime.state) ? "srv_off" : shown.runtime.state);
    if (row1.inert === !!shown) row1.inert = !shown;
    body.inert = !shown || locked(status) && active.id !== "console";
    drawTabs();
    drawBody();
  }

  function startGame() {
    gameLife = scoped(signal);
    link = game();
    for (const id of ["incidents", "recordings"]) make(panes.find((pane) => pane.id === id)!);
    rounds?.update(fresh);
  }

  function stopGame() {
    gameLife!.abort();
    gameLife = rounds = undefined;
    onHot();
    for (const pane of panes) {
      if (!pane.live) continue;
      made.get(pane.id)?.remove();
      made.delete(pane.id);
      pane.count = undefined;
    }
  }

  function make(pane: Pane) {
    if (made.has(pane.id) || pane.live && !gameLife) return;
    const root = pane.build(pane.live ? gameLife!.signal : signal);
    root.hidden = true;
    made.set(pane.id, root);
    body.append(root);
  }

  function show(pane: Pane) {
    active = pane;
    chosen.set(instance.id, pane.id);
    drawTabs();
    drawBody();
    if (pane.id === "recordings" || pane.id === "round") rounds?.update(fresh);
  }

  function drawTabs() {
    const next = JSON.stringify([active.id, panes.map((pane) => pane.count), edits.files.size]);
    if (next === drawn) return;
    drawn = next;
    const focused = row1.contains(document.activeElement);
    row1.replaceChildren(...panes.map((pane) => {
      const button = el("button", "dk-srv-tab", icon(pane.icon, 14), el("span", "", t(label(pane.id))),
        pane.count !== undefined && el("span", "dk-count", pane.count), pane.id === "files" && edits.files.size > 0 && icon("pick", 12));
      button.type = "button";
      button.setAttribute("role", "tab");
      button.setAttribute("aria-selected", String(pane === active));
      button.title = t(label(pane.id));
      button.onclick = () => show(pane);
      return button;
    }));
    if (focused) row1.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  }

  function label(id: string) {
    return "srv_tab_" + (id === "profiler" && !can("use_profiler") ? "charts" : id);
  }

  function drawBody() {
    make(active);
    for (const [id, root] of made) root.hidden = id !== active.id;
    output.hidden = active.id !== "console";
    off.hidden = made.has(active.id);
    const wanted = active.id === "console" ? consoleTools : [];
    if (tools.firstChild !== (wanted[0] ?? null)) tools.replaceChildren(...wanted);
    tools.hidden = !wanted.length;
  }

  function count(id: string, value?: number) {
    const pane = panes.find((item) => item.id === id);
    if (pane) pane.count = value;
  }

  function counted(id: string) {
    return (value?: number) => {
      if (!gameLife) return;
      count(id, value);
      drawTabs();
    };
  }

  function placeConsole({ connection, filter, levelFilter, search, pause, copyAll, clear, metrics, output: lines }: ConsoleParts) {
    charts = metrics;
    const named = (list: HTMLSelectElement, key: string, all: string) => {
      list.options[0].text = t(all);
      list.setAttribute("aria-label", t(key));
      list.title = t(key);
      return list;
    };
    const hold = proxy("pause", "pause", pause), field = el("label", "dk-in", icon("search", 14), search);
    const click = hold.onclick!;
    hold.onclick = (e) => {
      click.call(hold, e);
      const paused = pause.classList.contains("selected");
      hold.setAttribute("aria-pressed", String(paused));
      hold.title = t(paused ? "resume" : "pause");
    };
    search.placeholder = t("srv_filter");
    search.setAttribute("aria-label", search.placeholder);
    consoleTools = [
      connection, named(filter, "stream", "srv_allStreams"), named(levelFilter, "levelFilter", "srv_allLevels"),
      field, hold, proxy("copy", "copyLogs", copyAll), proxy("trash", "srv_clear", clear),
    ];
    output.append(lines);
    drawBody();
  }

  function players(life: AbortSignal) {
    const variables = can("inspect_vv") ? variablesPart(path, life, can("edit_vv")) : undefined;
    const root = el("div", "dk-srv-pane dk-srv-split");
    if (can("view_players")) {
      const heads = ["srv_player", "srv_character", "srv_place", "srv_type"].map((key) => el("span", "", t(key)));
      const { search, list, refresh } = playersPart(path, life, ({ player, mobId, pos }) => {
        const key = String(player.key || player.ckey || "-");
        const item = el("div", "dk-player", el("b", "dk-cut", key), el("span", "dk-cut", player.mob_name ?? ""),
          el("span", "mono", pos.replace(/[()]/g, "")), el("span", "dk-cut mono", player.mob_type ?? ""),
          variables && mobId > 0 && action(t("srv_variables"), () => variables.load(mobId), "dk-btn"));
        item.title = [key, player.ckey !== player.key && player.ckey, player.mob_name, player.mob_type].filter(Boolean).join("\n");
        return item;
      }, () => {});
      root.append(el("section", "dk-srv-col", bar("srv_tab_players", el("label", "dk-in", icon("search", 14), search), again(refresh)),
        el("div", "dk-player dk-player-head", ...heads), list));
    }
    if (variables) root.append(el("section", "dk-srv-col", bar("srv_live"), variables.controls, variables.result));
    return root;
  }

  function profiler(life: AbortSignal) {
    const root = el("div", "dk-srv-pane dk-srv-scroll", el("section", "dk-srv-part", charts));
    if (can("use_profiler")) {
      const { status, refresh, limits, buttons, result } = profilerPart(instance, path, life);
      root.append(el("section", "dk-srv-part", bar("srv_tab_profiler", status, again(refresh)), limits, buttons, result));
    }
    return root;
  }

  function incidents(life: AbortSignal) {
    const { capture, refresh, list, details } = incidentsPart(path, life, counted("incidents"));
    return el("div", "dk-srv-pane dk-srv-scroll", el("section", "dk-srv-part",
      bar("srv_tab_incidents", can("capture_incidents") && capture, again(refresh)), list, details));
  }

  function recordings(life: AbortSignal) {
    const { recording, storage, archives, refresh } = shared(life);
    return el("div", "dk-srv-pane dk-srv-scroll", el("section", "dk-srv-part", recording, storage),
      el("section", "dk-srv-part", bar("archives", again(refresh)), archives));
  }

  function round(life: AbortSignal) {
    const { standby, hotReload: { state, metrics, hint, errors, buttons } } = shared(life);
    const root = el("div", "dk-srv-pane dk-srv-scroll", el("section", "dk-srv-part", bar("srv_nextRound"), standby));
    if (can("operate_instance")) root.append(el("section", "dk-srv-part", bar("srv_snapshot"), snapshotRow(path, life)));
    if (can("manage_hot_reload")) root.append(el("section", "dk-srv-part", bar("hot"), row(state, metrics), hint, row(...buttons), errors));
    return root;
  }

  function shared(life: AbortSignal) {
    return rounds ??= roundParts(path, game(), life, {
      instance, embedded: ctx.embedded, can, onArchives: counted("recordings"), onHot,
    });
  }

  function files() {
    const names = el("div", "dk-list"), editor = el("div", "dk-srv-editor"), root = el("div", "dk-srv-pane dk-srv-files");
    const backups = backupsPart(path, signal, can("edit_configs"), () => {});
    root.append(el("section", "dk-srv-col", bar("srv_tab_files"), names, bar("srv_backups", again(backups.refresh)), backups.list), editor);
    run(async () => {
      const list = await configs!.catch(() => listConfigs(path, signal)), { body: form, load } = configEditor(ctx, path, list, signal, edits.files);
      open ||= configNames(list).find((name) => edits.files.has(name)) ?? configNames(list)[0];
      const redraw = () => names.replaceChildren(...configNames(list).map((name) => {
        const known = list.some((file) => file.path === name && file.exists !== false);
        const item = el("button", "dk-li dk-file" + (name === open ? " on" : ""), icon("file", 14), el("span", "dk-cut", name),
          edits.files.has(name) ? icon("pick", 12) : !known && el("span", "dk-note", t("srv_notThere")));
        item.type = "button";
        item.title = name;
        item.setAttribute("aria-current", String(name === open));
        item.onclick = () => {
          open = name;
          redraw();
          run(() => load(name));
        };
        return item;
      }));
      editor.append(form);
      redraw();
      drawFiles = () => {
        redraw();
        countFiles(list);
      };
      await load(open);
    });
    return root;
  }

  function countFiles(list: ConfigName[]) {
    count("files", list.filter((file) => file.exists !== false).length);
    drawTabs();
  }
}

function bar(title: string, ...items: (HTMLElement | false)[]) {
  return el("header", "dk-srv-sub", el("h2", "", t(title)), ...items);
}

function again(refresh: () => unknown) {
  return iconAction("refresh", "refresh", refresh);
}

function proxy(name: string, title: string, target: HTMLButtonElement) {
  return iconAction(name, title, () => target.click());
}

function iconAction(name: string, title: string, act: () => unknown) {
  const button = action("", act, "dk-ib");
  button.append(icon(name, 14));
  button.title = t(title);
  button.setAttribute("aria-label", button.title);
  return button;
}
