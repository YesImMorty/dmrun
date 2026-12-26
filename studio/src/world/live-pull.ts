import { el, field, input, modal, muted, row, select, toast } from "../tools-host";
import type { LiveAreaInfo, LiveClientInfo } from "./live-api";
import type { LiveText, LiveValues } from "./live-copy";
import { drawPullPreview, areaAt } from "./live-pull-preview";
import { type Area, type LiveSession, MAX_CAPTURE_DIM } from "./live-session";
import type { LiveSpace } from "./live-space";
import { MapDocument } from "./map-doc";
import type { PrefabDto } from "./project-types";

export type PullScope = "full_z" | "ruin_area" | "around_player" | "viewport";
type PullTarget = "virtual" | "current";
export type PullRect = Area & { z: number; label: string };

export function openPullDialog(live: LiveSession, startWith: PullScope = "ruin_area"): void {
  if (live.busy || live.signal.aborted || live.phase !== "ready") return;
  void live.refreshClients(false);

  const { space } = live, doc = live.cb.getDoc(), levels = live.zLevels;
  const text = (key: LiveText, values?: LiveValues) => live.view.text(key, values);
  const view = viewArea(live);
  const viewEnds = { x1: view.x, x2: view.x + view.width - 1, y1: view.y, y2: view.y + view.height - 1 };
  const shownZ = live.toLiveZ(doc.z);
  let z = levels.some((level) => level.z === shownZ) ? shownZ : levels[0]?.z ?? 1;
  let scope = startWith, target: PullTarget = "virtual", strip = false, playerSize = 64, pad = 2;
  let area: LiveAreaInfo | null = null, hovered: LiveAreaInfo | null = null;
  let areas: LiveAreaInfo[] = [], areasLoading = false, areasError = "", areaFilter = "";
  let abort: AbortController | null = null;

  const world = { w: space.maxX, h: space.maxY, n: space.maxZ };
  const banner = el(
    "div", "wb-pull-banner",
    el(
      "span", "wb-pull-banner-title",
      live.currentMap?.name
        ? text("pullFromMap", { name: live.currentMap.name, ...world })
        : text("pullFromServer", { name: live.instanceName || live.instanceId || "Live", ...world }),
    ),
    ...(live.currentMap?.map_path ? [el("span", "mono muted wb-pull-banner-path", live.currentMap.map_path)] : []),
  );

  const canvas = el("canvas", "wb-pull-preview-canvas");
  canvas.width = canvas.height = 256;
  const caption = el("div", "wb-pull-preview-caption mono muted", text("pullPreviewHint"));

  const levelField = select(
    levels.map((level): [string, string] => [
      String(level.z), `Z${level.z} · ${level.name}${level.traits?.length ? ` [${level.traits.slice(0, 3).join(", ")}]` : ""}`,
    ]),
    String(z),
  );
  levelField.className = "mono";
  const scopeField = select([
    ["ruin_area", text("pullByArea")], ["full_z", text("pullLevel", world)], ["around_player", text("pullPlayer")], ["viewport", text("pullView", viewEnds)],
  ], scope);
  const filterField = select([["debug", text("pullKeepAll")], ["mapping", text("pullStrip")]], "debug");
  filterField.onchange = () => strip = filterField.value === "mapping";
  const targetField = select([["virtual", text("pullToSnapshot")], ["current", text("pullToMap")]], target);
  targetField.onchange = () => {
    target = targetField.value === "current" ? "current" : "virtual";
    refresh();
  };

  const search = input("", "search");
  search.placeholder = text("pullFilterAreas");
  const padField = select([["0", text("pullPadNone")], ["2", text("pullPad", { n: 2 })], ["4", text("pullPad", { n: 4 })]], "2");
  padField.onchange = () => {
    pad = Number(padField.value) || 0;
    refresh();
  };
  const reload = button("", "↻"), areaList = el("div", "wb-pull-area-list");
  const areaBox = el("div", "wb-pull-section", row(search, padField, reload), areaList);

  const playerField = el("select", "mono");
  const sizeField = select([["32", "32×32"], ["64", "64×64"], ["96", "96×96"]], "64");
  sizeField.onchange = () => {
    playerSize = Number(sizeField.value) || 64;
    refresh();
  };
  playerField.onchange = () => {
    followPlayer();
    refresh();
  };
  const playerBox = el("div", "wb-pull-section", row(field(text("pullPlayerLabel"), playerField), field(text("pullSizeLabel"), sizeField)));

  const summary = el("div", "wb-pull-summary mono");
  const fill = el("div", "wb-pull-progress-fill"), progressText = el("span", "mono");
  const progress = el("div", "wb-pull-progress", el("div", "wb-pull-progress-track", fill), progressText);
  progress.hidden = true;
  const pull = button("primary", text("pullStart")), cancel = button("", text("cancel"));
  listPlayers();

  levelField.onchange = () => {
    z = Number(levelField.value) || 1;
    void loadAreas();
  };
  scopeField.onchange = () => {
    chooseScope(scopeField.value as PullScope);
    if (!areas.length && !areasLoading && !areasError) void loadAreas();
  };
  search.oninput = () => {
    areaFilter = search.value;
    drawAreas();
  };
  reload.onclick = () => void loadAreas();
  canvas.onmousemove = (e) => {
    const hit = areaAt(canvas, e, areas, space);
    if (hit?.area_id !== hovered?.area_id) {
      hovered = hit;
      drawPreview();
    }
    canvas.style.cursor = hit ? "pointer" : "default";
    caption.textContent = hit
      ? `${hit.is_ruin ? text("pullRuinMark") : ""}${hit.name} (${hit.min_x}..${hit.max_x}, ${hit.min_y}..${hit.max_y})`
      : text("pullPreviewHint");
  };
  canvas.onmouseleave = () => {
    if (!hovered) return;
    hovered = null;
    drawPreview();
  };
  canvas.onclick = (e) => {
    const hit = areaAt(canvas, e, areas, space);
    if (!hit) return;
    area = hit;
    if (scope !== "ruin_area") chooseScope("ruin_area");
    drawAreas();
    refresh();
  };

  const dialog = modal(
    text("pullTitle"),
    el(
      "div", "wb-pull-modal stack",
      banner,
      row(field(text("pullLevelLabel"), levelField), field(text("pullScopeLabel"), scopeField)),
      el("div", "wb-pull-body", el("div", "wb-pull-controls stack", areaBox, playerBox), el("div", "wb-pull-preview-wrap", canvas, caption)),
      row(field(text("pullFilterLabel"), filterField), field(text("pullTargetLabel"), targetField)),
      summary,
      progress,
      row(cancel, pull),
    ),
  );
  dialog.classList.add("wb-dialog", "wb-pull-dialog");
  cancel.onclick = () => {
    abort?.abort();
    dialog.close();
  };
  dialog.addEventListener("close", () => abort?.abort());
  pull.onclick = start;
  chooseScope(scope);
  void loadAreas();

  function chooseScope(next: PullScope) {
    scope = scopeField.value = next as PullScope;
    areaBox.hidden = scope !== "ruin_area";
    playerBox.hidden = scope !== "around_player";
    levelField.disabled = scope === "around_player";
    if (scope === "full_z" || scope === "ruin_area") target = targetField.value = "virtual" as PullTarget;
    if (scope === "around_player") {
      listPlayers();
      followPlayer();
    }
    refresh();
  }

  function listPlayers() {
    const before = playerField.value || live.player;
    playerField.replaceChildren();
    if (!live.clients.length) {
      playerField.add(new Option(text("pullNoPlayers"), ""));
      return;
    }
    for (const client of live.clients) {
      const place = isPlaced(client) ? ` (${client.x}, ${client.y}, Z${client.z})` : "";
      playerField.add(new Option(`${client.key || client.ckey}${client.mob_name ? ` · ${client.mob_name}` : ""}${place}`, client.ckey));
    }
    playerField.value = live.clients.some(({ ckey }) => ckey === before) ? before : live.clients[0].ckey;
  }

  function followPlayer() {
    const at = player()?.z;
    if (typeof at !== "number" || at < 1) return;
    z = at;
    levelField.value = String(z);
  }

  function player() {
    return live.clients.find(({ ckey }) => ckey === playerField.value);
  }

  function rect(): PullRect | null {
    return pullRect(space, scope, { z, level: levels.find((level) => level.z === z)?.name ?? `Z${z}`, view, area, pad, player: player(), playerSize });
  }

  function refresh() {
    const at = rect();
    if (!at) {
      summary.textContent = text("pullPickFirst");
      pull.disabled = true;
      drawPreview();
      return;
    }
    const mergeable = fitsMap(at, doc);
    const option = targetField.querySelector<HTMLOptionElement>('option[value="current"]');
    if (option) option.disabled = !mergeable;
    if (!mergeable && target === "current") target = targetField.value = "virtual" as PullTarget;
    const n = Math.ceil(at.width / MAX_CAPTURE_DIM) * Math.ceil(at.height / MAX_CAPTURE_DIM);
    summary.textContent = text("pullSummary", { ...ends(at), z: at.z, w: at.width, h: at.height, n, s: n > 1 ? "s" : "" });
    pull.disabled = Boolean(abort);
    drawPreview();
  }

  function drawPreview() {
    drawPullPreview(canvas, {
      space, areas, area, hovered, clients: live.clients, z, level: levels.find((level) => level.z === z)?.name, rect: rect(),
      note: areasLoading ? text("pullScanning") : areasError ? "" : text("pullNoAreas"), loading: areasLoading,
    });
  }

  function drawAreas() {
    if (areasLoading) return areaList.replaceChildren(muted(text("pullScanningList")));
    if (areasError) {
      const other = (key: LiveText, next: PullScope) => {
        const item = button("wb-mini-btn", text(key));
        item.onclick = () => chooseScope(next);
        return item;
      };
      return areaList.replaceChildren(
        el("div", "wb-pull-area-err muted", areasError), row(other("pullUseLevel", "full_z"), other("pullUsePlayer", "around_player")),
      );
    }
    const wanted = areaFilter.trim().toLowerCase();
    const shown = areas.filter(({ name, path, is_default_space }) =>
      wanted ? name.toLowerCase().includes(wanted) || path.toLowerCase().includes(wanted) : !is_default_space
    );
    if (!shown.length) return areaList.replaceChildren(muted(text(wanted ? "pullNoMatch" : "pullNoAreasList")));
    areaList.replaceChildren(...shown.slice(0, 160).map(areaItem));
  }

  function areaItem(item: LiveAreaInfo) {
    const node = button(
      `wb-pull-area-item ${area?.area_id === item.area_id ? "is-selected" : ""}`,
      el(
        "div", "wb-pull-area-top",
        item.is_ruin ? el("span", "wb-pull-ruin-tag", text("pullRuin")) : null,
        el("strong", "", item.name),
        el("span", "wb-pull-area-dim mono", `${item.width}×${item.height} · ${text("pullTiles", { n: item.tile_count })}`),
      ),
      el("div", "wb-pull-area-sub mono muted", `${item.path}  (${item.min_x}..${item.max_x}, ${item.min_y}..${item.max_y})`),
    );
    node.onclick = () => {
      area = item;
      drawAreas();
      refresh();
    };
    return node;
  }

  async function loadAreas() {
    areasLoading = true;
    areasError = "";
    areas = [];
    area = null;
    drawAreas();
    refresh();
    try {
      areas = await live.areas(z);
      if (live.signal.aborted) return;
      area = areas.find((item) => !item.is_default_space) ?? areas[0] ?? null;
    } catch (err) {
      if (live.signal.aborted) return;
      const { status, message } = err as { status?: number; message?: string };
      areasError = status === 404 || status === 405 || /POST required/i.test(message ?? "") ? text("pullOldServer") : message || text("error");
    } finally {
      areasLoading = false;
      drawAreas();
      refresh();
    }
  }

  async function start() {
    const at = rect();
    if (!at || abort) return;
    const running = abort = new AbortController();
    live.busy = true;
    pull.disabled = true;
    progress.hidden = false;
    fill.style.width = "0%";
    progressText.textContent = text("pullStarting");
    live.view.drawControls();
    try {
      const { tiles, captured } = await live.capture({
        ...at, stripRuntimeNoise: strip, signal: running.signal,
        onProgress(done, total) {
          const pct = total > 0 ? Math.round((done / total) * 100) : 100;
          fill.style.width = `${pct}%`;
          progressText.textContent = text("pullProgress", { done, total, pct });
        },
      });
      if (live.signal.aborted || running.signal.aborted) return;
      if (target === "virtual" && live.cb.onAdoptVirtualDoc) {
        const snapshot = snapshotOf(at, tiles, levels.find((level) => level.z === at.z)?.name);
        live.adopted(snapshot);
        await live.cb.onAdoptVirtualDoc(snapshot);
        toast(text("pulledSnapshot", { z: at.z, w: at.width, h: at.height, n: captured }));
      } else {
        const mapZ = live.toMapZ(at.z, doc.z), n = mergeTiles(doc, at, tiles, mapZ);
        live.view.pulled?.(doc, { ...at, z: mapZ });
        if (n > 0) live.cb.onDocMutated();
        toast(text("pulledTiles", { n, ...ends(at), z: at.z }));
      }
      dialog.close();
    } catch (err) {
      if (!running.signal.aborted) live.fail(err);
    } finally {
      live.busy = false;
      abort = null;
      progress.hidden = true;
      pull.disabled = false;
      live.view.drawControls();
    }
  }
}

function viewArea(live: LiveSession): Area {
  const view = live.cb.getViewportCaptureBounds(), { x, y } = live.toLive(view.x, view.y, view.z || live.cb.getDoc().z);
  return {
    x, y,
    width: Math.max(1, Math.min(live.space.maxX - x + 1, Math.round(view.width))),
    height: Math.max(1, Math.min(live.space.maxY - y + 1, Math.round(view.height))),
  };
}

export function pullRect({ maxX, maxY }: Pick<LiveSpace, "maxX" | "maxY">, scope: PullScope, { z, level, view, area, pad, player, playerSize }: {
  z: number;
  level: string;
  view: Area;
  area: LiveAreaInfo | null;
  pad: number;
  player?: LiveClientInfo;
  playerSize: number;
}): PullRect | null {
  if (scope === "full_z") return { x: 1, y: 1, z, width: maxX, height: maxY, label: `Live-Z${z}-${level}` };
  if (scope === "ruin_area") {
    if (!area) return null;
    const x = Math.max(1, area.min_x - pad), y = Math.max(1, area.min_y - pad);
    const x2 = Math.min(maxX, area.max_x + pad), y2 = Math.min(maxY, area.max_y + pad);
    return { x, y, z, width: Math.max(1, x2 - x + 1), height: Math.max(1, y2 - y + 1), label: `Live-Z${z}-${area.name}` };
  }
  if (scope === "around_player") {
    if (!player || !isPlaced(player)) return null;
    const half = Math.floor(playerSize / 2);
    const x = Math.max(1, Math.min(maxX - playerSize + 1, Math.round(player.x) - half));
    const y = Math.max(1, Math.min(maxY - playerSize + 1, Math.round(player.y) - half));
    return {
      x, y, z: player.z,
      width: Math.max(1, Math.min(playerSize, maxX - x + 1)),
      height: Math.max(1, Math.min(playerSize, maxY - y + 1)),
      label: `Live-Z${player.z}-${player.key || player.ckey}`,
    };
  }
  return { ...view, z, label: `Live-Z${z}-Region` };
}

function isPlaced(client: LiveClientInfo): client is LiveClientInfo & { x: number; y: number; z: number } {
  return typeof client.x === "number" && typeof client.y === "number" && typeof client.z === "number";
}

export function fitsMap(rect: Area, doc: Pick<MapDocument, "isLiveSnapshot" | "width" | "height">): boolean {
  return !doc.isLiveSnapshot && rect.x + rect.width - 1 <= doc.width && rect.y + rect.height - 1 <= doc.height;
}

function snapshotOf(rect: PullRect, tiles: (PrefabDto[] | null)[], level?: string): MapDocument {
  return MapDocument.createLiveSnapshot({
    width: rect.width,
    height: rect.height,
    liveZ: rect.z,
    liveOriginX: rect.x,
    liveOriginY: rect.y,
    title: `${rect.label} (${rect.x},${rect.y} Z${rect.z})`,
    zLabel: level === undefined ? `Live Z${rect.z}` : `Z${rect.z} · ${level}`,
    tiles,
  });
}

function mergeTiles(doc: MapDocument, rect: PullRect, tiles: (PrefabDto[] | null)[], z: number): number {
  let changed = 0;
  doc.beginBatch("live_capture");
  try {
    if (!doc.hasZLoaded(z)) return 0;
    for (const [i, stack] of tiles.entries()) {
      if (stack && doc.setTileStack(rect.x + i % rect.width, rect.y + Math.floor(i / rect.width), stack, z)) changed++;
    }
  } finally {
    doc.commitBatch();
  }
  return changed;
}

function ends({ x, y, width, height }: Area) {
  return { x1: x, x2: x + width - 1, y1: y, y2: y + height - 1 };
}

function button(cls: string, ...children: Parameters<typeof el>[2][]): HTMLButtonElement {
  const node = el("button", cls, ...children);
  node.type = "button";
  return node;
}
