import { el, form, input, t } from "../tools-host";
import type { DeskBridge, MapSide, MapTab } from "../desk/app";
import { deskIcon } from "../desk/buttons";
import { dock } from "../desk/dock";
import { filesPane } from "../desk/files";
import { icon } from "../desk/icons";
import { heldKey, type HeldKey, type KeyName, keyLabel, strongCommand } from "../desk/keys";
import { clampShare, clampSize, GAME_WIDTH, type LeftTab, type RightTab, splitGame } from "../desk/layout";
import { type MenuItem, openMenu, openPanel, toggles } from "../desk/menu";
import { sash } from "../desk/sash";
import type { AtlasManager } from "./atlas";
import type { DeskInspector } from "./desk-inspector";
import { DeskLive } from "./desk-live";
import { problemsList, searchList } from "./desk-lists";
import { deskThumb, drawDeskThumb, prefabSprite } from "./desk-look";
import { objectMenu, objectTitle, topIndex } from "./desk-menu";
import type { MappingHotbar } from "./hotbar";
import { isPrefabLocked } from "./layers";
import type { LiveSession } from "./live-session";
import type { MapDocument, TileBlock } from "./map-doc";
import type { LayerCategory, LayerFilterState, LintIssue, MapCamera, PrefabDto, ProjectIndexV2 } from "./project-types";
import type { GlobalSearchModal } from "./search";
import type { TypeTreePanel } from "./tree";

type Point = { x: number; y: number };
export interface EditorState {
  doc: MapDocument;
  index?: ProjectIndexV2;
  filter: LayerFilterState;
  camera: MapCamera;
  tool: string;
  brush: PrefabDto;
  stamp: PrefabDto[] | null;
  clipboard: TileBlock | null;
  selection: object | null;
  tile: Point | null;
  tileChosen: boolean;
  hover: Point | null;
  readonly: boolean;
  lint: LintIssue[];
  lintDone: boolean;
  lintBusy: boolean;
  lintMissesEdits: boolean;
  canSwitchProject: boolean;
  draftFailed: boolean;
}
export interface EditorHandle {
  desk: DeskBridge;
  signal: AbortSignal;
  atlas: AtlasManager;
  tr: (key: string) => string;
  state: () => EditorState;
  maps: () => MapTab[];
  tree: TypeTreePanel;
  inspector: DeskInspector;
  hotbar: MappingHotbar;
  search: GlobalSearchModal;
  live: LiveSession;
  isOpen: (doc: MapDocument) => boolean;
  parts: Record<
    "frame" | "workspace" | "viewport" | "connectBar" | "banner" | "prefabs" | "zSelect" |
      "undo" | "redo" | "save" | "goLive" | "rotate" | "mirrorH" | "mirrorV" | "pasteMode" | "smart" | "grid" | "areaTint" | "layers" | "multiZ",
    HTMLElement
  > & { minimap: HTMLCanvasElement; tools: Map<string, HTMLButtonElement> };
  act: {
    mutated(): void;
    setTool(tool: string): void;
    setBrush(prefab: PrefabDto): void;
    pickOnce(): void;
    stampTile(x: number, y: number): void;
    copyTile(x: number, y: number): void;
    pasteAt(x: number, y: number): void;
    saveTile(x: number, y: number): void;
    findAll(path: string): void;
    openSearch(): void;
    showInTypes(path: string): void;
    openMap(path: string, crop?: { x: number; y: number; z: number; width: number; height: number }): void;
    showMap(id: string): void;
    closeMap(id: string): void;
    openDialog(): void;
    newDialog(): void;
    exportDialog(): void;
    rescan(): void;
    switchProject(): void;
    runLint(): void;
    clearLint(): void;
    jump(x: number, y: number, z: number): void;
    stepLevel(step: number): void;
    zoom(factor: number): void;
    zoomReset(): void;
    fit(): void;
    toggleLayers(categories: LayerCategory[]): void;
    deselect(): void;
    selectTile(x: number, y: number, index: number): void;
    loadPrefabs(): void;
    redraw(): void;
    goLive(): void;
  };
}
export interface DeskView {
  readonly live: DeskLive;
  sync(): void;
  busy(name: string): void;
  status(): void;
  relabel(): void;
  problems(): void;
  hits(): void;
  showInspector(tab: RightTab): void;
  menuAt(tile: Point, clientX: number, clientY: number): void;
  keydown(e: KeyboardEvent): boolean;
  keyup(e: KeyboardEvent): void;
  readonly held: HeldKey | undefined;
  release(): void;
  readonly strong: boolean;
}

const TOOL_GROUPS = [["brush", "line", "connect", "rect", "rect_outline", "fill"], ["erase"], ["select", "move", "paste"], ["inspect", "pick", "pan"]];
const LAYER_KEYS: LayerCategory[][] = [["area"], ["turf"], ["cables", "pipes", "disposals", "decals", "objects"], ["mobs"]];

export function createDeskView(ed: EditorHandle): DeskView {
  const { desk, parts, act, signal } = ed;
  let held: HeldKey | undefined;
  const strong = () => desk.keys === "strongdmm";
  const key = (name: KeyName) => keyLabel(desk.keys, name);

  const problems = problemsList(ed), hits = searchList(ed), files = filesPane({
    signal, shown: () => desk.layout.leftTab === "files", kinds: [
      { route: "atelier/dmm/list", icon: "map", label: "dk_maps", open: (path) => act.openMap(path) },
      { route: "atelier/dmi/tree", icon: "image", label: "dk_sprites", open: (path) => desk.openSprite(path) },
    ],
  });
  const brush = el("button", "dk-brush"), brushThumb = el("canvas", "dk-thumb"), brushName = el("span", "dk-cut");
  const pages = deskIcon("pages", ""), slotHint = el("kbd", "dk-slot-hint"), slots = el("div", "dk-slots", ed.hotbar.slotsEl);
  const options = el("div", "dk-options", parts.connectBar, parts.pasteMode);
  const levels = el("div", "dk-row", parts.layers, parts.grid, parts.areaTint, parts.multiZ, parts.zSelect);
  const mapBar = el("div", "dk-mapbar", brush, slotHint, slots, pages, options, el("span", "dk-sep"), parts.smart, el("span", "dk-gap"), levels);
  const toolColumn = el("div", "dk-tools"), pickTool = el("button", "wb2-tool-btn", icon("pick"));
  const loading = el("div", "dk-loading");
  loading.hidden = true;
  const center = el(
    "div", "dk-center", mapBar, parts.banner, el("div", "dk-map", toolColumn, parts.viewport, loading),
  );
  const live = new DeskLive(ed, () => showInspector("live")), game = live.game.root;
  const gameSashes = (["column", "row"] as const).map((kind) => sash(
    kind, () => kind === "row" ? game.offsetHeight : game.offsetWidth,
    (value) => desk.saveLayout({ gameShare: clampShare(value / (kind === "row" ? stage.clientHeight : stage.clientWidth)) }),
    () => live.showGameView(false), -1,
  ));
  const stage = el("div", "dk-stage", center, ...gameSashes, game);
  const minimapNote = el("span", "dk-count"), minimapHead = el("button", "dk-sec-head");
  const minimapBox = el("div", "dk-minimap", parts.minimap);
  const overviewSash = sash("row", () => desk.layout.overview, (value) => {
    desk.saveLayout({ overview: clampSize("overview", value) });
    act.redraw();
  }, () => toggleOverview());
  const overview = el("section", "dk-overview", el("header", "", minimapHead), minimapBox);
  const left = dock<LeftTab>("left", [
    { id: "types", icon: "tree", label: "dk_types", body: ed.tree.root },
    { id: "prefabs", icon: "blocks", label: "dk_prefabs", body: parts.prefabs, show: act.loadPrefabs },
    { id: "files", icon: "folder", label: "dk_files", body: files.root, show: files.refresh },
  ], (leftTab) => chooseTab({ leftTab }), () => setOpen("left", false), [overviewSash, overview]);
  const right = dock<RightTab>("right", [
    { id: "inspector", icon: "sliders", label: "dk_inspector", body: ed.inspector.root },
    { id: "live", icon: "pulse", label: "dk_live", body: live.panel.root },
  ], (rightTab) => chooseTab({ rightTab }), () => setOpen("right", false));
  const width = (side: "left" | "right") => (side === "left" ? left : right).root.getBoundingClientRect().width;
  const sideSash = (side: "left" | "right") => sash(
    "column", () => width(side), (value) => desk.saveLayout({ [side]: clampSize(side, value) }),
    () => setOpen(side, false), side === "left" ? 1 : -1,
  );
  const leftSash = sideSash("left"), rightSash = sideSash("right");

  const hint = el("span", "dk-hint dk-cut"), note = el("span", "dk-state dk-cut"), coords = el("button", "dk-coords"), area = el("span", "dk-area dk-cut");
  const zoomOut = el("button", "dk-ib", "-"), zoom = el("button", "dk-zoom"), zoomIn = el("button", "dk-ib", "+");
  const fit = deskIcon("target", "", act.fit), full = deskIcon("full", "", toggleFull);
  const status = el("div", "dk-row", hint, note, coords, area, el("span", "dk-row dk-zooms", zoomOut, zoom, zoomIn), fit, full);
  for (const button of [brush, pickTool, minimapHead, coords, zoomOut, zoom, zoomIn]) button.type = "button";
  zoomOut.onclick = () => act.zoom(1 / 1.25);
  zoomIn.onclick = () => act.zoom(1.25);
  zoom.onclick = act.zoomReset;
  toggles(coords, askCoords);
  toggles(brush, () => openMenu(brush, brushItems(), { width: 280 }));
  toggles(pages, () => openMenu(pages, pageItems(), { width: 220 }));
  pickTool.onclick = act.pickOnce;
  minimapHead.onclick = toggleOverview;
  brush.append(brushThumb, brushName, icon("down", 12));

  const saveMore = deskIcon("down", "", act.exportDialog, 12);
  const side: MapSide = {
    maps: ed.maps,
    showMap: act.showMap,
    closeMap: act.closeMap,
    project: () => ed.state().index?.dme?.split(/[\\/]/).at(-1)?.replace(/\.dme$/i, "") ?? "",
    lists: { problems: problems.root, search: hits.root },
    counts: () => ({ problems: problems.count(), search: hits.count() }),
    onList(id) {
      if (id === "search" && !ed.search.isOpen) act.openSearch();
      if (id === "problems" && !ed.state().lintDone && !ed.state().lintBusy) act.runLint();
    },
    top: {
      live: live.top,
      history: el("div", "dk-row", parts.undo, parts.redo),
      save: el("div", "dk-row dk-save", parts.save, saveMore),
    },
    status,
    openMenu: () => [
      { label: t("dk_openMap"), icon: "open", key: key("open"), run: () => onMap(act.openDialog) },
      { label: t("dk_newMap"), icon: "map", run: () => onMap(act.newDialog) },
    ],
    projectMenu,
    find: (query) => ed.tree.find(query, 12).map(({ path, name: title }) => ({
      label: title || path.split("/").at(-1), note: path, icon: deskThumb(ed.atlas, path), run: () => onMap(() => act.showInTypes(path)),
    })),
    commands,
    openMap: (crop) => act.openMap(crop.path, crop.width ? crop : undefined),
    beside: () => live.game.shown ? GAME_WIDTH : 0,
  };

  parts.workspace.replaceChildren(left.root, leftSash, stage, rightSash, right.root);
  parts.frame.classList.add("dk-frame");
  parts.frame.replaceChildren(parts.workspace);
  buildTools();
  relabel();
  desk.attach(side, signal);
  window.addEventListener("dmrun-desk-keys", relabel, { signal });
  window.addEventListener("dmrun-desk-layout", applyDocks, { signal });
  const sizes = new ResizeObserver(sizeMinimap);
  sizes.observe(minimapBox);
  const stageSize = new ResizeObserver(sizeGame);
  stageSize.observe(stage);
  let brushFrame = 0;
  const unwatch = ed.atlas.watch(() => {
    brushFrame ||= requestAnimationFrame(() => {
      brushFrame = 0;
      drawBrush();
    });
  });
  signal.addEventListener("abort", () => {
    unwatch();
    sizes.disconnect();
    stageSize.disconnect();
    cancelAnimationFrame(brushFrame);
  }, { once: true });
  return {
    live, sync, status: drawStatus, relabel, showInspector, keydown, keyup, release,
    problems() {
      problems.refresh();
      desk.changed();
    },
    hits() {
      hits.refresh();
      desk.changed();
    },
    menuAt(tile, x, y) {
      const at = topIndex(ed, tile.x, tile.y);
      act.selectTile(tile.x, tile.y, at);
      openMenu({ x, y }, objectMenu(ed, tile.x, tile.y, at), { width: 262, search: t("dk_search"), title: objectTitle(ed, tile.x, tile.y, at) });
    },
    busy(name) {
      loading.textContent = name && t("dk_opening", { name });
      loading.hidden = !name;
      desk.changed();
    },
    get held() { return held; },
    get strong() { return strong(); },
  };

  function chooseTab(change: { leftTab: LeftTab } | { rightTab: RightTab }) {
    desk.saveLayout({ ...change, ["leftTab" in change ? "leftOpen" : "rightOpen"]: true });
    applyDocks();
  }

  function applyDocks() {
    const { leftTab, rightTab, leftOpen, rightOpen, overviewOpen } = desk.layout;
    left.draw(leftTab, leftOpen);
    right.draw(rightTab, rightOpen);
    leftSash.hidden = !leftOpen;
    rightSash.hidden = !rightOpen;
    overviewSash.hidden = !leftOpen || !overviewOpen;
    minimapBox.hidden = !overviewOpen;
    minimapHead.setAttribute("aria-expanded", String(overviewOpen));
    sizeGame();
    minimapHead.replaceChildren(icon(overviewOpen ? "down" : "right", 12), el("b", "", t("dk_overview")), minimapNote);
    act.redraw();
  }

  function setOpen(which: "left" | "right", open: boolean) {
    desk.saveLayout(which === "left" ? { leftOpen: open } : { rightOpen: open });
    applyDocks();
  }

  function toggleOverview() {
    desk.saveLayout({ overviewOpen: !desk.layout.overviewOpen });
    applyDocks();
  }

  function toggleFull() {
    const { leftOpen, rightOpen } = desk.layout, open = !leftOpen && !rightOpen;
    desk.saveLayout({ leftOpen: open, rightOpen: open });
    applyDocks();
  }

  function showInspector(tab: RightTab) {
    chooseTab({ rightTab: tab });
  }

  function sizeGame() {
    if (!stage.clientWidth) return;
    const { stacked, size } = splitGame(stage.clientWidth, stage.clientHeight, desk.layout.gameShare);
    stage.classList.toggle("is-stacked", stacked);
    stage.classList.toggle("has-game", live.game.shown);
    game.style.flexBasis = `${size}px`;
  }

  function sizeMinimap() {
    const { width: w, height: h } = minimapBox.getBoundingClientRect();
    if (w < 1 || h < 1) return;
    // Setting the same size again would clear a picture the renderer thinks is still there
    if (parts.minimap.width === Math.round(w) && parts.minimap.height === Math.round(h)) return;
    parts.minimap.width = Math.round(w);
    parts.minimap.height = Math.round(h);
    act.redraw();
  }

  function buildTools() {
    const extra: Record<string, HTMLElement> = { pick: pickTool };
    for (const group of TOOL_GROUPS) {
      toolColumn.append(...group.map((id) => extra[id] ?? parts.tools.get(id)!), el("hr"));
    }
    toolColumn.append(parts.rotate, parts.mirrorH, parts.mirrorV);
  }

  function relabel() {
    for (const [id, button] of parts.tools) tag(button, t("dk_tool_" + id), key(id as KeyName));
    tag(pickTool, t("dk_tool_pick"), key("pick"));
    tag(parts.rotate, t("dk_rotate"), key("rotate"));
    tag(parts.mirrorH, t("dk_mirrorH"), key("mirrorH"));
    tag(parts.mirrorV, t("dk_mirrorV"), key("mirrorV"));
    title(parts.undo, t("dk_undo"), key("undo"));
    title(parts.redo, t("dk_redo"), key("redo"));
    title(parts.smart, t("dk_smartReplace"));
    title(parts.layers, t("dk_layers"));
    title(parts.grid, t("dk_grid"), key("grid"));
    title(parts.areaTint, t("dk_areaColors"));
    title(parts.multiZ, t("dk_levelsBelow"));
    title(pages, t("dk_slotPages"), "[ ]");
    title(coords, t("dk_goTo"), key("goto"));
    title(zoom, t("dk_zoomReset"));
    title(zoomIn, t("dk_zoomIn"));
    title(zoomOut, t("dk_zoomOut"));
    title(fit, t("dk_wholeMap"), key("fit"));
    title(full, t("dk_mapOnly"));
    title(saveMore, t("dk_saveOptions"));
    title(parts.zSelect, t("dk_level"), key("level"));
    live.relabel();
    slotHint.textContent = key("slot");
    slotHint.hidden = !key("slot");
    ed.tree.refreshLocale();
    ed.inspector.refresh();
    problems.refresh();
    hits.refresh();
    files.refresh();
    applyDocks();
    sync();
    desk.changed();
  }

  function sync() {
    const { doc, brush: prefab, stamp, tool, clipboard } = ed.state();
    drawBrush();
    brushName.textContent = stamp ? t("dk_tileBrush", { n: stamp.length }) : typeName(prefab.path);
    brush.title = stamp ? t("dk_brush") : `${t("dk_brush")}, ${prefab.path}`;
    minimapNote.textContent = `${doc.width} x ${doc.height}`;
    parts.pasteMode.hidden = tool !== "paste" || !clipboard;
    const busy = tool === "connect" || !parts.pasteMode.hidden;
    options.hidden = !busy;
    problems.warn();
    slots.hidden = pages.hidden = busy;
    slotHint.hidden = busy || !key("slot");
    desk.changed();
    drawStatus();
  }

  function drawBrush() {
    const { brush: prefab, stamp } = ed.state();
    const shown = stamp?.find((item) => item.kind === "obj" || item.kind === "mob") ?? stamp?.[0] ?? prefab;
    drawDeskThumb(brushThumb, prefabSprite(ed.atlas, shown));
  }

  function drawStatus() {
    const { doc, hover, tile, camera, index, readonly, draftFailed } = ed.state();
    const at = hover ?? tile;
    set(coords, at ? `${at.x}, ${at.y}` : `${doc.width} x ${doc.height}`);
    const zone = at && doc.getStack(at.x, at.y)?.find((item) => item.kind === "area");
    set(area, zone ? index?.types[zone.path]?.name || typeName(zone.path) : "");
    set(zoom, `${Math.round((camera.zoom / 32) * 100)}%`);
    const { sheetsLoaded, spritesCached } = ed.atlas.getStats();
    area.title = zone?.path ?? "";
    zoom.title = `${t("dk_zoomReset")}, ${sheetsLoaded} DMI, ${spritesCached} spr`;
    const changed = doc.totalChangedTiles, missing = live.missingTiles;
    set(note, [
      changed ? t("dk_tilesChanged", { n: changed }) : "",
      missing ? t("lv_unpushed", { n: missing }) : "",
      draftFailed ? t("dk_draftFailed") : "",
      doc.isLiveSnapshot ? t("dk_snapshot") : readonly ? t("dk_readonly") : "",
    ].filter(Boolean).join(", "));
    note.title = note.textContent ?? "";
    set(hint, hintText());
    hint.title = hint.textContent ?? "";
  }

  function hintText(): string {
    if (held === "delete") return t(altDown ? "dk_held_deleteTile" : "dk_held_delete");
    if (held === "replace") return t("dk_held_replace");
    if (held === "pick" || parts.frame.dataset.mod === "pick") return t("dk_held_pick");
    if (parts.frame.dataset.mod === "erase") return t("dk_held_delete");
    const { tool, selection } = ed.state();
    if (tool === "move") return t("dk_hintMove");
    if (tool === "select" && selection) return t("dk_hintSelection", { key: key("deselect") });
    if (strong()) return t("dk_hintStrong");
    return tool === "brush" ? t("dk_hintBrush", { pick: key("holdPick"), erase: key("holdErase") }) : "";
  }

  function typeName(path: string): string {
    return ed.state().index?.types[path]?.name?.replace(/\\(?:improper|proper)\s?/g, "") || path.split("/").at(-1) || path;
  }

  function brushItems(): MenuItem[] {
    const { brush: prefab } = ed.state();
    const recent = ed.tree.recentPaths().slice(0, 12);
    return [
      { label: t("dk_storeSlot"), icon: "download", run: () => ed.hotbar.storeCurrentBrush() },
      { label: t("dk_showInTypes"), icon: "tree", run: () => act.showInTypes(prefab.path) },
      ...recent.length ? [{ label: t("dk_recent"), head: true }] : [],
      ...recent.map((path) => ({
        label: typeName(path), note: path, icon: deskThumb(ed.atlas, path), run: () => act.showInTypes(path),
      })),
    ];
  }

  function pageItems(): MenuItem[] {
    const list = ed.hotbar.pageList(), active = list.findIndex((page) => page.active);
    return [
      ...list.map((page, i) => ({ label: page.name, on: page.active, run: () => ed.hotbar.showPage(i) })),
      { line: true },
      { label: t("dk_newPage"), icon: "plus", run: () => ed.hotbar.addCustomPage() },
      { label: t("dk_removePage"), icon: "trash", off: list[active]?.builtin !== false || list.length < 2, run: () => ed.hotbar.removePage(active) },
      { label: t("dk_storeSlot"), icon: "download", run: () => ed.hotbar.storeCurrentBrush() },
    ];
  }

  function projectMenu(): MenuItem[] {
    const { index, canSwitchProject } = ed.state();
    const count = index && (index.type_count ?? Object.keys(index.types).length);
    return [
      { label: index ? index.dme || ".dme" : t("dk_noProject"), head: true },
      ...count ? [{ label: t("dk_typeCount", { n: count }), head: true }] : [],
      { label: t("dk_rescan"), icon: "reset", run: act.rescan },
      ...canSwitchProject ? [{ label: t("dk_switchProject"), icon: "folder", run: act.switchProject }] : [],
    ];
  }

  function commands(): MenuItem[] {
    return [
      { label: t("dk_list_search"), icon: "search", key: key("find"), run: () => onMap(act.openSearch) },
      { label: t("dk_check"), icon: "warning", run: () => onMap(act.runLint) },
      { label: t("dk_goTo"), icon: "target", key: key("goto"), run: () => onMap(askCoords) },
      { label: t("dk_wholeMap"), icon: "full", key: key("fit"), run: () => onMap(act.fit) },
      { label: t("dk_saveOptions"), icon: "download", run: () => onMap(act.exportDialog) },
      { label: t("dk_resetLayout"), icon: "dock", key: key("reset"), run: desk.resetLayout },
    ];
  }

  function onMap(run: () => void) {
    desk.showMap();
    run();
  }

  function askCoords() {
    const { doc, tile } = ed.state();
    const field = input(tile ? `${tile.x}, ${tile.y}, ${doc.z}` : "", "text");
    field.setAttribute("aria-label", t("dk_goTo"));
    const close = openPanel(coords, form(t("dk_go"), [field], () => {
      const [x, y, z = doc.z] = (field.value.match(/\d+/g) ?? []).map(Number);
      if (!doc.contains(x, y) || !doc.zLevels.includes(z)) {
        field.select();
        return;
      }
      close();
      act.jump(x, y, z);
    }));
    field.focus();
    field.select();
  }

  function keydown(e: KeyboardEvent): boolean {
    altDown = e.altKey;
    if (e.key === "Delete" && !e.ctrlKey && !e.metaKey && !ed.state().selection) return removeSelected(e);
    if (!strong()) return false;
    const command = strongCommand(e);
    if (!command) {
      if (e.key === "Alt") drawStatus();
      return false;
    }
    e.preventDefault();
    if (e.repeat && command.do !== "hit" && command.do !== "level") return true;
    if (command.do === "tool") act.setTool(command.tool);
    else if (command.do === "slot") ed.hotbar.selectSlot(command.index);
    else if (command.do === "layers") act.toggleLayers(LAYER_KEYS[command.index]);
    else if (command.do === "level") act.stepLevel(command.step);
    else if (command.do === "hit") ed.search.step(command.step);
    else if (command.do === "goto") askCoords();
    else if (command.do === "deselect") act.deselect();
    else if (command.do === "reset") desk.resetLayout();
    else if (command.do === "hold") hold(command.held);
    return true;
  }

  function removeSelected(e: KeyboardEvent): boolean {
    const at = ed.inspector.selected;
    if (!at || !ed.state().tileChosen) return false;
    e.preventDefault();
    const { doc, filter, index } = ed.state();
    const prefab = doc.getStack(at.x, at.y)?.[at.index];
    if (!prefab || isPrefabLocked(prefab, filter, index?.types[prefab.path])) return true;
    if (doc.deleteStackItem(at.x, at.y, at.index)) {
      ed.inspector.select(Math.max(0, at.index - 1));
      act.mutated();
    }
    return true;
  }

  function keyup(e: KeyboardEvent) {
    altDown = e.altKey;
    if (held && heldKey(e.code) === held) hold(undefined);
    else if (e.key === "Alt") drawStatus();
  }

  function hold(next: HeldKey | undefined) {
    held = next;
    if (held === "pick") parts.frame.dataset.mod = "pick";
    else if (held === "delete") parts.frame.dataset.mod = "erase";
    else delete parts.frame.dataset.mod;
    drawStatus();
    act.redraw();
  }

  function release() {
    altDown = false;
    if (held) hold(undefined);
  }
}

let altDown = false;

function tag(button: HTMLElement, text: string, key: string) {
  let cap = button.querySelector("kbd");
  if (!cap) button.append(cap = el("kbd"));
  cap.textContent = key.length < 3 ? key : "";
  title(button, text, key);
}

function title(button: HTMLElement, text: string, key = "") {
  button.title = key ? `${text} (${key})` : text;
  button.setAttribute("aria-label", text);
}

function set(node: HTMLElement, text: string) {
  if (node.textContent !== text) node.textContent = text;
}
