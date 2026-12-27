import type { Context } from "../context";
import type { DeskBridge } from "../desk/app";
import { deskButton, deskIcon } from "../desk/buttons";
import { type DockTab, dock } from "../desk/dock";
import { filesPane } from "../desk/files";
import { icon } from "../desk/icons";
import { clampSize, type SpriteTab } from "../desk/layout";
import { closeMenus, type MenuItem, openMenu, toggles } from "../desk/menu";
import { sash } from "../desk/sash";
import type { SpritesScript } from "../load-sprites";
import { addMessages, api, confirmModal, el, host, run, scoped, t, toast } from "../tools-host";
import type { Instance } from "../types";
import { board } from "./board";
import { createDmi } from "./create";
import { kit, type SpriteEditor, type Tool } from "./editor";
import type { SpriteFile, SpriteFiles } from "./files";
import { press } from "./look";
import { spriteMessages } from "./messages";
import { hex } from "./paint";
import { Player } from "./player";
import { stateDock } from "./state-dock";
import { stateList } from "./state-list";
import { copyName, isEmpty, nameTaken } from "./states";
import { strip } from "./strip";
import styles from "./sprites.css";

const TOOLS: readonly [Tool, string, string][] = [["pencil", "pencil", "B"], ["eraser", "eraser", "E"], ["fill", "bucket", "G"], ["dropper", "dropper", "I"]];

addMessages(spriteMessages);
document.head.append(Object.assign(document.createElement("style"), { textContent: styles }));
(host as SpritesScript).mount = spritePage;

function spritePage(ctx: Context, files: SpriteFiles) {
  const desk = api.desk!, readonly = !!ctx.info.workspace_readonly;
  let page = scoped(ctx.signal);
  ctx.root.classList.add("dk-spr");
  const newFile = () => createDmi(async (target) => {
    if (ctx.desk) desk.openSprite(target);
    else await open(target);
  }, ctx.signal);
  if (ctx.desk?.path) run(() => open(ctx.desk!.path!));
  else {
    show(note(t("spr_choose")));
    if (ctx.desk?.create) newFile();
  }

  async function open(path: string) {
    page.abort();
    page = scoped(ctx.signal);
    const { signal } = page;
    show(note(t("dk_opening", { name: path.split("/").at(-1)! })), path);
    let file: SpriteFile;
    try {
      file = await files.open(path, signal);
    } catch (error) {
      if (!signal.aborted) show(note((error as Error).message), path);
      return;
    }
    if (signal.aborted) return;
    ctx.desk?.opened(path);
    show(editor(ctx, desk, files, file, filesTab(path, signal), signal));
  }

  /** Without an open file there is only the list of files to choose from */
  function show(body: HTMLElement | HTMLElement[], path?: string) {
    if (Array.isArray(body)) return ctx.root.replaceChildren(...body);
    const { signal } = page, tab = filesTab(path, signal);
    const left = dock("left", [tab], () => fold(true), () => fold(false));
    const bar = sideSash(desk, "left", left.root, () => fold(false));
    window.addEventListener("dmrun-desk-layout", () => draw(), { signal });
    draw();
    ctx.root.replaceChildren(left.root, bar, body);

    function fold(leftOpen: boolean) {
      desk.saveLayout({ leftOpen });
      draw();
    }
    function draw() {
      left.draw("files", desk.layout.leftOpen);
      bar.hidden = !desk.layout.leftOpen;
    }
  }

  function filesTab(path: string | undefined, signal: AbortSignal): DockTab<SpriteTab> {
    const create = deskIcon("plus", t("dk_newSprite"), newFile);
    create.disabled = readonly;
    let drawn = false;
    const pane = filesPane({
      kinds: [{ route: "atelier/dmi/tree", icon: "image", label: "dk_sprites", open: desk.openSprite }],
      signal, demo: true, current: () => path, extra: create, shown: () => drawn,
    });
    pane.root.hidden = true;
    return { id: "files", icon: "folder", label: "dk_files", body: pane.root, show: () => {
      drawn = true;
      pane.refresh();
    } };
  }

  function note(text: string) {
    const box = el("div", "dk-spr-none", el("p", "", text));
    if (!ctx.desk?.path && !readonly) box.append(deskButton("plus", t("dk_newSprite"), newFile));
    return box;
  }
}

function editor(ctx: Context, desk: DeskBridge, files: SpriteFiles, file: SpriteFile, filesTab: DockTab<SpriteTab>, signal: AbortSignal): HTMLElement[] {
  const { doc } = file, readonly = !!ctx.info.workspace_readonly;
  const player = new Player(doc.width, doc.height, signal);
  let wasDirty = doc.dirty;
  doc.allowLongHistory();
  file.view.grid ??= desk.layout.spriteGrid;

  const ed: SpriteEditor = {
    file, doc, player, signal, readonly, toolChanged, hover,
    go(place) {
      doc.select(place);
      refresh();
    },
    edit(change) {
      change();
      refresh();
    },
    stroked(end) {
      player.repaint(doc.cell());
      if (end) return refresh();
      list.refresh();
      frames.refresh();
      drawSave();
    },
    fits: (states) => doc.fits(states),
    openState(state) {
      if (state !== doc.at.state) doc.select({ state, dir: 0, frame: 0 });
      if (file.view.grid) setGrid(false, false);
      else refresh();
    },
    addState() {
      let name = "new_state";
      for (let n = 2; nameTaken(doc.states, name, false); n++) name = `new_state${n}`;
      const at = doc.at.state + 1;
      if (!putState({ id: doc.newId(), name, dirs: 1, frames: 1, delays: [1], rewind: false, loop_count: 0, movement: false, hotspot: null, cells: [doc.blank] }, at)) return;
      if (!desk.layout.rightOpen) setOpen("right", true);
      state.nameIt();
    },
    copyState(index) {
      const source = doc.states[index];
      putState({ ...source, id: doc.newId(), name: copyName(doc.states, source) }, index + 1);
    },
    deleteState(index) {
      const target = doc.states[index];
      if (doc.states.length < 2) return;
      run(async () => {
        if (!target.cells.every(isEmpty)) {
          const name = target.name || t("spr_noName");
          if (!await confirmModal(t("spr_deleteAsk", { name }), { danger: true, confirmLabel: t("dk_delete"), signal })) return;
        }
        const at = doc.states.findIndex(({ id }) => id === target.id);
        if (at >= 0) ed.edit(() => doc.removeState(at));
        list.reveal();
      });
    },
  };

  const coords = el("span", "dk-spr-coords"), under = el("span", "dk-spr-under"), zoom = el("span", "dk-zoom");
  const canvas = board(ed, { grid: () => desk.layout.pixelGrid, zoomed: drawZoom });
  const list = stateList(ed, (on) => setGrid(on, true)), frames = strip(ed), state = stateDock(ed, desk);
  const tools = new Map(TOOLS.map(([tool, picture, key]) => [tool, toolButton(picture, t("spr_" + tool), key, () => choose(tool))]));
  const mirror = toolButton("mirror", t("spr_mirror"), "M", () => {
    kit.mirror = !kit.mirror;
    toolChanged();
  });
  const center = el(
    "div", "dk-center", el("div", "dk-map dk-spr-map", el("div", "dk-tools", ...tools.values(), el("hr"), mirror), canvas.root), frames.root,
  );
  const left = dock<SpriteTab>("left", [{ id: "states", icon: "blocks", label: "spr_states", body: list.pane }, filesTab], (spriteTab) => {
    desk.saveLayout({ spriteTab, leftOpen: true });
    applyDocks();
  }, () => setOpen("left", false));
  const right = dock("right", [{ id: "state", icon: "sliders", label: "spr_state", body: state.root }], () => setOpen("right", true), () => setOpen("right", false));
  const leftSash = sideSash(desk, "left", left.root, () => setOpen("left", false)), rightSash = sideSash(desk, "right", right.root, () => setOpen("right", false));

  const undo = deskIcon("undo", `${t("dk_undo")}, Ctrl Z`, () => travel(false)), redo = deskIcon("redo", `${t("dk_redo")}, Ctrl Y`, () => travel(true));
  const save = el("button", "wb2-cmd primary dk-spr-save", t(readonly ? "spr_download" : "dk_save")), more = deskIcon("down", t("spr_saveMore"), undefined, 12);
  save.type = "button";
  save.onclick = () => readonly ? run(() => files.download(file)) : write();
  toggles(more, saveMenu);
  const zoomOut = deskIcon("zoomOut", t("dk_zoomOut"), () => canvas.zoomBy(-1)), zoomIn = deskIcon("plus", t("dk_zoomIn"), () => canvas.zoomBy(1));
  const onion = deskIcon("onion", t("spr_onion"), () => {
    kit.onion = !kit.onion;
    refresh();
  }), pixels = deskIcon("pixels", t("spr_pixelGrid"), () => {
    desk.saveLayout({ pixelGrid: !desk.layout.pixelGrid });
    drawView();
    canvas.place();
  });
  const fit = deskIcon("target", t("spr_fit"), canvas.fit), full = deskIcon("full", t("spr_full"), toggleFull);
  const zooms = el("span", "dk-row dk-zooms", zoomOut, zoom, zoomIn);
  const status = el("div", "dk-row", el("span", "dk-state dk-cut", readonly ? t("dk_readonly") : ""), coords, under, zooms, el("span", "dk-row dk-zooms", onion, pixels, fit, full));
  desk.attachSprite({
    history: el("div", "dk-row", undo, redo), save: el("div", "dk-row dk-save", save, readonly ? "" : more), status,
  }, signal);

  window.addEventListener("keydown", keydown, { signal });
  window.addEventListener("dmrun-desk-layout", () => {
    applyDocks();
    refresh();
  }, { signal });
  const nodes = [left.root, leftSash, center, list.grid, rightSash, right.root];
  applyDocks();
  // Sizes are known after the page is in the document
  requestAnimationFrame(() => {
    if (signal.aborted) return;
    refresh();
    list.show(!!file.view.grid);
    frames.reveal();
  });
  return nodes;

  function refresh() {
    list.refresh();
    canvas.refresh();
    frames.refresh();
    state.refresh();
    drawTools();
    drawView();
    drawSave();
  }

  function putState(next: typeof doc.state, at: number) {
    if (!doc.fits([...doc.states, next])) {
      toast(t("spr_tooMany"), true);
      return false;
    }
    file.view.query = "";
    doc.addState(next, at);
    if (file.view.grid) setGrid(false, false);
    else refresh();
    list.reveal();
    return true;
  }

  function travel(back: boolean) {
    if (canvas.busy || !doc.travel(back)) return;
    refresh();
    list.reveal();
    frames.reveal();
  }

  function write(target?: { id: string; name: string }) {
    run(async () => {
      const done = files.save(file, target);
      drawSave();
      try {
        await done;
      } finally {
        if (!signal.aborted) refresh();
      }
    });
  }

  function saveMenu() {
    let servers = ctx.instances;
    const menu = openMenu(more, () => {
      const running = ctx.can("manage_hot_reload") ? servers.filter(({ runtime }) => runtime.state === "running") : [];
      return [
        ...running.map(({ id, name }): MenuItem => ({ label: t("spr_send", { name }), icon: "upload", off: !!file.saving, run: () => write({ id, name }) })),
        { label: t("spr_download"), icon: "download", run: () => run(() => files.download(file)) },
      ];
    }, { end: true, width: 260 });
    void api.request<Instance[]>("instances", { wrap: "instances", signal }).then((items) => {
      if (Array.isArray(items)) servers = items;
      menu.refresh();
    }).catch(() => {});
  }

  function choose(tool: Tool) {
    kit.tool = tool;
    toolChanged();
  }

  function toolChanged() {
    drawTools();
    state.drawColor();
    canvas.refresh();
  }

  function drawTools() {
    for (const [tool, button] of tools) press(button, tool === kit.tool);
    press(mirror, kit.mirror);
  }

  function drawView() {
    const { grid } = file.view;
    onion.disabled = doc.state.frames < 2;
    press(onion, kit.onion);
    press(pixels, desk.layout.pixelGrid);
    for (const item of [coords, under, zooms, onion, pixels, fit]) item.hidden = !!grid;
  }

  function drawZoom() {
    zoom.textContent = `${canvas.zoom}x`;
  }

  function drawSave() {
    undo.disabled = !doc.history.undoTarget;
    redo.disabled = !doc.history.redoTarget;
    save.disabled = !readonly && (!doc.dirty || !!file.saving);
    if (wasDirty === doc.dirty) return;
    wasDirty = doc.dirty;
    desk.changed();
  }

  function hover(spot?: { x: number; y: number }) {
    coords.textContent = spot ? `${spot.x}, ${spot.y}` : "";
    if (!spot) return under.replaceChildren();
    const data = doc.cell(), at = (spot.y * doc.width + spot.x) * 4, alpha = data[at + 3];
    if (!alpha) return under.replaceChildren(t("spr_transparent"));
    const swatch = el("span", "dk-spr-swatch"), code = hex(data, at);
    swatch.style.background = code;
    under.replaceChildren(swatch, el("b", "", code.toUpperCase()), alpha < 255 ? `${Math.round(alpha / 2.55)}%` : "");
  }

  /** The button decides for all files, a click on a picture only leaves this sheet */
  function setGrid(on: boolean, remember: boolean) {
    file.view.grid = on;
    if (remember) desk.saveLayout({ spriteGrid: on });
    applyDocks();
    refresh();
    list.show(on);
  }

  function setOpen(side: "left" | "right", open: boolean) {
    desk.saveLayout(side === "left" ? { leftOpen: open } : { rightOpen: open });
    applyDocks();
  }

  function toggleFull() {
    const { leftOpen, rightOpen } = desk.layout, open = !leftOpen && !rightOpen;
    desk.saveLayout({ leftOpen: open, rightOpen: open });
    applyDocks();
  }

  function applyDocks() {
    const { spriteTab, leftOpen, rightOpen } = desk.layout, grid = !!file.view.grid;
    left.draw(spriteTab, leftOpen);
    right.draw("state", rightOpen);
    left.root.hidden = center.hidden = grid;
    list.grid.hidden = !grid;
    leftSash.hidden = grid || !leftOpen;
    rightSash.hidden = !rightOpen;
  }

  function keydown(e: KeyboardEvent) {
    const at = e.target instanceof Element ? e.target : document.body, typing = !!at.closest("input:not([type=checkbox]), textarea, select, [contenteditable]");
    if (document.querySelector("dialog[open]") || at.closest(".dk-menu, .dm-cselect-menu")) return;
    const key = e.key.toLowerCase(), mod = e.ctrlKey || e.metaKey;
    if (mod && key === "s" && !e.shiftKey && !e.altKey) {
      e.preventDefault();
      if (canvas.busy) return;
      if (typing) (at as HTMLElement).blur();
      if (doc.dirty && !readonly) write();
      return;
    }
    if (typing || e.altKey) return;
    if (mod) {
      if (key !== "z" && key !== "y") return;
      e.preventDefault();
      travel(key === "y" || e.shiftKey);
      return;
    }
    if (canvas.busy) return;
    const { grid } = file.view, tool = !grid && TOOLS.find((item) => item[2].toLowerCase() === key);
    if (tool) choose(tool[0]);
    else if (e.key === "ArrowUp" || e.key === "ArrowDown") list.step((e.key === "ArrowUp" ? -1 : 1) * (grid ? list.columns() : 1));
    else if (grid && (e.key === "ArrowLeft" || e.key === "ArrowRight")) list.step(e.key === "ArrowLeft" ? -1 : 1);
    else if (grid && (e.key === "Escape" || e.key === "Enter")) setGrid(false, e.key === "Escape");
    else if (grid) return;
    else if (e.key === "ArrowLeft" || e.key === "ArrowRight") step(e.key === "ArrowLeft" ? -1 : 1);
    else if (key === "m") mirror.click();
    else if (key === "+" || key === "=") canvas.zoomBy(1);
    else if (key === "-") canvas.zoomBy(-1);
    else if (key === "0") canvas.fit();
    else if (e.code !== "Space" || !canvas.space()) return;
    e.preventDefault();
  }

  function step(by: number) {
    const { frames: count } = doc.state;
    if (count < 2) return;
    ed.go({ frame: (doc.at.frame + by + count) % count });
    frames.reveal();
  }
}

function sideSash(desk: DeskBridge, side: "left" | "right", root: HTMLElement, fold: () => void) {
  return sash(
    "column", () => root.getBoundingClientRect().width, (value) => desk.saveLayout({ [side]: clampSize(side, value) }), fold, side === "left" ? 1 : -1,
  );
}

function toolButton(picture: string, title: string, key: string, choose: () => void) {
  const button = el("button", "", icon(picture), el("kbd", "", key));
  button.type = "button";
  button.title = `${title}, ${key}`;
  button.setAttribute("aria-label", title);
  button.onclick = choose;
  return button;
}
