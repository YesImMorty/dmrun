import type { Context } from "../context";
import type { WorkbenchScript } from "../load-tools";
import { LOCALE_NAMES, LOCALES, type Locale } from "../i18n";
import { serverStatus } from "../server-state";
import { toolsMessages } from "../tools-messages";
import {
  addMessages, api, confirmModal, el, field, host, input, poll, run, select, t, toast, withBridgeToken,
} from "../tools-host";
import type { Instance } from "../types";
import { DraftStore, tabStorage } from "../world/drafts";
import type { Crop } from "../world/model";
import { shared } from "../sprites/shared";
import type { DeskApp, DeskBridge, DeskShell, MapSide, MapTab, SpriteSide, ThemeMode } from "./app";
import { askClose } from "./close-ask";
import { accessPage } from "./access-page";
import { assetPage } from "./asset-pages";
import { developerPage } from "./developer-page";
import { icon } from "./icons";
import { KEY_PRESETS, type KeyName, keyLabel, parseKeys } from "./keys";
import { clampSize, defaultLayout, fitLayout, type Layout, LIMITS, type ListId, parseLayout } from "./layout";
import { closeMenus, type MenuItem, openMenu, openPanel, toggles } from "./menu";
import { liveMessages } from "./live-messages";
import { deskMessages } from "./messages";
import { overviewPage } from "./overview-page";
import { pageMessages } from "./page-messages";
import { sash } from "./sash";
import { serverPage, type ServerDesk } from "./server";
import { serverTone } from "./server-choice";
import { clearLastSync } from "./server-dock";
import { serverMessages } from "./server-messages";
import { ServerEdits } from "./server-settings";
import { type Tab, type TabKind, TabList, tabView, viewTab } from "./tabs";

declare const __DESK_CSS_VER__: string | undefined;

addMessages(toolsMessages);
addMessages(deskMessages);
addMessages(serverMessages);
addMessages(liveMessages);
addMessages(pageMessages);

const KIND: Record<TabKind, { icon: string; label: string }> = {
  map: { icon: "map", label: "dk_map" },
  dmi: { icon: "image", label: "dk_sprites" },
  gags: { icon: "palette", label: "dk_gags" },
  dmm: { icon: "region", label: "dk_regions" },
  overview: { icon: "home", label: "dk_overviewPage" },
  operator: { icon: "server", label: "dk_servers" },
  developer: { icon: "code", label: "dk_developer" },
  access: { icon: "access", label: "dk_access" },
};
const PAGES: Partial<Record<TabKind, (ctx: Context) => void>> = {
  overview: overviewPage,
  developer: developerPage,
  access: accessPage,
  gags: (ctx) => assetPage(ctx, "gags"),
  dmm: (ctx) => assetPage(ctx, "dmm"),
};
const LISTS: { id: ListId; icon: string }[] = [
  { id: "problems", icon: "warning" },
  { id: "search", icon: "search" },
  { id: "console", icon: "terminal" },
];

// Outlives a switch of the style under the same session, cleared on sign-out or token change
const edits = new Map<string, { scope: string; session: number; edits: ServerEdits }>();
let editsScope = "", editsSession = -1;
const authScope = () => api.demo ? "demo" : "live:" + (api.token ?? "");

(host as WorkbenchScript).desk = { open };

export const desk = { open };

function open(app: DeskApp): DeskShell {
  const life = new AbortController(), { signal } = life;
  let layout = parseLayout(app.preference("desk_layout"));
  let keys = parseKeys(app.preference("desk_keys"));
  const tabs = TabList.parse(app.preference("desk_tabs"));
  let side: MapSide | undefined, sprite: SpriteSide | undefined, createSprite = false;
  let mapLife: AbortController | undefined, mapSession = -1, mapCrop: Crop | undefined;
  let mapWanted: { id: string; close?: boolean } | undefined;
  let consoleLife: AbortController | undefined, consoleSession = -1;
  const isReady = (stateStatus: string) => stateStatus === "online" || stateStatus === "demo";
  let savedTabs = "";
  let servers: Instance[] = [], listed: Instance[] | undefined, reachable = true, serverSession = api.session;
  let shownLanguage = document.documentElement.lang;
  syncSession();

  const project = el("button", "dk-project"), tabRow = el("div", "dk-tabs");
  const add = iconButton("plus", "dk_newTab"), find = el("button", "dk-find");
  const live = el("div", "dk-slot"), history = el("div", "dk-slot"), save = el("div", "dk-slot");
  const settings = iconButton("gear", "dk_settings"), account = iconButton("user", "dk_account");
  project.type = find.type = "button";
  tabRow.setAttribute("role", "tablist");
  const top = el("div", "dk-top", project, tabRow, add, el("span", "dk-gap"), live, find, history, save, settings, account);
  const mapHost = el("div", "dk-map-host");
  const lists = el("section", "dk-lists");
  const listSash = sash("row", () => fit().bottom, (value) => saveLayout({ bottom: clampSize("bottom", value) }), () => showList(null));
  const status = el("footer", "dk-status"), statusLists = el("div", "dk-status-lists"), statusMap = el("div", "dk-slot dk-status-map");
  const sampled = el("span", "dk-sampled");
  status.append(statusLists, el("span", "dk-gap"), statusMap);
  const root = el("div", "dk");

  toggles(project, () => side && openMenu(project, side.projectMenu(), { width: 300 }));
  toggles(add, () => openMenu(add, addItems()));
  toggles(find, openFinder);
  toggles(settings, openSettings);
  account.onclick = () => app.unlock();

  const bridge: DeskBridge = {
    get onMap() { return shell.onMap; },
    get layout() { return layout; },
    get keys() { return keys; },
    saveLayout,
    resetLayout,
    fit: applyLayout,
    attach(next, mapSignal) {
      side = next;
      mapSignal.addEventListener("abort", () => {
        if (side !== next) return;
        side = undefined;
        draw();
      }, { once: true });
      if (mapCrop) next.openMap(mapCrop);
      else if (mapWanted) mapWanted.close ? next.closeMap(mapWanted.id) : next.showMap(mapWanted.id);
      mapCrop = mapWanted = undefined;
      draw();
    },
    attachSprite(next, pageSignal) {
      sprite = next;
      pageSignal.addEventListener("abort", () => {
        if (sprite === next) sprite = undefined;
      }, { once: true });
      draw();
    },
    maps: () => side?.maps() ?? storedMaps(),
    changed: drawMapState,
    showList,
    openSprite: (path) => activate(tabs.show("dmi", path)),
    showMap: () => activate(tabs.show("map")),
  };

  const serverDesk: ServerDesk = {
    get layout() { return layout; },
    saveLayout,
    edits: serverEdits,
    changed: drawTabs,
    editLive,
    sampled(items, note) {
      if (!isReady(app.state().status)) return;
      reachable = !!items;
      sampled.textContent = note;
      if (items) servers = items;
      drawTabs();
    },
  };

  const shell: DeskShell = {
    get onMap() {
      const { view, tool, status } = app.state();
      return viewTab(view, tool) === "map" && (status === "online" || status === "demo") && app.canView("atelier");
    },
    sync() {
      syncSession();
      const { status } = app.state();
      if (status === "locked") closeMenus();
      if (mapLife && (status === "connecting" || status === "locked" || mapSession !== api.session)) dropMap();
      if (consoleLife && (!isReady(status) || consoleSession !== api.session)) dropConsole();
      const returning = mapHost.hidden && shell.onMap;
      mapHost.hidden = !shell.onMap;
      app.main.hidden = shell.onMap;
      if (side && returning) window.dispatchEvent(new CustomEvent("dmrun-desk-layout"));
      if (shownLanguage !== document.documentElement.lang) {
        shownLanguage = document.documentElement.lang;
        if (side && !shell.onMap) window.dispatchEvent(new CustomEvent("dmrun-studio-lang-changed"));
      }
      applyLayout();
      draw();
    },
    page() {
      const { view, tool, selected } = app.state();
      const tab = view === "operator" ? tabs.showServer(selected || undefined) : tabs.show(viewTab(view, tool));
      rememberTabs();
      drawTabs();
      const page = { path: tab.path, create: createSprite, opened: (path: string) => rename(tab, path), openMap };
      createSprite = false;
      if (view === "operator") {
        sampled.textContent = "";
        return { host: app.main, ctx: { desk: page }, view: (ctx) => serverPage({ ...ctx, instances: servers }, serverDesk) };
      }
      if (tab.kind !== "map") return { host: app.main, ctx: { initialTool: tabView(tab.kind).tool, desk: page }, view: PAGES[tab.kind] };
      if (mapLife) return null;
      mapLife = new AbortController();
      mapSession = api.session;
      return { host: mapHost, ctx: { signal: mapLife.signal, initialTool: "world", desk: page } satisfies Partial<Context> };
    },
    leave() {
      return maySkip(servers.filter(({ id }) => unsaved(id)));
    },
    forget() {
      edits.clear();
      clearLastSync();
      shared.sprites?.clear();
      servers = [];
      listed = undefined;
      sampled.textContent = "";
      delete document.documentElement.dataset.pendingLiveInstance;
      closeMenus();
    },
    close() {
      if (openMaps(bridge.maps()) > 1) toast(t("dk_otherMapsKept"));
      closeMenus();
      dropMap();
      life.abort();
      dropConsole();
      api.desk = undefined;
      delete document.documentElement.dataset.style;
      document.documentElement.style.removeProperty("--dk-right");
      app.main.hidden = false;
      root.before(app.banner, app.main);
      root.remove();
    },
  };

  loadStyles();
  document.documentElement.dataset.style = "flat";
  app.main.before(root);
  root.append(top, app.banner, el("div", "dk-body", mapHost, app.main), listSash, lists, status);
  api.desk = bridge;
  window.addEventListener("resize", applyLayout, { signal });
  window.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
      e.preventDefault();
      openFinder();
    }
  }, { signal });
  window.addEventListener("beforeunload", (e) => {
    if (app.state().status === "locked") return;
    const scope = authScope(), session = api.session;
    if ([...edits.values()].some((entry) => entry.scope === scope && entry.session === session && entry.edits.unsaved) || shared.sprites?.anyUnsaved) {
      e.preventDefault();
    }
  }, { signal });
  poll(signal, 5000, sampleServers);
  // Edits made in the default style get a tab, or nobody would see that they are there
  tabs.keepFiles("dmi", shared.sprites?.unsaved ?? []);
  if (!location.hash && !new URLSearchParams(location.search).has("persona")) {
    const { view, tool } = tabView(tabs.active.kind);
    if (app.state().view === "overview") app.open(view, tool, tabs.active.server);
  } else if (app.state().view === "operator" && !app.state().selected && tabs.active.server) {
    app.open("operator", undefined, tabs.active.server);
  } else if (app.state().view === "atelier" && !app.state().tool && app.state().status === "connecting") {
    // The address does not say which editor was open
    const { view, tool } = tabView(tabs.active.kind);
    if (view === "atelier") app.open(view, tool);
  }
  applyLayout();
  return shell;

  function activate(tab: Tab) {
    tabs.active = tab;
    const { view, tool } = tabView(tab.kind);
    app.open(view, tool, tab.server);
  }

  function rename(tab: Tab, path: string) {
    if (tab.path === path) return;
    tab.path = path;
    rememberTabs();
    drawTabs();
  }

  function pick(tab: Tab) {
    if (tab.map !== undefined) {
      if (side) side.showMap(tab.map);
      else mapWanted = { id: tab.map };
    }
    activate(tab);
  }

  function closeTab(tab: Tab) {
    if (tab.map !== undefined) {
      if (side) side.closeMap(tab.map);
      else {
        mapWanted = { id: tab.map, close: true };
        activate(tab);
      }
      return;
    }
    if (tab.server) {
      const server = servers.find(({ id }) => id === tab.server);
      if (server && unsaved(server.id)) return run(async () => await maySkip([server]) && dropTab(tab));
    }
    if (tab.kind === "dmi" && tab.path && shared.sprites?.isUnsaved(tab.path)) return run(() => closeSprite(tab, tab.path!));
    dropTab(tab);
  }

  async function closeSprite(tab: Tab, path: string) {
    const files = shared.sprites!, file = files.get(path);
    if (!file) return dropTab(tab);
    const readonly = app.state().info.workspace_readonly;
    const answer = await askClose(path.split("/").at(-1)!, t("dk_unsaved"), t(readonly ? "dk_download" : "dk_saveAndClose"));
    if (files.get(path) !== file) return;
    if (answer === "save") {
      if (readonly) await files.download(file);
      else if (!await files.save(file) || file.doc.dirty) return;
    }
    if (answer !== "cancel") dropTab(tab);
  }

  function dropTab(tab: Tab) {
    const wasActive = tabs.active === tab;
    if (tab.kind === "dmi" && tab.path) shared.sprites?.drop(tab.path);
    tabs.close(tab);
    rememberTabs();
    if (wasActive) activate(tabs.active);
    else drawTabs();
  }

  function syncSession() {
    const scope = authScope(), session = api.session;
    if (editsSession !== -1 && (editsScope !== scope || editsSession !== session)) {
      edits.clear();
      clearLastSync();
      shared.sprites?.clear();
    }
    editsScope = scope;
    editsSession = session;
  }

  // Settings typed under one token or session are never shown under another
  function editsKey(id: string) {
    return JSON.stringify([authScope(), api.session, id]);
  }

  function serverEdits(id: string) {
    syncSession();
    const scope = authScope(), session = api.session, key = editsKey(id);
    if (!edits.has(key)) edits.set(key, { scope, session, edits: new ServerEdits() });
    return edits.get(key)!.edits;
  }

  function unsaved(id: string) {
    return edits.get(editsKey(id))?.edits.unsaved;
  }

  async function maySkip(list: Instance[]) {
    if (!list.length) return true;
    const names = list.map(({ name }) => name).join(", ");
    const sure = await confirmModal(t("srv_discardAsk", { name: names }), { danger: true, signal, confirmLabel: t("discardChanges") });
    if (sure) for (const { id } of list) edits.delete(editsKey(id));
    return sure;
  }

  async function sampleServers() {
    const { view, status } = app.state();
    if (view === "operator" || !tabs.tabs.some((tab) => tab.server) || !isReady(status)) return;
    const session = api.session;
    try {
      const items = await api.request<Instance[]>("instances", { wrap: "instances", signal });
      if (!Array.isArray(items) || session !== api.session || !isReady(app.state().status)) return;
      servers = items;
      reachable = true;
    } catch {
      if (session !== api.session || !isReady(app.state().status)) return;
      reachable = false;
    }
    drawTabs();
  }

  function can(permission: string) {
    const { principal } = app.state().info;
    return !principal || principal.permissions.includes(permission);
  }

  function syncServers() {
    const { instances, status, view } = app.state();
    if (status === "locked" || (serverSession !== api.session && !isReady(status))) {
      servers = [];
      listed = undefined;
      sampled.textContent = "";
      return;
    }
    if (!isReady(status)) return;
    if (serverSession !== api.session || instances !== listed) {
      serverSession = api.session;
      servers = listed = instances;
    }
    const known = servers.map(({ id }) => id);
    for (const tab of tabs.tabs) if (tab.server && !known.includes(tab.server)) edits.delete(editsKey(tab.server));
    if (!tabs.syncServers(known) && view === "operator") queueMicrotask(() => activate(tabs.active));
  }

  function rememberTabs() {
    const next = String(tabs);
    if (next !== savedTabs) app.preference("desk_tabs", savedTabs = next);
  }

  function openMap(crop?: Crop) {
    if (side && crop) {
      const target = side;
      bridge.showMap();
      target.openMap(crop);
      return;
    }
    mapCrop = crop;
    bridge.showMap();
  }

  // An editor that is not open yet reads the server when it starts
  function editLive(id: string) {
    document.documentElement.dataset.pendingLiveInstance = id;
    bridge.showMap();
    window.dispatchEvent(new CustomEvent("dmrun-studio-attach-instance", { detail: { instanceId: id } }));
  }

  function dropMap() {
    mapLife?.abort();
    mapLife = undefined;
    mapHost.replaceChildren();
  }

  function dropConsole() {
    consoleLife?.abort();
    consoleLife = undefined;
    consoleSession = -1;
    if (lists.querySelector(".dk-console")) lists.replaceChildren();
  }

  function saveLayout(change: Partial<Layout>) {
    layout = { ...layout, ...change };
    app.preference("desk_layout", JSON.stringify(layout));
    applyLayout();
  }

  function resetLayout() {
    layout = { ...defaultLayout(), list: layout.list };
    saveLayout({});
    window.dispatchEvent(new CustomEvent("dmrun-desk-layout"));
  }

  function fit() {
    return fitLayout(layout, innerWidth, innerHeight, shell.onMap ? side?.beside() : 0);
  }

  function applyLayout() {
    const shown = fit();
    for (const name of Object.keys(LIMITS) as (keyof typeof LIMITS)[]) root.style.setProperty(`--dk-${name}`, `${shown[name]}px`);
    document.documentElement.style.setProperty("--dk-right", `${shown.right}px`);
  }

  function showList(id: ListId | null) {
    if (layout.list !== id) saveLayout({ list: id });
    drawLists();
    side?.onList(id);
  }

  function draw() {
    project.replaceChildren(icon("folder"), el("span", "dk-cut", side?.project() || "DMRun Studio"), icon("down", 12));
    project.disabled = !side;
    find.replaceChildren(icon("search", 14), el("span", "", t("dk_findAnything")), el("kbd", "", key("palette")));
    label(add, t("dk_newTab"));
    label(settings, t("dk_settings"));
    const { info, status } = app.state();
    label(account, [t(status), info.principal && t("role_" + info.principal.role)].filter(Boolean).join(", "));
    live.replaceChildren(...onMapOnly(side?.top.live));
    const parts = sprite ?? { history: side?.top.history, save: side?.top.save, status: side?.status };
    for (const [slot, part] of [[history, parts.history], [save, parts.save], [statusMap, parts.status]] as const) {
      slot.replaceChildren(...sprite && part ? [part] : onMapOnly(part));
    }
    if (app.state().view === "operator") statusMap.replaceChildren(sampled);
    drawMapState();
    drawLists();
  }

  function onMapOnly(node?: HTMLElement) {
    return node && shell.onMap ? [node] : [];
  }

  function drawMapState() {
    drawTabs();
    const name = project.querySelector("span");
    if (name && side) name.textContent = side.project() || "DMRun Studio";
    drawStatusLists();
  }

  function drawTabs() {
    const maps = bridge.maps();
    syncServers();
    tabs.sync(maps.map((map) => map.id), maps.find((map) => map.active)?.id ?? "");
    const { status } = app.state();
    const hideServers = status === "locked" || (!isReady(status) && !servers.length);
    tabRow.replaceChildren(...tabs.tabs.filter((tab) => app.canView(tabView(tab.kind).view) && !(hideServers && tab.server)).map((tab) => {
      const kind = KIND[tab.kind], map = maps.find((item) => item.id === tab.map);
      const server = servers.find(({ id }) => id === tab.server);
      const name = map?.name || server?.name || tab.path?.split("/").at(-1) || t(kind.label);
      const button = el("button", "dk-tab-name", icon(kind.icon, 14), el("span", "dk-cut", name));
      button.type = "button";
      button.setAttribute("role", "tab");
      button.setAttribute("aria-selected", String(tab === tabs.active));
      button.title = map?.path || tab.path || name;
      button.onclick = () => pick(tab);
      const item = el("div", "dk-tab" + (tab === tabs.active ? " on" : ""), button);
      if (server) {
        const status = serverStatus(server, can), tone = reachable ? serverTone(server, status) : "lost";
        button.title = `${name}, ${t(status.review ? "interrupted" : tone === "lost" ? "outdated" : server.runtime.state)}`;
        item.append(el("span", "dk-lamp " + tone));
        if (unsaved(server.id)) {
          const mark = el("span", "dk-unsaved", icon("pick", 12));
          mark.title = t("dk_unsaved");
          item.append(mark);
        }
      }
      if (map?.live) {
        const mark = el("span", "dk-tab-live " + map.live, icon("pulse", 14));
        mark.title = t("lv_tab_ready");
        item.append(mark);
      }
      if (map?.dirty || (tab.kind === "dmi" && tab.path && shared.sprites?.isUnsaved(tab.path))) {
        const dot = el("span", "dk-dot");
        dot.title = t("dk_unsaved");
        item.append(dot);
      }
      if (tab.kind !== "map" || (map && !map.fixed)) {
        const close = iconButton("close", "dk_closeTab", 12);
        close.onclick = () => closeTab(tab);
        item.append(close);
        item.onauxclick = (e) => {
          if (e.button === 1) closeTab(tab);
        };
      }
      return item;
    }));
    tabRow.querySelector(".on")?.scrollIntoView({ block: "nearest", inline: "nearest" });
    rememberTabs();
  }

  function drawStatusLists() {
    const counts = side?.counts();
    statusLists.replaceChildren(...LISTS.filter(({ id }) => id === "console" ? app.state().view !== "operator" : side).map(({ id, icon: name }) => {
      const button = el("button", "", icon(name, 14), el("span", "", t("dk_list_" + id)));
      const count = id !== "console" && counts?.[id];
      if (count) button.append(el("span", "dk-count", count));
      button.type = "button";
      button.setAttribute("aria-pressed", String(layout.list === id));
      button.onclick = () => showList(layout.list === id ? null : id);
      return button;
    }));
  }

  function drawLists() {
    const { status, view } = app.state();
    const id = layout.list === "console" && view === "operator" ? null : layout.list;
    const consoleReady = id === "console" && isReady(status);
    const node = id === "console" ? undefined : id && side?.lists[id];
    if (!consoleReady || (consoleLife && consoleSession !== api.session)) dropConsole();
    lists.hidden = listSash.hidden = !id || (id === "console" ? !consoleReady : !node);
    if (node && lists.firstChild !== node) lists.replaceChildren(node);
    if (consoleReady && !consoleLife) drawConsole();
    drawStatusLists();
  }

  function drawConsole(wanted = app.state().selected) {
    dropConsole();
    const { instances, status } = app.state();
    if (!isReady(status)) return;
    consoleLife = new AbortController();
    consoleSession = api.session;
    const instance = instances.find((item) => item.id === wanted) ?? instances[0];
    const body = el("div", "dk-console");
    lists.replaceChildren(body);
    const close = iconButton("close", "dk_close");
    close.onclick = () => showList(null);
    const bar = el("div", "dk-list-bar", el("span", "dk-gap"), close);
    lists.prepend(bar);
    if (!instance) {
      bar.prepend(el("span", "", t("dk_noServers")));
      return;
    }
    const pick = select(instances.map((item) => [item.id, item.name] as const), instance.id);
    pick.setAttribute("aria-label", t("dk_server"));
    pick.onchange = () => drawConsole(pick.value);
    bar.prepend(pick);
    const { signal } = consoleLife;
    run(() => host.services.consoleView(instance, "instances/" + encodeURIComponent(instance.id), body, signal));
  }

  function addItems(): MenuItem[] {
    const page = (kind: TabKind): MenuItem => ({
      label: t(KIND[kind].label), icon: KIND[kind].icon, run: () => activate(tabs.show(kind)),
    });
    const pages = (["overview", "developer", "access"] as const).filter((kind) => app.canView(kind)).map(page);
    pages.push({ line: true }, ...servers.map(({ id, name }): MenuItem => ({
      label: name, icon: "server", run: () => activate(tabs.showServer(id)),
    })));
    if (!servers.length) pages.push(page("operator"));
    if (can("manage_instances")) pages.push({ label: t("srv_new"), icon: "plus", run: createServer });
    if (!app.canView("atelier")) return pages;
    const maps = side?.openMenu() ?? [{ label: t("dk_map"), icon: "map", run: bridge.showMap }];
    const openSprite = (create: boolean) => () => {
      createSprite = create;
      activate(tabs.showEmpty("dmi"));
    };
    const sprites: MenuItem[] = [
      { label: t("dk_openSprite"), icon: "image", run: openSprite(false) },
      { label: t("dk_newSprite"), icon: "plus", off: app.state().info.workspace_readonly, run: openSprite(true) },
    ];
    return [...maps, { line: true }, ...sprites, page("gags"), page("dmm"), { line: true }, ...pages];
  }

  function createServer() {
    host.services.createWithBrowse({ create: app.create, info: app.state().info } as Context);
  }

  function openFinder() {
    const files: MenuItem[] = [];
    let asked = "", timer = 0;
    const menu = openMenu(find, (query) => {
      if (query !== asked) {
        asked = query;
        clearTimeout(timer);
        files.length = 0;
        if (query && !api.demo && app.canView("atelier")) timer = window.setTimeout(() => void ask(query), 180);
      }
      const wanted = query.toLowerCase();
      const has = (item: MenuItem) => item.label?.toLowerCase().includes(wanted);
      const commands = [...side?.commands() ?? [], ...addItems()].filter((item) => item.run && (!wanted || has(item)));
      const types = wanted ? side?.find(query) ?? [] : [];
      return [
        ...group("dk_findCommands", commands.slice(0, wanted ? 6 : 30)),
        ...group("dk_findTypes", types),
        ...group("dk_findFiles", files),
      ];
    }, { search: t("dk_findAnything"), width: 460, end: true, empty: t("dk_nothingFound") });

    async function ask(query: string) {
      const list = (route: string) => api.request<{ path: string }[]>("atelier/" + route, { query: { q: query, limit: 8 }, wrap: "files" })
        .catch(() => []);
      const [maps, sprites] = await Promise.all([list("dmm/list"), list("dmi/tree")]);
      if (query !== asked) return;
      files.push(
        ...maps.map(({ path }) => fileItem("map", path, () => openMap({ path, z: 1, x: 0, y: 0, width: 0, height: 0 } as Crop))),
        ...sprites.map(({ path }) => fileItem("image", path, () => bridge.openSprite(path))),
      );
      menu.refresh();
    }
  }

  function openSettings() {
    const { themeMode } = app.state();
    const box = el("div", "dk-settings");
    const languages = select(LOCALES.map((code) => [code, LOCALE_NAMES[code]] as const), document.documentElement.lang);
    languages.onchange = () => {
      close();
      app.chooseLanguage(languages.value as Locale);
    };
    const theme = select((["system", "light", "dark"] as const).map((mode) => [mode, t("dk_theme_" + mode)] as const), themeMode);
    theme.onchange = () => app.chooseTheme(theme.value as ThemeMode);
    const preset = select(KEY_PRESETS.map((name) => [name, t("dk_keys_" + name)] as const), keys);
    preset.onchange = () => {
      keys = parseKeys(app.preference("desk_keys", preset.value));
      window.dispatchEvent(new CustomEvent("dmrun-desk-keys"));
      draw();
    };
    const reset = el("button", "", t("dk_resetLayout"));
    if (key("reset")) reset.append(el("kbd", "", key("reset")));
    reset.type = "button";
    reset.onclick = () => {
      close();
      resetLayout();
    };
    box.append(
      field("dk_language", languages), field("dk_theme", theme), field("dk_keys", preset), app.styleField(), reset,
    );
    const close = openPanel(settings, box);
  }

  function key(name: KeyName) {
    return keyLabel(keys, name);
  }
}

// Before the editor is loaded its open maps are known from the last visit of this browser tab
function storedMaps(): MapTab[] {
  const drafts = new DraftStore(tabStorage()), { active, maps } = drafts.notes(), unsaved = drafts.ids();
  return maps.map(({ id, path, title }) => ({
    id, name: title || path?.split("/").at(-1) || "", path: path ?? "", dirty: unsaved.includes(id), active: id === active, fixed: false,
  }));
}

function openMaps(maps: MapTab[] = []): number {
  return maps.filter((map) => !map.fixed).length;
}

function group(label: string, items: MenuItem[]): MenuItem[] {
  return items.length ? [{ label: t(label), head: true }, ...items] : [];
}

function fileItem(name: string, path: string, action: () => void): MenuItem {
  const at = path.lastIndexOf("/");
  return { label: path.slice(at + 1), note: path.slice(0, Math.max(0, at)), icon: name, run: action };
}

function iconButton(name: string, title: string, size = 15): HTMLButtonElement {
  const button = el("button", "dk-ib");
  button.type = "button";
  button.append(icon(name, size));
  label(button, t(title));
  return button;
}

function label(button: HTMLElement, text: string) {
  button.title = text;
  button.setAttribute("aria-label", text);
}

function loadStyles() {
  if (document.querySelector("link[data-desk]")) return;
  const link = el("link");
  link.rel = "stylesheet";
  link.dataset.desk = "";
  link.href = withBridgeToken(`./desk.css${typeof __DESK_CSS_VER__ === "string" ? `?v=${__DESK_CSS_VER__}` : ""}`);
  document.head.append(link);
}
