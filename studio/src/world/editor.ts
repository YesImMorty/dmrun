import { studioPath } from "../paths.ts";
import {
  action,
  api,
  confirmModal,
  el,
  field,
  form,
  grid,
  host,
  input,
  modal,
  mono,
  muted,
  numeric,
  row,
  run,
  select,
  t,
  toast,
} from "../tools-host";
import type { WorldScript } from "../load-world";
import type { MapSummary } from "../types";
import type { Crop } from "./model";
import { AtlasManager } from "./atlas";
import {
  ALL_LAYER_CATEGORIES,
  applyLayerPreset,
  defaultLayerFilter,
  isPrefabLocked,
  isPrefabVisible,
  type LayerPresetId,
} from "./layers";
import {
  clonePrefab,
  cloneStack,
  draftLevels,
  floodFillPoints,
  linePoints,
  makePrefab,
  MapDocument,
  type MapDraftSnapshot,
  mirrorBlockH,
  mirrorBlockV,
  mirrorPrefabH,
  mirrorPrefabV,
  parseNumericVar,
  type PasteMergeMode,
  rectPoints,
  rotateBlockCW,
  rotatePrefabCW,
  type TileBlock,
} from "./map-doc";
import type {
  DmmStationPreset,
  FullMapResponse,
  GhostPreview,
  HoverHighlight,
  LayerCategory,
  LayerFilterState,
  LintIssue,
  LintResponse,
  MapCamera,
  MergeMapResponse,
  PrefabDto,
  ProjectIndexV2,
  SavedPrefab,
  SaveMapResponse,
  SaveMergedResponse,
} from "./project-types";
import { WebGLMapRenderer } from "./renderer-gl";
import { TypeTreePanel } from "./tree";
import { type InspectorCallbacks, TileInspectorPanel } from "./inspector";
import { type HotbarSlot, MappingHotbar } from "./hotbar";
import { GlobalSearchModal } from "./search";
import {
  appendOrthogonalStep,
  applySmartStroke,
  detectSmartPresets,
  manhattanPoints,
  type PipingLayer,
  previewSmartStroke,
  type SmartConnectConfig,
  type SmartNetworkKind,
  type TilePoint,
} from "./smart-connect";
import { LiveMappingController } from "./live-mode";
import { createDragGrip, makeFloatingPanelDraggable } from "./floating-panel";
import { parseAllDmmZLevels } from "./dmm-client-parse";
import { tr } from "./copy";
import { DraftStore, tabStorage } from "./drafts";
import { clampShift, moveArea, moveObject, nudgeObject, type ObjectPlace, type Shift } from "./move";
import { type MapSession, OpenMaps, type SelectionRect, sessionName } from "./sessions";
import { createDeskView, type DeskView, type EditorHandle } from "./desk-view";
import { DeskInspector } from "./desk-inspector";
import { drawDeskThumb } from "./desk-look";
import { copiedNote, objectMenu, tileMenu, topIndex } from "./desk-menu";
import { icon as deskGlyph } from "../desk/icons";
import css from "./style.css";

document.head.append(el("style", "", css));

type ToolId =
  | "brush"
  | "line"
  | "connect"
  | "rect"
  | "rect_outline"
  | "fill"
  | "erase"
  | "select"
  | "paste"
  | "move"
  | "inspect"
  | "pan";

type LeftTab = "types" | "prefabs" | "lint";
type RightTab = "inspector" | "live_vv";

const LOCAL_PREFABS_KEY = "dmrun.world2.prefabs.local";
const MINIMAP_POS_KEY = "dmrun.world2.minimap.pos.v1";
const HOTBAR_POS_KEY = "dmrun.world2.hotbar.pos.v1";
const DIR_GLYPH: Record<number, string> = {
  1: "↑",
  2: "↓",
  4: "→",
  8: "←",
  5: "↗",
  6: "↘",
  9: "↖",
  10: "↙",
};

const ICON_PATHS: Record<string, string> = {
  brush: "M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",
  line: "M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",
  connect: "M4 6h7v6h2v6h7 M4 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M20 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M11 12h4",
  rect: "M3 5h18v14H3z",
  rect_outline: "M4 5h16v14H4z M8 9h8v6H8z",
  fill: "m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",
  erase: "m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",
  select: "M3 6V3h3M10 3h4M18 3h3v3M3 10v4M21 10v4M3 18v3h3M10 21h4M18 21h3v-3",
  paste: "M9 9h12v12H9z M15 6V3H3v12h3",
  moveObject: "M3 12h9v9H3z M13 11l8-8 M15 3h6v6",
  inspect: "M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",
  pan: "M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",
  undo: "m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",
  redo: "m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",
  rotate: "M3 4v6h6 M3 10a9 9 0 1 1 3 9",
  mirrorH: "M12 3v18 M4 8l5 4-5 4z M20 8l-5 4 5 4z",
  mirrorV: "M3 12h18 M8 4l4 5 4-5z M8 20l4-5 4 5z",
  grid: "M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",
  layers: "M12 3 2 8l10 5 10-5-10-5z M2 13l10 5 10-5 M2 18l10 5 10-5",
  search: "M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.3-4.3",
  lint: "M12 2 2 20h20L12 2z M12 9v5 M12 17h.01",
  fit: "M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6",
  expand: "M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6",
  open: "M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",
  folder: "M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
  new: "M4 12h16M12 4v16",
  save: "M5 3h11l5 5v13H3V3h2z M7 3v6h9V3 M7 21v-7h10v7",
  export: "M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4",
  play: "M6 4v16l14-8z",
  panelLeft: "M3 4h18v16H3z M9 4v16",
  panelRight: "M3 4h18v16H3z M15 4v16",
  smart: "M13 2 3 14h7l-1 8 10-12h-7l1-8z",
  areaTint: "M12 3a9 9 0 1 0 9 9c0-1.5-1-2.5-2.5-2.5H16a2 2 0 0 1 0-4h2",
};

function svgIcon(name: string, size = 16): SVGElement {
  const s = host.services.svg;
  return s(
    "svg",
    {
      viewBox: "0 0 24 24",
      width: String(size),
      height: String(size),
      stroke: "currentColor",
      "stroke-width": "1.75",
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      fill: name === "play" ? "currentColor" : "none",
      "aria-hidden": "true",
    },
    s("path", { d: ICON_PATHS[name] ?? ICON_PATHS.new }),
  );
}

function downloadBlob(filename: string, data: Blob | string): void {
  const blob = typeof data === "string"
    ? new Blob([data], { type: "application/octet-stream" })
    : data;
  const url = URL.createObjectURL(blob);
  const a = el("a");
  a.download = filename;
  a.href = url;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}

const naturalNameCompare = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" }).compare;

function mapBasename(doc: MapDocument): string {
  if (doc.path) {
    return doc.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i, "") ?? "map";
  }
  if (doc.displayTitle) {
    const clean = doc.displayTitle.replace(/[^\w.-]+/g, "_").replace(/^_+|_+$/g, "");
    if (clean) return clean;
  }
  return "untitled";
}

function downloadDraftDoc(doc: MapDocument): void {
  const snap = doc.toDraftSnapshot();
  downloadBlob(`${mapBasename(doc)}.draft.json`, JSON.stringify(snap, null, 2));
}

function downloadDraft(session: MapSession): void {
  if (session.doc) downloadDraftDoc(session.doc);
  else downloadBlob(`${sessionName(session).replace(/\.dmm$/i, "") || "map"}.draft.json`, maps.drafts.raw(session.id) ?? "");
}

function runLocalLint(doc: MapDocument, index?: ProjectIndexV2): LintIssue[] {
  const issues: LintIssue[] = [];
  const cap = 500;
  for (let y = 1; y <= doc.height && issues.length < cap; y++) {
    for (let x = 1; x <= doc.width && issues.length < cap; x++) {
      const stack = doc.getStack(x, y);
      if (!stack || stack.length === 0) continue;
      let turfs = 0;
      let areas = 0;
      for (const p of stack) {
        if (p.kind === "turf") turfs++;
        if (p.kind === "area") areas++;
        if (index && !index.types[p.path] && p.path !== "/turf" && p.path !== "/area") {
          issues.push({
            code: "unknown_type",
            severity: "warning",
            message: `Type not found in .dme index: ${p.path}`,
            x,
            y,
            z: doc.z,
            path: p.path,
          });
        }
      }
      if (turfs === 0) {
        issues.push({ code: "missing_turf", severity: "error", message: "Tile is missing a /turf", x, y, z: doc.z });
      } else if (turfs > 1) {
        issues.push({ code: "duplicate_turf", severity: "warning", message: `Tile has ${turfs} /turf atoms`, x, y, z: doc.z });
      }
      if (areas === 0) {
        issues.push({ code: "missing_area", severity: "error", message: "Tile is missing an /area", x, y, z: doc.z });
      } else if (areas > 1) {
        issues.push({ code: "duplicate_area", severity: "warning", message: `Tile has ${areas} /area atoms`, x, y, z: doc.z });
      }
    }
  }
  return issues;
}

// Open maps, the DME index and unsaved edits outlive the editor when another page is shown
const maps = new OpenMaps(new DraftStore(tabStorage()));
let sessionIndex: ProjectIndexV2 | undefined;
let noDmeBannerDismissed = false;

api.worldDraft = {
  confirmSwitch: () => !maps.unsaved.length || confirmModal(tr("discard"), { danger: true }),
  forget: () => {
    maps.forget();
    delete document.documentElement.dataset.worldDirty;
  },
  recovery: () => {
    const { unsaved } = maps;
    const buttons = unsaved.map((session) =>
      action(unsaved.length > 1 ? `${tr("exportDraft")}: ${sessionName(session) || tr("untitled")}` : tr("exportDraft"), () => downloadDraft(session))
    );
    return buttons.length > 1 ? el("div", "stack", ...buttons) : buttons[0];
  },
};

window.addEventListener("beforeunload", (e) => {
  if (api.desk) for (const session of maps.list) maps.keep(session);
  if (maps.unsaved.length) {
    e.preventDefault();
    e.returnValue = true;
  }
});

function isInputFocused(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
}

interface OsPickRequest {
  kind: "file" | "save_file" | "folder";
  title?: string;
  initial_dir?: string;
  default_name?: string;
  extensions?: string[];
  relative_to_workspace?: boolean;
}

interface OsPickResult {
  path?: string;
  relative_path?: string | null;
  in_workspace?: boolean;
  cancelled: boolean;
}

interface SetWorkspaceResponse {
  ok: boolean;
  workspace_root: string;
  relative_path?: string | null;
  has_dme?: boolean;
}

let osPickerBusy = false;

async function pickOsPath(opts: OsPickRequest, signal?: AbortSignal): Promise<OsPickResult | null> {
  if (api.demo) return null;
  if (osPickerBusy) return { cancelled: true };
  osPickerBusy = true;
  try {
    const resp = await api.request<OsPickResult>("system/pick-path", {
      method: "POST",
      body: opts,
      signal,
    });
    if (!resp || typeof resp !== "object") return null;
    return {
      path: resp.path,
      relative_path: resp.relative_path ?? null,
      in_workspace: Boolean(resp.in_workspace),
      cancelled: Boolean(resp.cancelled),
    };
  } catch (err) {
    const status = (err as { status?: number }).status;
    if (status === 403 || status === 404 || status === 501) {
      return null;
    }
    throw err;
  } finally {
    osPickerBusy = false;
  }
}

function mount(root: HTMLElement, signal: AbortSignal, crop?: Crop): void {
  const hadSessionDoc = Boolean(maps.active?.doc);
  const recovered = api.desk && maps.recover();
  const waiting = hadSessionDoc || !recovered ? undefined : recovered;
  if (!hadSessionDoc) maps.active = waiting ? undefined : maps.add(MapDocument.createStarterStation(), true);
  let session: MapSession = maps.active ?? maps.spare(MapDocument.createStarterStation());
  let doc: MapDocument = session.doc!;

  let projectIndex: ProjectIndexV2 | undefined = sessionIndex;
  let filter: LayerFilterState = defaultLayerFilter();
  let tool: ToolId = "brush";
  let smartReplace = true;
  let showGrid = false;
  let multiZPreview = doc.zLevels.length > 1;
  let sanitizeOnSave = true;
  let pruneKeysOnSave = false;
  let pasteMergeMode: PasteMergeMode = "replace";

  let activeBrush: PrefabDto = makePrefab("/turf/closed/wall");
  let activeStamp: PrefabDto[] | null = null;
  let clipboard: TileBlock | null = null;
  let selection: SelectionRect | null = null;
  let selectedTile: { x: number; y: number } | null = null;
  let selectedTileExplicit = false;
  let hoverTile: { x: number; y: number } | null = null;

  let altHeld = false;
  let xHeld = false;
  let spaceHeld = false;
  let pickNext = false;

  const desk = api.desk;
  let deskView: DeskView | undefined;
  let deskAttachedAction = false;
  if (desk?.keys === "strongdmm") smartReplace = false;

  let leftCollapsed = false;
  let rightCollapsed = false;
  let leftTab: LeftTab = "types";
  let rightTab: RightTab = "inspector";
  let minimapCollapsed = false;
  let savedPrefabs: SavedPrefab[] = [];
  let lintIssues: LintIssue[] = [];
  let lintLoading = false;
  let lintFellBack = false;
  let lintDone = false;
  let workspaceReadonly = false;
  const zhUi = () => Boolean(document.documentElement.lang?.toLowerCase().startsWith("zh"));

  // Smart Pipe / Cable / Disposal Auto-Connect state
  let smartPresets: Record<SmartNetworkKind, SmartConnectConfig[]> = detectSmartPresets(projectIndex);
  let smartKind: SmartNetworkKind = "cable";
  const smartPresetIdx: Record<SmartNetworkKind, number> = { cable: 0, pipe: 0, disposal: 0 };
  let smartPipingLayer: PipingLayer = smartPresets.pipe[0]?.pipingLayer ?? 2;

  function getActiveSmartConfig(): SmartConnectConfig {
    const list = smartPresets[smartKind];
    const idx = Math.max(0, Math.min(list.length - 1, smartPresetIdx[smartKind] ?? 0));
    const base = list[idx] ?? list[0];
    return {
      ...base,
      pipingLayer: smartKind === "pipe" ? smartPipingLayer : base.pipingLayer,
    };
  }

  const camera: MapCamera = hadSessionDoc && session.camera
    ? { ...session.camera }
    : {
      x: doc.width / 2 + 0.5,
      y: doc.height / 2 + 0.5,
      zoom: 32,
    };

  let renderRaf = 0;
  let autosaveTimer = 0;

  // --- Core Engines ---
  const canvas = el("canvas", "wb-canvas wb-map");
  canvas.tabIndex = 0;
  canvas.setAttribute("role", "application");
  const focusCanvas = () => canvas.focus({ preventScroll: true });

  const scheduleRender = (_touchMinimap = false) => {
    if (renderRaf || signal.aborted) return;
    renderRaf = requestAnimationFrame(() => {
      renderRaf = 0;
      if (signal.aborted) return;
      drawFrame();
    });
  };

  const atlas = new AtlasManager(() => scheduleRender());
  if (projectIndex) atlas.setIndex(projectIndex);
  const renderer = new WebGLMapRenderer(canvas, atlas);

  // --- Autosave helper ---
  const queueAutosave = () => {
    session.touched = true;
    clearTimeout(autosaveTimer);
    autosaveTimer = window.setTimeout(() => {
      maps.keep(session);
      updateStatusBar();
    }, 1200);
  };

  // --- Sub-panels ---
  const treePanel = new TypeTreePanel(
    atlas,
    {
      onSelect: (path) => {
        activeStamp = null;
        activeBrush = makePrefab(path);
        if (tool === "inspect" || tool === "pan" || tool === "paste" || tool === "select" || tool === "connect") {
          setTool("brush");
        } else {
          updateUI();
        }
        focusCanvas();
      },
      onPinToHotbar: (path) => {
        hotbar.pinPath(path);
      },
    },
    signal,
    desk && {
      rowHeight: 26,
      thumb: drawDeskThumb,
      mark: (name) => deskGlyph({ open: "down", closed: "right", star: "star", pin: "plus", favorites: "star", recent: "clock" }[name], 13),
      placeholder: (n) => t("dk_searchTypes", { n }),
    },
  );

  const inspectorCallbacks: InspectorCallbacks = {
    getDoc: () => doc,
    getFilter: () => filter,
    getIndex: () => projectIndex,
    getActiveBrush: () => clonePrefab(activeBrush),
    onMutated: () => {
      onDocMutated();
    },
    onPickPrefab: (prefab) => {
      activeStamp = null;
      activeBrush = clonePrefab(prefab);
      treePanel.revealPath(prefab.path);
      setTool("brush");
      updateUI();
      focusCanvas();
    },
    onCopyTileStamp: (x, y) => {
      const st = cloneStack(doc.getStack(x, y));
      if (!st) return;
      activeStamp = st;
      setTool("brush");
      toast(`${tr("stamp")} (${x}, ${y})`);
      updateUI();
      focusCanvas();
    },
  };
  const deskInspector = desk && new DeskInspector(atlas, {
    ...inspectorCallbacks,
    sections: () => desk.layout.sections,
    onSection: (key, open) => desk.saveLayout({ sections: { ...desk.layout.sections, [key]: open } }),
    isStarred: (path) => treePanel.isFavorite(path),
    onStar: (path) => treePanel.toggleFavorite(path),
    onOpenIcon: desk.openSprite,
    objectMenu: (x, y, index) => objectMenu(deskHandle!, x, y, index),
    tileMenu: (x, y) => tileMenu(deskHandle!, x, y),
  }, signal);
  const inspectorPanel = deskInspector ?? new TileInspectorPanel(atlas, inspectorCallbacks, signal);

  const hotbar = new MappingHotbar(
    atlas,
    {
      getIndex: () => projectIndex,
      captureCurrent: (): HotbarSlot => {
        if (activeStamp) {
          return {
            kind: "stamp",
            stack: cloneStack(activeStamp) ?? [],
            label: `${tr("stamp")}(${activeStamp.length})`,
          };
        }
        const seg = activeBrush.path.slice(activeBrush.path.lastIndexOf("/") + 1) || activeBrush.path;
        return {
          kind: "prefab",
          prefab: clonePrefab(activeBrush),
          label: seg.length > 10 ? seg.slice(0, 9) + "…" : seg,
        };
      },
      onActivateSlot: (slot) => {
        if (slot.kind === "prefab") {
          activeStamp = null;
          activeBrush = clonePrefab(slot.prefab);
          treePanel.setActivePath(activeBrush.path, true);
        } else {
          activeStamp = cloneStack(slot.stack);
        }
        if (tool === "inspect" || tool === "pan" || tool === "erase" || tool === "paste" || tool === "connect") {
          setTool("brush");
        } else {
          updateUI();
        }
        focusCanvas();
      },
    },
    signal,
    desk && { thumb: drawDeskThumb },
  );

  const searchModal = new GlobalSearchModal(
    {
      getDoc: () => doc,
      onJumpTo: (x, y, z) => {
        void jumpToCoord(x, y, z);
      },
      onHighlightsChanged: () => {
        scheduleRender(true);
        deskView?.hits();
      },
      onMutated: () => onDocMutated(),
      onVisibility: (open) => {
        if (open && desk?.layout.list !== "search") desk?.showList("search");
        else if (!open && desk?.layout.list === "search") desk.showList(null);
      },
    },
    signal,
  );

  function computeVisibleTileBounds(): { minX: number; maxX: number; minY: number; maxY: number } {
    const rect = canvas.getBoundingClientRect();
    const wPx = rect.width || 640;
    const hPx = rect.height || 480;
    const halfW = (wPx / Math.max(4, camera.zoom)) * 0.5;
    const halfH = (hPx / Math.max(4, camera.zoom)) * 0.5;
    return {
      minX: Math.max(1, Math.floor(camera.x - halfW)),
      maxX: Math.min(doc.width, Math.ceil(camera.x + halfW)),
      minY: Math.max(1, Math.floor(camera.y - halfH)),
      maxY: Math.min(doc.height, Math.ceil(camera.y + halfH)),
    };
  }

  function getControlTargetTile(): { x: number; y: number; z: number } {
    if (selectedTileExplicit && selectedTile) {
      const vis = computeVisibleTileBounds();
      if (
        selectedTile.x >= vis.minX &&
        selectedTile.x <= vis.maxX &&
        selectedTile.y >= vis.minY &&
        selectedTile.y <= vis.maxY
      ) {
        return {
          x: Math.max(1, Math.min(doc.width, Math.round(selectedTile.x))),
          y: Math.max(1, Math.min(doc.height, Math.round(selectedTile.y))),
          z: doc.z,
        };
      }
    }
    return {
      x: Math.max(1, Math.min(doc.width, Math.round(camera.x))),
      y: Math.max(1, Math.min(doc.height, Math.round(camera.y))),
      z: doc.z,
    };
  }

  function computeViewportCaptureBounds(): { x: number; y: number; z: number; width: number; height: number } {
    if (selection) {
      return {
        x: Math.max(1, Math.min(doc.width, selection.x)),
        y: Math.max(1, Math.min(doc.height, selection.y)),
        z: doc.z,
        width: Math.max(1, Math.min(64, selection.width)),
        height: Math.max(1, Math.min(64, selection.height)),
      };
    }
    let { minX, maxX, minY, maxY } = computeVisibleTileBounds();

    if (maxX - minX + 1 > 64) {
      const cx = Math.max(1, Math.min(doc.width, Math.round(camera.x)));
      minX = Math.max(1, Math.min(doc.width - 63, cx - 32));
      maxX = Math.min(doc.width, minX + 63);
    }
    if (maxY - minY + 1 > 64) {
      const cy = Math.max(1, Math.min(doc.height, Math.round(camera.y)));
      minY = Math.max(1, Math.min(doc.height - 63, cy - 32));
      maxY = Math.min(doc.height, minY + 63);
    }

    return {
      x: minX,
      y: minY,
      z: doc.z,
      width: Math.max(1, Math.min(64, maxX - minX + 1)),
      height: Math.max(1, Math.min(64, maxY - minY + 1)),
    };
  }

  const liveMode = new LiveMappingController(
    {
      getDoc: () => doc,
      getIndex: () => projectIndex,
      getActiveBrush: () => clonePrefab(activeBrush),
      getSelectedTile: () => (selectedTile ? { ...selectedTile } : null),
      isSelectedTileExplicit: () => selectedTileExplicit,
      getControlTargetTile: () => getControlTargetTile(),
      getSelectionRect: () => (selection ? { ...selection } : null),
      getViewportCaptureBounds: () => computeViewportCaptureBounds(),
      onDocMutated: () => onDocMutated(),
      onStateChanged: () => {
        updateUI();
        scheduleRender(true);
      },
      onRequestVvFocus: () => {
        if (deskView) deskView.showInspector("live");
        if (rightCollapsed) {
          rightCollapsed = false;
          frame.classList.remove("wb2-right-collapsed");
          toggleRightBtn.setAttribute("aria-pressed", "true");
        }
        switchRightTab("live_vv");
      },
      onJumpToTile: (x, y, z) => {
        void jumpToCoord(x, y, z);
      },
      onOpenWorkspaceMap: async (relPath) => {
        if (!(await mayReplace())) return;
        if (signal.aborted) return;
        await openWorkspaceMap(relPath, 1);
        fitCamera();
      },
      onAdoptVirtualDoc: async (vdoc) => {
        if (!(await mayReplace())) return;
        if (signal.aborted) return;
        adoptDocument(vdoc);
        fitCamera();
      },
      isWorkspaceReadonly: () => workspaceReadonly,
    },
    signal,
  );

  // --- Layout Elements ---
  const frame = el("section", "wb wb2");

  // Top Bar elements
  const titleEl = el("strong", "wb-title");
  const dimsBadge = el("span", "wb2-chip mono");
  const zSelect = select([["1", "Z1"]], "1");
  zSelect.className = "wb2-z-select mono";
  zSelect.setAttribute("aria-label", "Z-Level");
  zSelect.onchange = () => {
    const nextZ = Number(zSelect.value);
    if (Number.isFinite(nextZ)) void switchOrLoadZ(nextZ);
  };

  const multiZBtn = el("button", "wb2-chip-btn", svgIcon("layers", 14), el("span", "", tr("multiZPreview")));
  multiZBtn.type = "button";
  multiZBtn.dataset.action = "multiZPreview";
  multiZBtn.title = tr("multiZPreviewTip");
  multiZBtn.hidden = doc.zLevels.length <= 1;
  multiZBtn.onclick = () => {
    multiZPreview = !multiZPreview;
    if (multiZPreview) ensureLowerZForPreview();
    updateUI();
    scheduleRender(false);
    focusCanvas();
  };

  const dmeBadge = el("button", "wb2-dme-badge mono", tr("dmeIndexing"));
  dmeBadge.type = "button";
  dmeBadge.title = tr("reindexDme");
  dmeBadge.onclick = () => void fetchProjectIndex(true);

  const roBadge = el("span", "wb2-ro-badge mono");
  roBadge.hidden = true;

  const workspaceBtn = el("button", "wb2-icon-btn", svgIcon("folder", 15));
  workspaceBtn.type = "button";
  workspaceBtn.dataset.action = "switchWorkspace";
  workspaceBtn.title = tr("switchWorkspace");
  workspaceBtn.setAttribute("aria-label", tr("switchWorkspace"));
  workspaceBtn.hidden = Boolean(api.demo);
  workspaceBtn.onclick = () => void pickAndSwitchWorkspace();

  const saveBtnLabel = el("span", "", tr("saveMap"));
  const saveBtn = el("button", "wb2-cmd primary", svgIcon("save", 15), saveBtnLabel);
  saveBtn.type = "button";
  saveBtn.dataset.action = "save";
  saveBtn.title = `${tr("saveMap")} (Ctrl+S)`;
  saveBtn.onclick = () => void saveCurrentMap();

  const openBtn = el("button", "wb2-cmd", svgIcon("open", 15), el("span", "", tr("openMap")));
  openBtn.type = "button";
  openBtn.dataset.action = "openMap";
  openBtn.title = `${tr("openMap")} (Ctrl+O)`;
  openBtn.onclick = () => openMapDialog();

  const newBtn = el("button", "wb2-cmd", svgIcon("new", 15), el("span", "", tr("new")));
  newBtn.type = "button";
  newBtn.dataset.action = "newMap";
  newBtn.onclick = () => openNewMapDialog();

  const exportBtn = el("button", "wb2-cmd", svgIcon("export", 15), el("span", "", tr("exportDmm")));
  exportBtn.type = "button";
  exportBtn.dataset.action = "export";
  exportBtn.onclick = () => openExportDialog();

  const liveBtn = el("button", "wb2-cmd wb2-live-btn", svgIcon("play", 14), el("span", "", tr("liveMode")));
  liveBtn.type = "button";
  liveBtn.dataset.action = "live";
  liveBtn.onclick = () => launchLiveMode();

  const focusBtn = el("button", "wb2-icon-btn", svgIcon("expand", 16));
  focusBtn.type = "button";
  focusBtn.dataset.action = "expand";
  focusBtn.title = tr("expand");
  focusBtn.onclick = () => {
    frame.classList.toggle("wb-focus");
    focusBtn.setAttribute("aria-pressed", String(frame.classList.contains("wb-focus")));
    scheduleRender(false);
    focusCanvas();
  };

  const toggleLeftBtn = el("button", "wb2-icon-btn", svgIcon("panelLeft", 16));
  toggleLeftBtn.type = "button";
  toggleLeftBtn.title = tr("toggleLeft");
  toggleLeftBtn.onclick = () => {
    leftCollapsed = !leftCollapsed;
    frame.classList.toggle("wb2-left-collapsed", leftCollapsed);
    toggleLeftBtn.setAttribute("aria-pressed", String(!leftCollapsed));
    scheduleRender(false);
  };

  const toggleRightBtn = el("button", "wb2-icon-btn", svgIcon("panelRight", 16));
  toggleRightBtn.type = "button";
  toggleRightBtn.title = tr("toggleRight");
  toggleRightBtn.onclick = () => {
    rightCollapsed = !rightCollapsed;
    frame.classList.toggle("wb2-right-collapsed", rightCollapsed);
    toggleRightBtn.setAttribute("aria-pressed", String(!rightCollapsed));
    scheduleRender(false);
  };

  const topbar = el(
    "header",
    "wb2-topbar",
    el("div", "wb2-top-left", toggleLeftBtn, titleEl, dimsBadge, zSelect, multiZBtn, dmeBadge, roBadge, workspaceBtn),
    el("div", "wb2-top-right", openBtn, newBtn, saveBtn, exportBtn, liveBtn, focusBtn, toggleRightBtn),
  );

  // Tool & View Ribbon
  const toolSpecs: { id: ToolId; icon: string; labelKey: string; key: string }[] = [
    { id: "brush", icon: "brush", labelKey: "brush", key: "B" },
    { id: "line", icon: "line", labelKey: "line", key: "L" },
    { id: "connect", icon: "connect", labelKey: "connectTool", key: "C" },
    { id: "rect", icon: "rect", labelKey: "rect", key: "R" },
    { id: "rect_outline", icon: "rect_outline", labelKey: "rectOutline", key: "" },
    { id: "fill", icon: "fill", labelKey: "fill", key: "F" },
    { id: "erase", icon: "erase", labelKey: "erase", key: "E" },
    { id: "select", icon: "select", labelKey: "selectBox", key: "S" },
    { id: "paste", icon: "paste", labelKey: "pasteSlot", key: "V" },
    ...desk ? [{ id: "move" as const, icon: "moveObject", labelKey: "dk_tool_move", key: "M" }] : [],
    { id: "inspect", icon: "inspect", labelKey: "inspect", key: "I" },
    { id: "pan", icon: "pan", labelKey: "pan", key: "Space" },
  ];

  const toolButtons = new Map<ToolId, HTMLButtonElement>();
  const toolGroup = el("div", "wb2-tgroup");
  for (const spec of toolSpecs) {
    const b = el("button", "wb2-tool-btn", svgIcon(spec.icon, 15));
    b.type = "button";
    b.dataset.tool = spec.id;
    b.title = `${tr(spec.labelKey)}${spec.key ? ` (${spec.key})` : ""}`;
    b.setAttribute("aria-label", tr(spec.labelKey));
    b.onclick = () => {
      if (spec.id === "paste" && !clipboard) {
        toast(tr("blockHint"));
        return;
      }
      setTool(spec.id);
      focusCanvas();
    };
    toolButtons.set(spec.id, b);
    toolGroup.append(b);
  }

  const undoBtn = el("button", "wb2-tool-btn", svgIcon("undo", 15));
  undoBtn.type = "button";
  undoBtn.dataset.action = "undo";
  undoBtn.title = `${tr("undo")} (Ctrl+Z)`;
  undoBtn.onclick = () => {
    if (doc.undo()) onDocMutated();
    focusCanvas();
  };

  const redoBtn = el("button", "wb2-tool-btn", svgIcon("redo", 15));
  redoBtn.type = "button";
  redoBtn.dataset.action = "redo";
  redoBtn.title = `${tr("redo")} (Ctrl+Y)`;
  redoBtn.onclick = () => {
    if (doc.redo()) onDocMutated();
    focusCanvas();
  };

  const rotateBtn = el("button", "wb2-tool-btn", svgIcon("rotate", 15));
  rotateBtn.type = "button";
  rotateBtn.title = `${tr("rotate")} (Q / R)`;
  rotateBtn.onclick = () => {
    rotateActive();
    focusCanvas();
  };

  const mirrorHBtn = el("button", "wb2-tool-btn", svgIcon("mirrorH", 15));
  mirrorHBtn.type = "button";
  mirrorHBtn.title = `${tr("mirrorH")} (H)`;
  mirrorHBtn.onclick = () => {
    mirrorActive("h");
    focusCanvas();
  };

  const mirrorVBtn = el("button", "wb2-tool-btn", svgIcon("mirrorV", 15));
  mirrorVBtn.type = "button";
  mirrorVBtn.title = `${tr("mirrorV")} (J)`;
  mirrorVBtn.onclick = () => {
    mirrorActive("v");
    focusCanvas();
  };

  const pasteModeBtn = el("button", "wb2-chip-btn", tr("pasteModeReplace"));
  pasteModeBtn.type = "button";
  pasteModeBtn.hidden = true;
  pasteModeBtn.onclick = () => {
    pasteMergeMode = pasteMergeMode === "replace" ? "overlay" : "replace";
    updateUI();
  };

  const smartBtn = el("button", "wb2-chip-btn", svgIcon("smart", 14), el("span", "", tr("smartReplace")));
  smartBtn.type = "button";
  smartBtn.title = tr("smartReplaceTip");
  smartBtn.onclick = () => {
    smartReplace = !smartReplace;
    updateUI();
    focusCanvas();
  };

  const gridBtn = el("button", "wb2-chip-btn", svgIcon("grid", 14), el("span", "", tr("grid")));
  gridBtn.type = "button";
  gridBtn.title = `${tr("grid")} (G)`;
  gridBtn.onclick = () => {
    showGrid = !showGrid;
    updateUI();
    scheduleRender(false);
    focusCanvas();
  };

  const areaTintBtn = el("button", "wb2-chip-btn", svgIcon("areaTint", 14), el("span", "", tr("areaTint")));
  areaTintBtn.type = "button";
  areaTintBtn.onclick = () => {
    filter.areaTint = !filter.areaTint;
    filter.areaLabels = filter.areaTint;
    updateUI();
    renderLayerPopover();
    scheduleRender(false);
    focusCanvas();
  };

  const layerPopover = el("div", "wb2-layer-popover");
  layerPopover.hidden = true;

  const layersBtn = el("button", "wb2-chip-btn", svgIcon("layers", 14), el("span", "", tr("layerFilter")));
  layersBtn.type = "button";
  layersBtn.onclick = (e) => {
    e.stopPropagation();
    layerPopover.hidden = !layerPopover.hidden;
    layersBtn.setAttribute("aria-pressed", String(!layerPopover.hidden));
    if (!layerPopover.hidden) renderLayerPopover();
  };

  const searchBtn = el("button", "wb2-chip-btn", svgIcon("search", 14), el("span", "", tr("globalSearch")));
  searchBtn.type = "button";
  searchBtn.title = `${tr("globalSearch")} (Ctrl+F)`;
  searchBtn.onclick = () => {
    searchModal.toggle(activeBrush.path);
  };

  const lintBtn = el("button", "wb2-chip-btn", svgIcon("lint", 14), el("span", "", tr("lintMap")));
  lintBtn.type = "button";
  lintBtn.dataset.action = "lint";
  lintBtn.onclick = () => void runLintCheck();

  const fitBtn = el("button", "wb2-tool-btn", svgIcon("fit", 15));
  fitBtn.type = "button";
  fitBtn.dataset.action = "fit";
  fitBtn.title = `${tr("fit")} (0)`;
  fitBtn.onclick = () => {
    fitCamera();
    focusCanvas();
  };

  const toolbar = el(
    "div",
    "wb2-toolbar",
    toolGroup,
    el("span", "wb2-sep"),
    el("div", "wb2-tgroup", undoBtn, redoBtn),
    el("span", "wb2-sep"),
    el("div", "wb2-tgroup", rotateBtn, mirrorHBtn, mirrorVBtn, pasteModeBtn),
    el("span", "wb2-sep"),
    el("div", "wb2-tgroup", smartBtn, gridBtn, areaTintBtn, layersBtn, searchBtn, lintBtn, fitBtn),
  );

  // Smart Pipe / Cable / Disposal Auto-Connect Sub-Bar
  const connectBar = el("div", "wb2-connect-bar");
  connectBar.hidden = true;

  function renderConnectBar(): void {
    const kindSpecs: { id: SmartNetworkKind; labelKey: string }[] = [
      { id: "cable", labelKey: "connectKindCable" },
      { id: "pipe", labelKey: "connectKindPipe" },
      { id: "disposal", labelKey: "connectKindDisposal" },
    ];
    const kindGroup = el("div", "wb2-connect-kinds");
    for (const ks of kindSpecs) {
      const b = el("button", "wb2-connect-kind", tr(ks.labelKey));
      b.type = "button";
      b.setAttribute("aria-pressed", String(smartKind === ks.id));
      b.onclick = () => {
        smartKind = ks.id;
        renderConnectBar();
        updateStatusBar();
        scheduleRender(false);
        focusCanvas();
      };
      kindGroup.append(b);
    }

    const presets = smartPresets[smartKind];
    const curIdx = Math.max(0, Math.min(presets.length - 1, smartPresetIdx[smartKind] ?? 0));
    smartPresetIdx[smartKind] = curIdx;

    const presetSel = el("select", "wb2-connect-preset mono");
    presetSel.setAttribute("aria-label", tr("connectPreset"));
    presets.forEach((p, idx) => {
      const text = p.label ? `${p.label} (${p.basePath.split("/").slice(-2).join("/")})` : p.basePath;
      presetSel.add(new Option(text, String(idx)));
    });
    presetSel.value = String(curIdx);
    presetSel.onchange = () => {
      const nextIdx = Number(presetSel.value) || 0;
      smartPresetIdx[smartKind] = nextIdx;
      const chosen = presets[nextIdx];
      if (smartKind === "pipe" && chosen?.pipingLayer) {
        smartPipingLayer = chosen.pipingLayer;
      }
      renderConnectBar();
      updateStatusBar();
      scheduleRender(false);
      focusCanvas();
    };

    let layerGroup: HTMLElement | null = null;
    if (smartKind === "pipe") {
      layerGroup = el("div", "wb2-connect-layers", el("span", "wb2-connect-lbl", tr("connectLayer")));
      for (const pl of [1, 2, 3, 4, 5] as const) {
        const b = el("button", "wb-pipe-pill" + (smartPipingLayer === pl ? " is-active" : ""), `L${pl}`);
        b.type = "button";
        b.onclick = () => {
          smartPipingLayer = pl;
          renderConnectBar();
          updateStatusBar();
          scheduleRender(false);
          focusCanvas();
        };
        layerGroup.append(b);
      }
    }

    const barChildren: (Node | string)[] = [
      el("span", "wb2-connect-lbl", tr("connectTool")),
      kindGroup,
      presetSel,
    ];
    if (layerGroup) barChildren.push(layerGroup);
    barChildren.push(el("span", "wb2-connect-hint", tr("connectHint")));
    connectBar.replaceChildren(...barChildren);
  }
  renderConnectBar();

  // Left Sidebar (Tabs: Types | Prefabs | Lint)
  const lintBadgeEl = el("span", "wb2-tab-badge mono", "");
  lintBadgeEl.hidden = true;

  const tabTypesBtn = el("button", "wb2-tab is-active", tr("tabTypes"));
  const tabPrefabsBtn = el("button", "wb2-tab", tr("tabPrefabs"));
  const tabLintBtn = el("button", "wb2-tab", tr("tabLint"), lintBadgeEl);
  tabTypesBtn.type = tabPrefabsBtn.type = tabLintBtn.type = "button";

  const prefabsPane = el("div", "wb2-side-pane wb2-prefabs-pane");
  const lintPane = el("div", "wb2-side-pane wb2-lint-pane");
  prefabsPane.hidden = true;
  lintPane.hidden = true;

  const switchLeftTab = (next: LeftTab) => {
    leftTab = next;
    tabTypesBtn.classList.toggle("is-active", next === "types");
    tabPrefabsBtn.classList.toggle("is-active", next === "prefabs");
    tabLintBtn.classList.toggle("is-active", next === "lint");
    treePanel.root.hidden = next !== "types";
    prefabsPane.hidden = next !== "prefabs";
    lintPane.hidden = next !== "lint";
    if (next === "prefabs") renderPrefabsPane();
    if (next === "lint") renderLintPane();
  };
  tabTypesBtn.onclick = () => switchLeftTab("types");
  tabPrefabsBtn.onclick = () => {
    switchLeftTab("prefabs");
    void loadPrefabs();
  };
  tabLintBtn.onclick = () => switchLeftTab("lint");

  const leftSidebar = el(
    "aside",
    "wb2-left",
    el("div", "wb2-side-tabs", tabTypesBtn, tabPrefabsBtn, tabLintBtn),
    treePanel.root,
    prefabsPane,
    lintPane,
  );

  // Resizable sash handles
  const leftResizer = el("div", "wb2-resizer");
  const rightResizer = el("div", "wb2-resizer wb2-right-resizer");
  wireSidebarResizer(leftResizer, "--wb-left-w", 210, 460, 1, signal);
  wireSidebarResizer(rightResizer, "--wb-right-w", 240, 480, -1, signal);

  // Minimap widget
  const minimapCanvas = el("canvas", "wb2-minimap-canvas");
  minimapCanvas.width = 164;
  minimapCanvas.height = 164;
  const minimapToggle = el("button", "wb2-minimap-toggle", "−");
  minimapToggle.type = "button";
  minimapToggle.title = "Minimap";
  const minimapBar = el(
    "div",
    "wb2-minimap-bar",
    el("span", "wb2-minimap-label", createDragGrip(), el("span", "mono", "MAP")),
    minimapToggle,
  );
  minimapBar.title = tr("dragPanelTip");
  const minimapBox = el(
    "div",
    "wb2-minimap",
    minimapBar,
    minimapCanvas,
  );
  minimapToggle.onclick = () => {
    minimapCollapsed = !minimapCollapsed;
    minimapCanvas.hidden = minimapCollapsed;
    minimapToggle.textContent = minimapCollapsed ? "+" : "−";
    if (!minimapCollapsed) scheduleRender(true);
  };

  // Interactive Minimap pan
  let minimapDragging = false;
  const panFromMinimap = (e: PointerEvent) => {
    const r = minimapCanvas.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return;
    const scale = Math.min(r.width / doc.width, r.height / doc.height);
    const mapW = doc.width * scale;
    const mapH = doc.height * scale;
    const ox = (r.width - mapW) * 0.5;
    const oy = (r.height - mapH) * 0.5;
    const u = Math.max(0, Math.min(1, (e.clientX - r.left - ox) / Math.max(1, mapW)));
    const v = Math.max(0, Math.min(1, (e.clientY - r.top - oy) / Math.max(1, mapH)));
    camera.x = 1 + u * Math.max(0, doc.width - 1);
    camera.y = 1 + (1 - v) * Math.max(0, doc.height - 1);
    scheduleRender(false);
  };
  minimapCanvas.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    minimapDragging = true;
    minimapCanvas.setPointerCapture(e.pointerId);
    panFromMinimap(e);
  }, { signal });
  minimapCanvas.addEventListener("pointermove", (e) => {
    if (minimapDragging) panFromMinimap(e);
  }, { signal });
  minimapCanvas.addEventListener("pointerup", () => {
    minimapDragging = false;
  }, { signal });
  minimapCanvas.addEventListener("pointercancel", () => {
    minimapDragging = false;
  }, { signal });

  // Center Viewport
  const viewportEl = el(
    "div",
    "wb2-viewport",
    canvas,
    layerPopover,
    searchModal.root,
    minimapBox,
    hotbar.root,
  );

  makeFloatingPanelDraggable(minimapBox, minimapBar, viewportEl, MINIMAP_POS_KEY, signal);
  makeFloatingPanelDraggable(hotbar.root, hotbar.headEl, viewportEl, HOTBAR_POS_KEY, signal);

  // Right Sidebar (Tabs: Inspector | Live VV)
  const tabInspBtn = el("button", "wb2-tab is-active", tr("tabInspector"));
  const vvTabDot = el("span", "wb2-tab-badge mono", "LIVE");
  vvTabDot.hidden = true;
  const tabLiveVvBtn = el("button", "wb2-tab", tr("tabLiveVv"), vvTabDot);
  tabInspBtn.type = tabLiveVvBtn.type = "button";
  liveMode.vvPanelEl.hidden = true;

  function switchRightTab(next: RightTab): void {
    rightTab = next;
    tabInspBtn.classList.toggle("is-active", next === "inspector");
    tabLiveVvBtn.classList.toggle("is-active", next === "live_vv");
    inspectorPanel.root.hidden = next !== "inspector";
    liveMode.vvPanelEl.hidden = next !== "live_vv";
    if (next === "live_vv" && selectedTile && liveMode.isReady) {
      void liveMode.inspectLiveTile(selectedTile.x, selectedTile.y, doc.z);
    }
  }
  tabInspBtn.onclick = () => switchRightTab("inspector");
  tabLiveVvBtn.onclick = () => switchRightTab("live_vv");

  const rightSidebar = el(
    "aside",
    "wb2-right",
    el("div", "wb2-side-tabs", tabInspBtn, tabLiveVvBtn),
    inspectorPanel.root,
    liveMode.vvPanelEl,
  );

  const workspaceEl = el(
    "div",
    "wb2-workspace",
    leftSidebar,
    leftResizer,
    viewportEl,
    liveMode.splitResizerEl,
    liveMode.splitPaneEl,
    rightResizer,
    rightSidebar,
  );

  // Status Bar
  const coordStatus = el("span", "wb2-stat mono", "X 1 Y 1 Z 1");
  const zoomOutBtn = el("button", "wb2-stat-btn", "−");
  const zoomLabel = el("button", "wb2-stat-btn mono", "100%");
  const zoomInBtn = el("button", "wb2-stat-btn", "+");
  zoomOutBtn.type = zoomLabel.type = zoomInBtn.type = "button";
  zoomOutBtn.onclick = () => zoomBy(1 / 1.25);
  zoomInBtn.onclick = () => zoomBy(1.25);
  zoomLabel.onclick = () => {
    camera.zoom = 32;
    updateStatusBar();
    scheduleRender(false);
  };

  const backendStatus = el("span", "wb2-stat wb2-backend mono", renderer.backend.toUpperCase());
  backendStatus.title = renderer.backend === "webgl2"
    ? tr("backendWebgl2Tip")
    : tr("backendCanvas2dTip");
  const brushStatus = el("span", "wb2-stat wb2-brush-stat mono", "");
  const modStatus = el("span", "wb2-mod-pill", "");
  modStatus.hidden = true;
  const editsStatus = el("span", "wb2-stat mono", "");
  const atlasStatus = el("span", "wb2-stat mono", "");

  const statusbar = el(
    "footer",
    "wb2-statusbar",
    el("div", "wb2-stat-group", coordStatus, el("div", "wb2-zoom-ctrl", zoomOutBtn, zoomLabel, zoomInBtn), backendStatus),
    el("div", "wb2-stat-group", modStatus, brushStatus),
    el("div", "wb2-stat-group", editsStatus, atlasStatus),
  );

  // Dismissible notice shown when workspace has no .dme codebase
  const noDmeBanner = el("div", "wb-nodme-banner");
  noDmeBanner.setAttribute("role", "status");
  noDmeBanner.hidden = true;
  const noDmeDismissBtn = el("button", "wb-nodme-dismiss", "×");
  noDmeDismissBtn.type = "button";
  noDmeDismissBtn.title = tr("noDmeBannerDismiss");
  noDmeDismissBtn.setAttribute("aria-label", tr("noDmeBannerDismiss"));
  noDmeDismissBtn.onclick = () => {
    noDmeBannerDismissed = true;
    noDmeBanner.hidden = true;
    scheduleRender(false);
  };
  const noDmeSwitchBtn = el(
    "button",
    "wb-mini-btn primary",
    svgIcon("folder", 13),
    el("span", "", tr("switchWorkspace")),
  );
  noDmeSwitchBtn.type = "button";
  noDmeSwitchBtn.hidden = Boolean(api.demo);
  noDmeSwitchBtn.onclick = () => void pickAndSwitchWorkspace();
  noDmeBanner.append(
    el("span", "wb-nodme-pill mono", tr("noDmeBannerTitle")),
    el("span", "wb-nodme-msg", tr("noDmeBannerBody")),
    noDmeSwitchBtn,
    noDmeDismissBtn,
  );

  const deskHandle: EditorHandle | undefined = desk && deskInspector && {
    desk, signal, atlas, tr, hotbar,
    tree: treePanel,
    inspector: deskInspector,
    search: searchModal,
    state: () => ({
      doc, filter, camera, tool, clipboard, selection, lintDone, index: projectIndex, brush: activeBrush, stamp: activeStamp, tile: selectedTile,
      tileChosen: selectedTileExplicit, hover: hoverTile, readonly: workspaceReadonly, lint: lintIssues, lintBusy: lintLoading,
      lintMissesEdits: doc.dirty && lintReadsFile(doc) && !lintFellBack,
      canSwitchProject: !api.demo && !workspaceReadonly, draftFailed: session.draftFailed,
    }),
    maps: () => maps.list.map((item) => ({
      id: item.id, name: sessionName(item) || tr("untitled"), path: item.doc?.path ?? item.note.path ?? "", dirty: maps.dirty(item),
      active: item === (maps.active ?? wanted), fixed: maps.list.length === 1 && maps.replaceable(item),
    })),
    parts: {
      frame, connectBar, zSelect, workspace: workspaceEl, viewport: viewportEl, liveBar: liveMode.barEl, banner: noDmeBanner, prefabs: prefabsPane,
      live: liveMode.vvPanelEl, splitSash: liveMode.splitResizerEl, split: liveMode.splitPaneEl, undo: undoBtn, redo: redoBtn, save: saveBtn,
      goLive: liveBtn, rotate: rotateBtn, mirrorH: mirrorHBtn, mirrorV: mirrorVBtn, pasteMode: pasteModeBtn, smart: smartBtn, grid: gridBtn,
      areaTint: areaTintBtn, layers: layersBtn, multiZ: multiZBtn, minimap: minimapCanvas, tools: toolButtons,
    },
    act: {
      mutated: () => onDocMutated(),
      setTool: (next: string) => setTool(next as ToolId),
      setBrush: (prefab: PrefabDto) => inspectorCallbacks.onPickPrefab(prefab),
      pickOnce: () => {
        pickNext = !pickNext;
        updateModifierBadge();
        scheduleRender(false);
      },
      stampTile: (x: number, y: number) => inspectorCallbacks.onCopyTileStamp(x, y),
      copyTile: (x: number, y: number) => {
        clipboard = doc.copyRegion(x, y, x, y);
        updateUI();
        if (leftTab === "prefabs") renderPrefabsPane();
      },
      pasteAt: (x: number, y: number) => {
        if (clipboard && doc.pasteBlock(x, y, clipboard, pasteMergeMode, projectIndex) > 0) onDocMutated();
      },
      saveTile: (x: number, y: number) => void saveClipboardAsPrefab(doc.copyRegion(x, y, x, y)),
      findAll: (path: string) => searchModal.find(path, "exact"),
      openSearch: () => searchModal.open(activeBrush.path),
      showInTypes: (path: string) => {
        desk.saveLayout({ leftTab: "types", leftOpen: true });
        deskView?.relabel();
        activeStamp = null;
        activeBrush = makePrefab(path);
        treePanel.revealPath(path);
        setTool("brush");
      },
      openMap: (path: string, at?: Crop) => {
        deskAttachedAction = true;
        run(async () => {
          if (!(await mayReplace())) return;
          await openWorkspaceMap(path, at?.z ?? 1, at && { centerX: at.x + at.width / 2, centerY: at.y + at.height / 2, zoom: 32 });
        });
      },
      showMap: (id: string) => {
        const next = maps.list.find((item) => item.id === id);
        if (next) {
          deskAttachedAction = true;
          void showSession(next);
        }
      },
      closeMap: (id: string) => {
        const target = maps.list.find((item) => item.id === id);
        if (target) {
          deskAttachedAction = true;
          run(() => closeSession(target));
        }
      },
      openDialog: () => openMapDialog(),
      newDialog: () => openNewMapDialog(),
      exportDialog: () => openExportDialog(),
      rescan: () => void fetchProjectIndex(true),
      switchProject: () => void pickAndSwitchWorkspace(),
      runLint: () => void runLintCheck(),
      clearLint: () => {
        lintIssues = [];
        lintDone = false;
        applyLintHighlights();
        renderLintPane();
      },
      jump: (x: number, y: number, z: number) => {
        desk.showMap();
        void jumpToCoord(x, y, z);
      },
      stepLevel: (step: number) => {
        const next = doc.zLevels[doc.zLevels.indexOf(doc.z) + step];
        if (next !== undefined) void switchOrLoadZ(next);
      },
      zoom: (factor: number) => zoomBy(factor),
      zoomReset: () => zoomLabel.click(),
      fit: () => fitCamera(),
      toggleLayers: (categories: LayerCategory[]) => {
        const shown = !categories.some((category) => filter.visible[category]);
        for (const category of categories) filter.visible[category] = shown;
        renderLayerPopover();
        inspectorPanel.refresh();
        scheduleRender(true);
      },
      deselect: () => {
        selection = null;
        updateUI();
        scheduleRender(false);
      },
      selectTile: (x: number, y: number, index: number) => {
        selectTile(x, y);
        deskInspector.select(index);
      },
      loadPrefabs: () => {
        leftTab = "prefabs";
        renderPrefabsPane();
        void loadPrefabs();
      },
      redraw: () => scheduleRender(true),
    },
  };

  if (!deskHandle) frame.append(topbar, toolbar, connectBar, liveMode.barEl, noDmeBanner, workspaceEl, statusbar);
  root.replaceChildren(frame);

  // --- Layer Filter Popover Renderer ---
  function renderLayerPopover(): void {
    const presetRow = el("div", "wb2-lp-presets");
    const presetIds: LayerPresetId[] = ["all", "structure", "atmos", "power", "areas", "playview"];
    for (const pid of presetIds) {
      const b = el("button", "wb-mini-btn", tr(`preset_${pid}`));
      b.type = "button";
      b.onclick = () => {
        filter = applyLayerPreset(pid, filter);
        renderLayerPopover();
        updateUI();
        scheduleRender(true);
      };
      presetRow.append(b);
    }

    const table = el("div", "wb2-lp-table");
    table.append(
      el("div", "wb2-lp-head", el("span", "", tr("layerFilter")), el("span", "", tr("visibleCol")), el("span", "", tr("lockedCol"))),
    );
    for (const cat of ALL_LAYER_CATEGORIES) {
      const visChk = input("", "checkbox");
      visChk.checked = filter.visible[cat];
      visChk.onchange = () => {
        filter.visible[cat] = visChk.checked;
        scheduleRender(true);
        inspectorPanel.refresh();
      };
      const lockChk = input("", "checkbox");
      lockChk.checked = filter.locked[cat];
      lockChk.onchange = () => {
        filter.locked[cat] = lockChk.checked;
        inspectorPanel.refresh();
      };
      table.append(el("div", "wb2-lp-row", el("span", "", tr(`cat_${cat}`)), visChk, lockChk));
    }

    const pipeRow = el("div", "wb2-lp-pipes");
    for (const pl of [1, 2, 3, 4, 5] as const) {
      const b = el("button", "wb-pipe-pill" + (filter.pipeLayers[pl] ? " is-active" : ""), `L${pl}`);
      b.type = "button";
      b.onclick = () => {
        filter.pipeLayers[pl] = !filter.pipeLayers[pl];
        renderLayerPopover();
        scheduleRender(false);
      };
      pipeRow.append(b);
    }

    const closeBtn = el("button", "wb-icon-mini", "×");
    closeBtn.type = "button";
    closeBtn.onclick = () => {
      layerPopover.hidden = true;
      layersBtn.setAttribute("aria-pressed", "false");
    };

    layerPopover.replaceChildren(
      el("div", "wb2-lp-top", el("strong", "", tr("layerFilter")), closeBtn),
      el("div", "wb2-lp-sec-label", tr("layerPreset")),
      presetRow,
      table,
      el("div", "wb2-lp-sec-label", tr("pipeLayersLabel")),
      pipeRow,
    );
  }

  // Close layer popover on outside click
  document.addEventListener("pointerdown", (e) => {
    if (!layerPopover.hidden && !layerPopover.contains(e.target as Node) && !layersBtn.contains(e.target as Node)) {
      layerPopover.hidden = true;
      layersBtn.setAttribute("aria-pressed", "false");
    }
  }, { signal });

  // --- Prefabs Pane ---
  async function loadPrefabs(): Promise<void> {
    if (!api.demo) {
      try {
        const resp = await api.request<SavedPrefab[] | { prefabs: SavedPrefab[] }>("atelier/prefabs/list", {
          signal,
        });
        const list = Array.isArray(resp) ? resp : resp?.prefabs;
        if (Array.isArray(list)) {
          savedPrefabs = list;
          renderPrefabsPane();
          return;
        }
      } catch {
        // Fallback to local prefabs when backend route isn't active
      }
    }
    try {
      const raw = localStorage.getItem(LOCAL_PREFABS_KEY);
      savedPrefabs = raw ? JSON.parse(raw) : [];
    } catch {
      savedPrefabs = [];
    }
    renderPrefabsPane();
  }

  async function saveClipboardAsPrefab(block = clipboard): Promise<void> {
    if (!block) {
      toast(tr("blockHint"), true);
      return;
    }
    const suggested = block.label || `Prefab ${block.width}x${block.height}`;
    const name = desk ? await askName(suggested) : prompt(tr("prefabNamePrompt"), suggested);
    if (!name || !name.trim()) return;
    const item: SavedPrefab = {
      id: `pf-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      name: name.trim(),
      width: block.width,
      height: block.height,
      created_at: Date.now(),
      tiles: block.tiles.map((t) => cloneStack(t)),
    };

    let savedRemotely = false;
    if (!api.demo) {
      try {
        const res = await api.request<SavedPrefab | { prefab?: SavedPrefab }>("atelier/prefabs/save", {
          method: "POST",
          body: {
            id: item.id,
            name: item.name,
            width: item.width,
            height: item.height,
            tiles: item.tiles,
          },
          signal,
        });
        const stored = res && "prefab" in res && res.prefab ? res.prefab : (res as SavedPrefab);
        if (stored?.id) {
          item.id = stored.id;
          item.created_at = stored.created_at ?? item.created_at;
        }
        savedRemotely = true;
      } catch {
        // fallback to localStorage
      }
    }
    savedPrefabs.unshift(item);
    if (!savedRemotely) {
      try {
        localStorage.setItem(LOCAL_PREFABS_KEY, JSON.stringify(savedPrefabs.slice(0, 50)));
      } catch {
        // ignore
      }
    }
    toast(tr("prefabSaved"));
    renderPrefabsPane();
  }

  function askName(suggested: string): Promise<string | undefined> {
    return new Promise((resolve) => {
      const name = input(suggested);
      const dialog = modal("dk_saveTile", form("dk_save", [field("dk_name", name)], () => {
        resolve(name.value);
        dialog.close();
      }));
      dialog.addEventListener("close", () => resolve(undefined), { once: true });
      name.select();
    });
  }

  async function deleteSavedPrefab(id: string): Promise<void> {
    if (!api.demo) {
      try {
        await api.request("atelier/prefabs/delete", {
          method: "POST",
          body: { id },
          signal,
        });
      } catch {
        // continue removing locally
      }
    }
    savedPrefabs = savedPrefabs.filter((p) => p.id !== id);
    try {
      localStorage.setItem(LOCAL_PREFABS_KEY, JSON.stringify(savedPrefabs.slice(0, 50)));
    } catch {
      // ignore
    }
    toast(tr("prefabDeleted"));
    renderPrefabsPane();
  }

  function renderPrefabsPane(): void {
    const saveClipBtn = el("button", "primary wb-mini-btn", "+ " + tr("savePrefabBtn"));
    saveClipBtn.type = "button";
    saveClipBtn.disabled = !clipboard;
    saveClipBtn.onclick = () => void saveClipboardAsPrefab();

    const list = el("div", "wb2-prefab-list");
    if (!savedPrefabs.length) {
      list.append(muted(tr("prefabsEmpty")));
    } else {
      for (const pf of savedPrefabs) {
        const del = el("button", "wb-icon-mini danger", "×");
        del.type = "button";
        del.title = tr("remove");
        del.onclick = (e) => {
          e.stopPropagation();
          void deleteSavedPrefab(pf.id);
        };
        const card = el(
          "div",
          "wb2-prefab-card",
          el(
            "div",
            "wb2-prefab-info",
            el("strong", "", pf.name),
            mono(`${pf.width}×${pf.height}`),
          ),
          del,
        );
        card.onclick = () => {
          clipboard = {
            width: pf.width,
            height: pf.height,
            tiles: pf.tiles.map((t) => cloneStack(t)),
            label: pf.name,
          };
          setTool("paste");
          focusCanvas();
        };
        list.append(card);
      }
    }
    prefabsPane.replaceChildren(el("div", "wb2-pane-head", saveClipBtn), list);
  }

  // --- Lint Pane ---
  /** The server checks the file, a map without one is checked here with its edits */
  function lintReadsFile(doc: MapDocument): boolean {
    return Boolean(!api.demo && doc.path && doc.sha256 && !doc.isMerged);
  }

  async function runLintCheck(): Promise<void> {
    if (lintLoading) return;
    const target = session, doc = session.doc!;
    let issues: LintIssue[] = [];
    lintLoading = true;
    if (desk) desk.showList("problems");
    else switchLeftTab("lint");
    if (leftCollapsed) {
      leftCollapsed = false;
      frame.classList.remove("wb2-left-collapsed");
    }
    renderLintPane();

    try {
      lintFellBack = false;
      if (lintReadsFile(doc)) {
        try {
          const resp = await api.request<LintResponse>("atelier/dmm/lint", {
            method: "POST",
            body: {
              path: doc.path,
              z: doc.z,
              ...(projectIndex?.dme ? { dme: projectIndex.dme } : {}),
              max_issues: 500,
            },
            signal,
          });
          issues = resp.issues ?? [];
        } catch {
          lintFellBack = true;
          issues = runLocalLint(doc, projectIndex);
        }
      } else {
        issues = runLocalLint(doc, projectIndex);
      }
      if (session !== target || session.doc !== doc) {
        if (target.doc === doc) Object.assign(target, { lint: issues, lintDone: true });
        return;
      }
      lintIssues = issues;
      applyLintHighlights();
      lintDone = true;
    } finally {
      lintLoading = false;
      renderLintPane();
    }
  }

  function applyLintHighlights(): void {
    doc.lintHighlights.clear();
    const rank = { info: 1, warning: 2, error: 3 };
    for (const iss of lintIssues) {
      if (iss.z !== doc.z || !doc.contains(iss.x, iss.y)) continue;
      const idx = doc.tileIndex(iss.x, iss.y);
      const prev = doc.lintHighlights.get(idx);
      const sev = (iss.severity === "error" || iss.severity === "warning" ? iss.severity : "info") as "error" | "warning" | "info";
      if (!prev || rank[sev] > rank[prev]) {
        doc.lintHighlights.set(idx, sev);
      }
    }
    if (lintIssues.length > 0) {
      lintBadgeEl.textContent = String(lintIssues.length);
      lintBadgeEl.hidden = false;
    } else {
      lintBadgeEl.hidden = true;
    }
    scheduleRender(true);
  }

  function renderLintPane(): void {
    if (deskView) {
      deskView.problems();
      return;
    }
    const runBtn = el("button", "primary wb-mini-btn", lintLoading ? tr("lintRunning") : tr("lintMap"));
    runBtn.type = "button";
    runBtn.disabled = lintLoading;
    runBtn.onclick = () => void runLintCheck();

    const clearBtn = el("button", "wb-mini-btn", tr("clearHighlight"));
    clearBtn.type = "button";
    clearBtn.disabled = lintIssues.length === 0;
    clearBtn.onclick = () => {
      lintIssues = [];
      applyLintHighlights();
      renderLintPane();
    };

    let errors = 0;
    let warnings = 0;
    let infos = 0;
    for (const i of lintIssues) {
      if (i.severity === "error") errors++;
      else if (i.severity === "warning") warnings++;
      else infos++;
    }

    const summaryText = lintIssues.length === 0
      ? tr("lintClean")
      : tr("lintSummary")
        .replace("{e}", String(errors))
        .replace("{w}", String(warnings))
        .replace("{i}", String(infos));

    const list = el("div", "wb2-lint-list");
    for (const iss of lintIssues.slice(0, 300)) {
      const card = el(
        "button",
        `wb2-lint-item sev-${iss.severity}`,
        el("div", "wb2-lint-top", mono(`(${iss.x},${iss.y},Z${iss.z})`), el("span", "mono", iss.code)),
        el("div", "wb2-lint-msg", iss.message),
      );
      card.type = "button";
      card.onclick = () => void jumpToCoord(iss.x, iss.y, iss.z);
      list.append(card);
    }

    lintPane.replaceChildren(
      el("div", "wb2-pane-head", runBtn, clearBtn),
      el("div", "wb2-lint-summary mono", summaryText),
      list,
    );
  }

  // --- Project Index (.dme) Loading ---
  async function fetchProjectIndex(forceRefresh = false): Promise<void> {
    if (api.demo) {
      noDmeBanner.hidden = true;
      dmeBadge.textContent = tr("dmeFallback");
      syncTreeAndHotbar();
      return;
    }
    if (!forceRefresh && sessionIndex && sessionIndex.types && typeof sessionIndex.types === "object") {
      const idx = sessionIndex;
      projectIndex = idx;
      noDmeBanner.hidden = true;
      atlas.setIndex(idx);
      dmeBadge.textContent = tr("dmeReady")
        .replace("{n}", String(idx.type_count ?? Object.keys(idx.types).length))
        .replace("{ms}", String(idx.parse_ms ?? 0));
      dmeBadge.title = `${idx.dme || ".dme"} · ${tr("reindexDme")}`;
      dmeBadge.classList.add("is-ready");
      smartPresets = detectSmartPresets(idx);
      renderConnectBar();
      syncTreeAndHotbar();
      return;
    }
    if (forceRefresh) {
      noDmeBannerDismissed = false;
    }
    dmeBadge.textContent = tr("dmeIndexing");
    try {
      const dmeList = await api.request<{ dmes?: string[]; default?: string | null }>("atelier/project/dmes", {
        signal,
      });
      if (signal.aborted) return;
      if (Array.isArray(dmeList?.dmes) && dmeList.dmes.length === 0) {
        projectIndex = undefined;
        sessionIndex = undefined;
        dmeBadge.textContent = tr("dmeFallback");
        dmeBadge.title = tr("reindexDme");
        dmeBadge.classList.remove("is-ready");
        noDmeBanner.hidden = noDmeBannerDismissed;
        syncTreeAndHotbar();
        scheduleRender(false);
        return;
      }
      noDmeBanner.hidden = true;
    } catch {
      // Fall through to project/index if project/dmes probe is unavailable
    }
    try {
      const idx = await api.request<ProjectIndexV2>("atelier/project/index", {
        query: forceRefresh ? { refresh: 1 } : undefined,
        signal,
      });
      if (signal.aborted) return;
      if (idx && idx.types && typeof idx.types === "object") {
        projectIndex = idx;
        sessionIndex = idx;
        noDmeBanner.hidden = true;
        atlas.setIndex(idx);
        inspectorPanel.clearTypeVarsCache();
        dmeBadge.textContent = tr("dmeReady")
          .replace("{n}", String(idx.type_count ?? Object.keys(idx.types).length))
          .replace("{ms}", String(idx.parse_ms ?? 0));
        dmeBadge.title = `${idx.dme || ".dme"} · ${tr("reindexDme")}`;
        dmeBadge.classList.add("is-ready");
        smartPresets = detectSmartPresets(idx);
        smartPresetIdx.cable = Math.min(smartPresetIdx.cable, Math.max(0, smartPresets.cable.length - 1));
        smartPresetIdx.pipe = Math.min(smartPresetIdx.pipe, Math.max(0, smartPresets.pipe.length - 1));
        smartPresetIdx.disposal = Math.min(smartPresetIdx.disposal, Math.max(0, smartPresets.disposal.length - 1));
        smartPipingLayer = smartPresets.pipe[smartPresetIdx.pipe]?.pipingLayer ?? smartPipingLayer;
        renderConnectBar();
        syncTreeAndHotbar();
        renderer.invalidateAll();
        scheduleRender(true);
        return;
      }
    } catch {
      // Graceful fallback when workspace has no .dme
    }
    if (!signal.aborted) {
      dmeBadge.textContent = tr("dmeFallback");
      dmeBadge.classList.remove("is-ready");
      syncTreeAndHotbar();
    }
  }

  function syncTreeAndHotbar(): void {
    const mapPaths = doc.collectAllPaths();
    treePanel.setData(projectIndex, mapPaths);
    treePanel.setActivePath(activeBrush.path);
    const available = new Set<string>(mapPaths);
    if (projectIndex?.types) {
      for (const k of Object.keys(projectIndex.types)) available.add(k);
    }
    hotbar.syncAvailablePaths(available);
    deskView?.sync();
  }

  // --- Dynamic Workspace Switching & Local File Picker ---
  async function switchWorkspacePath(targetPath: string): Promise<SetWorkspaceResponse> {
    const resp = await api.request<SetWorkspaceResponse>("system/workspace", {
      method: "POST",
      body: { path: targetPath },
      signal,
    });
    projectIndex = undefined;
    sessionIndex = undefined;
    noDmeBannerDismissed = false;
    atlas.setIndex(undefined);
    inspectorPanel.clearTypeVarsCache();
    renderer.invalidateAll();
    return resp;
  }

  async function pickAndSwitchWorkspace(onSwitched?: () => void): Promise<boolean> {
    try {
      const picked = await pickOsPath(
        {
          kind: "folder",
          title: tr("switchWorkspace"),
        },
        signal,
      );
      if (picked === null) {
        toast(tr("pickerUnavailable"), true);
        return false;
      }
      if (picked.cancelled || !picked.path) return false;
      const ws = await switchWorkspacePath(picked.path);
      await fetchProjectIndex(true);
      toast(tr("workspaceSwitched").replace("{path}", ws.workspace_root));
      onSwitched?.();
      return true;
    } catch (err) {
      if (!(err instanceof DOMException && err.name === "AbortError")) {
        toast((err as Error).message || tr("error"), true);
      }
      return false;
    }
  }

  function openLocalDmmFilePicker(onOpened?: () => void): void {
    const fileInp = input("", "file");
    fileInp.accept = ".dmm";
    fileInp.multiple = true;
    fileInp.hidden = true;
    fileInp.addEventListener("cancel", () => fileInp.remove(), { once: true });
    fileInp.onchange = async () => {
      const pickedFiles = Array.from(fileInp.files ?? []);
      fileInp.remove();
      if (pickedFiles.length === 0) return;
      try {
        if (!(await mayReplace())) return;
        if (pickedFiles.length === 1) {
          const f = pickedFiles[0];
          const text = await f.text();
          const layers = parseAllDmmZLevels(text, f.name);
          const nextDoc = MapDocument.fromFullMap(layers[0]);
          for (let i = 1; i < layers.length; i++) {
            nextDoc.loadZLevel(layers[i], { switchTo: false, targetZ: layers[i].z });
          }
          nextDoc.switchZ(layers[0].z);
          nextDoc.savedRevision = nextDoc.revision;
          adoptDocument(nextDoc);
          fitCamera();
          toast(`${f.name} (${doc.width}×${doc.height} · Z${doc.z})`);
        } else {
          pickedFiles.sort((a, b) => naturalNameCompare(a.name, b.name));
          const loaded = await Promise.all(
            pickedFiles.map(async (f) => ({ name: f.name, text: await f.text() })),
          );
          const nextDoc = MapDocument.mergeParsedMaps(loaded);
          adoptDocument(nextDoc);
          fitCamera();
          toast(
            tr("mergeOpenedToast")
              .replace("{n}", String(pickedFiles.length))
              .replace("{w}", String(doc.width))
              .replace("{h}", String(doc.height))
              .replace("{z}", String(doc.zLevels.length)),
          );
        }
        onOpened?.();
      } catch (e) {
        toast((e as Error).message || tr("error"), true);
      }
    };
    document.body.append(fileInp);
    fileInp.click();
  }

  // --- Map Loading, Switching Z, Multi-Z Merge, New Map, Save, Export ---
  const loadingLevels = new WeakMap<MapDocument, Map<number, Promise<boolean>>>();

  async function requestMap(path: string, z: number): Promise<FullMapResponse> {
    return api.request<FullMapResponse>("atelier/dmm/map", { method: "POST", body: { path, z }, signal });
  }

  async function ensureZLoaded(targetZ: number, target = doc): Promise<boolean> {
    if (target.hasZLoaded(targetZ)) return true;
    if (!target.zLevels.includes(targetZ) || api.demo) return false;
    const loading = loadingLevels.get(target) ?? new Map<number, Promise<boolean>>();
    loadingLevels.set(target, loading);
    const inflight = loading.get(targetZ);
    if (inflight) return inflight;

    const srcInfo = target.zSources?.get(targetZ);
    const reqPath = srcInfo ? srcInfo.path : target.path;
    const reqZ = srcInfo ? srcInfo.sourceZ : targetZ;
    if (!reqPath) return false;

    const job = (async () => {
      try {
        const resp = await requestMap(reqPath, reqZ);
        if (signal.aborted) return false;
        // Levels of two versions of a file must not end up in one map
        if (desk && !srcInfo && target.sha256 && resp.sha256 !== target.sha256) return false;
        if (srcInfo) {
          target.loadZLevelPadded(resp, targetZ, false);
        } else {
          target.loadZLevel(resp, { switchTo: false, targetZ });
        }
        if (target === doc) scheduleRender(true);
        return true;
      } catch {
        return false;
      } finally {
        loading.delete(targetZ);
      }
    })();

    loading.set(targetZ, job);
    return job;
  }

  function ensureLowerZForPreview(): void {
    const shown = doc;
    if (!multiZPreview || doc.z <= 1 || api.demo) return;
    const z1 = doc.z - 1;
    const z2 = doc.z - 2;
    const needsZ1 = doc.zLevels.includes(z1) && !doc.hasZLoaded(z1);
    const needsZ2 = z2 >= 1 && doc.zLevels.includes(z2) && !doc.hasZLoaded(z2);
    if (!needsZ1 && !needsZ2) return;
    if (!doc.hasOpenspaceTurf(doc.z)) return;
    if (needsZ1) {
      void ensureZLoaded(z1).then((ok) => {
        if (
          ok &&
          shown === doc &&
          multiZPreview &&
          doc.z === z1 + 1 && doc.z > 2 &&
          doc.zLevels.includes(z2) &&
          !doc.hasZLoaded(z2) &&
          doc.hasOpenspaceTurf(z1)
        ) {
          void ensureZLoaded(z2);
        }
      });
    } else if (needsZ2 && doc.hasOpenspaceTurf(z1)) {
      void ensureZLoaded(z2);
    }
  }

  async function ensureAllZLoaded(doc: MapDocument): Promise<void> {
    if (!doc.zSources || doc.zSources.size === 0) return;
    for (const zl of doc.zLevels) {
      if (!doc.hasZLoaded(zl)) {
        const ok = await ensureZLoaded(zl, doc);
        if (!ok) {
          throw new Error(`Failed to load Z${zl}`);
        }
      }
    }
  }

  async function openWorkspaceMap(
    path: string,
    z = 1,
    focusCoord?: { centerX: number; centerY: number; zoom?: number },
  ): Promise<void> {
    const open = desk && maps.byPath(path);
    if (open) {
      await showSession(open);
    } else {
      const resp = await requestMap(path, z);
      if (signal.aborted) return;
      const again = desk && maps.byPath(path);
      if (again) await showSession(again);
      else adoptDocument(MapDocument.fromFullMap(resp));
    }
    if (signal.aborted || doc.path !== path) return;
    if (focusCoord) {
      if (doc.z !== z) await switchOrLoadZ(z);
      camera.x = Math.max(1, Math.min(doc.width, focusCoord.centerX));
      camera.y = Math.max(1, Math.min(doc.height, focusCoord.centerY));
      camera.zoom = focusCoord.zoom ?? 32;
      scheduleRender(true);
    } else if (!open) {
      fitCamera();
    }
    if (!open) toast(`${path} (${doc.width}×${doc.height} · Z${doc.z})`);
  }

  async function openMergedWorkspaceMaps(
    paths: string[],
    label?: string,
    zNames?: string[],
  ): Promise<void> {
    if (paths.length === 0) return;
    if (paths.length === 1 && (!zNames || zNames.length === 0)) {
      await openWorkspaceMap(paths[0], 1);
      return;
    }
    const resp = await api.request<MergeMapResponse>("atelier/dmm/merge", {
      method: "POST",
      body: { paths },
      signal,
    });
    if (signal.aborted) return;
    adoptDocument(MapDocument.fromMergedMap(resp, label, zNames));
    fitCamera();
    toast(
      tr("mergeOpenedToast")
        .replace("{n}", String(paths.length))
        .replace("{w}", String(doc.width))
        .replace("{h}", String(doc.height))
        .replace("{z}", String(doc.zLevels.length)),
    );
  }

  async function switchOrLoadZ(targetZ: number): Promise<void> {
    const shown = doc;
    if (doc.hasZLoaded(targetZ)) {
      doc.switchZ(targetZ);
    } else if (!api.demo && (doc.zSources?.has(targetZ) || doc.path)) {
      const ok = await ensureZLoaded(targetZ);
      if (signal.aborted || shown !== doc) return;
      if (!ok || !doc.switchZ(targetZ)) {
        toast(tr("error"), true);
        zSelect.value = String(doc.z);
        return;
      }
    } else {
      return;
    }
    ensureLowerZForPreview();
    searchModal.syncHighlightsForActiveZ();
    applyLintHighlights();
    syncTreeAndHotbar();
    inspectorPanel.refresh();
    liveMode.onTileSelected(selectedTile);
    updateUI();
    scheduleRender(true);
  }

  /** Another map takes the place of the shown one, or its own tab where maps have tabs */
  async function mayReplace(): Promise<boolean> {
    return Boolean(desk) || !doc.dirty || await confirmModal(tr("discard"), { danger: true, signal });
  }

  function adoptDocument(next: MapDocument): void {
    if (desk && maps.active && !maps.replaceable(session)) {
      leaveSession();
      enterSession(maps.add(next));
      return;
    }
    if (maps.active) maps.replace(session, next);
    enterSession(maps.active ?? maps.add(next));
  }

  let wanted: MapSession | undefined;
  async function showSession(next: MapSession): Promise<void> {
    wanted = next;
    if (next === session && maps.active) {
      setBusy("");
      return;
    }
    if (!next.doc) {
      setBusy(sessionName(next));
      await loadSession(next);
      if (wanted === next || !wanted) setBusy("");
    }
    if (signal.aborted || wanted !== next || !next.doc || !maps.list.includes(next)) return;
    if (maps.active) leaveSession();
    enterSession(next);
    if (!next.camera) fitCamera();
  }

  function setBusy(name: string): void {
    frame.inert = Boolean(name);
    deskView?.busy(name);
  }

  /** Writes back everything that belongs to the shown map */
  function leaveSession(): void {
    settlePointer();
    clearTimeout(autosaveTimer);
    if (desk) maps.keep(session);
    Object.assign(session, {
      camera: { ...camera }, selection, tile: selectedTile, tileChosen: selectedTileExplicit, multiZ: multiZPreview,
      lint: lintIssues, lintDone, hits: searchModal.memo(),
    });
  }

  function enterSession(next: MapSession): void {
    wanted = undefined;
    session = maps.active = next;
    doc = next.doc!;
    doc.markAllDirty();
    if (next.camera) Object.assign(camera, next.camera);
    multiZPreview = next.multiZ;
    selection = next.selection;
    selectedTile = next.tile ?? { x: Math.ceil(doc.width / 2), y: Math.ceil(doc.height / 2) };
    selectedTileExplicit = next.tileChosen;
    lintIssues = next.lint;
    lintDone = next.lintDone;
    if (next.hits) searchModal.recall(next.hits);
    else searchModal.clearHighlights();
    applyLintHighlights();
    deskView?.problems();
    renderer.invalidateAll();
    syncTreeAndHotbar();
    inspectorPanel.setTile(selectedTile);
    liveMode.onTileSelected(selectedTile);
    updateUI();
    ensureLowerZForPreview();
    if (desk) maps.remember();
    scheduleRender(true);
  }

  // A second load would replace a document that may have edits already
  const loadingSessions = new WeakMap<MapSession, Promise<void>>();
  function loadSession(next: MapSession): Promise<void> {
    const job = loadingSessions.get(next) ?? readSession(next).finally(() => loadingSessions.delete(next));
    loadingSessions.set(next, job);
    return job;
  }

  async function readSession(next: MapSession): Promise<void> {
    const snap = maps.drafts.read(next.id);
    try {
      const loaded = snap ? await docFromDraft(snap) : MapDocument.fromFullMap(await requestMap(next.note.path!, next.note.z));
      if (signal.aborted) return;
      next.doc = loaded;
      next.multiZ = loaded.zLevels.length > 1;
      if (snap) toast(t(snap.sha256 !== loaded.sha256 ? "dk_fileChanged" : "dk_editsBack", { name: sessionName(next) }));
    } catch (e) {
      if (signal.aborted) return;
      if (snap) {
        modal(
          sessionName(next), el("p", "", t("dk_draftKept")), el("p", "muted", (e as Error).message),
          row(action(tr("exportDraft"), () => downloadDraft(next))),
        );
      } else toast(`${sessionName(next)}: ${(e as Error).message}`, true);
    }
  }

  /** Every level with edits has to be there first, edits for a missing one would be dropped */
  async function docFromDraft(snap: MapDraftSnapshot): Promise<MapDocument> {
    if (!snap.path || api.demo) return MapDocument.fromDraft(snap);
    const next = MapDocument.fromFullMap(await requestMap(snap.path, snap.z || 1));
    for (const z of draftLevels(snap)) {
      if (!next.hasZLoaded(z)) next.loadZLevel(await requestMap(snap.path, z), { switchTo: false, targetZ: z });
    }
    next.applyDraftSnapshot(snap);
    return next;
  }

  async function closeSession(target: MapSession): Promise<void> {
    if (maps.dirty(target)) {
      if (target !== session) await showSession(target);
      if (signal.aborted || (target.doc && target !== session)) return;
      const answer = await askClose(target);
      if (answer === "save") await saveCurrentMap();
      if (signal.aborted || answer === "cancel" || (answer === "save" && maps.dirty(target))) return;
    }
    if (target === session) {
      settlePointer();
      clearTimeout(autosaveTimer);
    }
    const next = maps.close(target);
    if (next && next === maps.active) {
      maps.remember();
      desk?.changed();
      return;
    }
    if (next?.doc) enterSession(next);
    else if (next) await showSession(next);
    if (signal.aborted) return;
    if (!maps.active) enterSession(maps.add(MapDocument.createStarterStation(), true));
    if (!session.camera) fitCamera();
  }

  function askClose(target: MapSession): Promise<"save" | "drop" | "cancel"> {
    const { doc } = target;
    const inPlace = doc?.path && doc.sha256 && !doc.isMerged && !workspaceReadonly && !api.demo;
    return new Promise((resolve) => {
      const choice = (label: string, cls: string, answer: "save" | "drop" | "cancel") => {
        const button = el("button", cls, label);
        button.type = "button";
        button.onclick = () => {
          resolve(answer);
          dialog.close();
        };
        return button;
      };
      const save = doc && choice(t(inPlace ? "dk_saveAndClose" : "dk_download"), "primary", "save");
      const drop = choice(t("dk_closeWithoutSaving"), "danger", "drop"), cancel = choice(t("cancel"), "", "cancel");
      const dialog = modal(
        t("dk_closeAsk", { name: sessionName(target) || tr("untitled") }),
        el("p", "muted", doc ? t("dk_tilesChanged", { n: doc.totalChangedTiles }) : t("dk_unsaved")),
        el("div", "row dk-close-ask", save ?? "", drop, cancel),
      );
      dialog.addEventListener("close", () => resolve("cancel"), { once: true });
      (save ?? cancel).focus();
    });
  }

  async function jumpToCoord(x: number, y: number, z: number): Promise<void> {
    const shown = doc;
    if (z !== doc.z) {
      await switchOrLoadZ(z);
    }
    if (shown !== doc) return;
    camera.x = x;
    camera.y = y;
    camera.zoom = Math.max(camera.zoom, 32);
    selectedTile = { x, y };
    selectedTileExplicit = true;
    inspectorPanel.setTile(selectedTile);
    liveMode.onTileSelected(selectedTile);
    updateStatusBar();
    scheduleRender(true);
  }

  async function saveCurrentMap(): Promise<void> {
    const target = session, doc = session.doc!;
    if (target.saving) return;
    if (workspaceReadonly || doc.isLiveSnapshot || !doc.path || !doc.sha256 || doc.isMerged || api.demo) {
      openExportDialog();
      return;
    }
    if (!doc.dirty) {
      toast(tr("saveNoChanges"));
      return;
    }

    target.saving = saveBtn.disabled = true;
    try {
      const tiles = doc.tilesNow();
      const payload = doc.buildSavePayload({
        sanitize: sanitizeOnSave,
        pruneUnusedKeys: pruneKeysOnSave,
        dme: projectIndex?.dme,
      });
      const resp = await api.request<SaveMapResponse>("atelier/dmm/save", {
        method: "POST",
        body: payload,
        signal,
      });
      if (signal.aborted) return;
      doc.markSaved(resp.sha256, tiles);
      target.touched = true;
      maps.keep(target);
      if (desk) maps.remember();
      updateUI();
      inspectorPanel.refresh();
      scheduleRender(true);
      toast(
        tr("saveSuccess")
          .replace("{path}", resp.path)
          .replace("{n}", String(resp.edited_tiles)),
      );
    } catch (err) {
      const status = (err as { status?: number }).status;
      if (status === 409) {
        toast(tr("saveConflict"), true);
        if (target === session) openExportDialog(tr("saveConflict"));
      } else {
        toast((err as Error).message || tr("error"), true);
      }
    } finally {
      target.saving = false;
      saveBtn.disabled = session.saving;
    }
  }

  async function downloadFullDmm(doc: MapDocument): Promise<void> {
    if (api.demo || !doc.path || !doc.sha256 || doc.isMerged) {
      if (!api.demo && doc.isMerged) {
        await ensureAllZLoaded(doc);
      }
      downloadBlob(`${mapBasename(doc)}.dmm`, doc.serializeTgm());
      return;
    }
    const payload = doc.buildExportFullPayload({
      sanitize: sanitizeOnSave,
      pruneUnusedKeys: pruneKeysOnSave,
      dme: projectIndex?.dme,
    });
    const response = await fetch("/api/v1/atelier/dmm/export-full", {
      method: "POST",
      cache: "no-store",
      credentials: "same-origin",
      signal,
      body: JSON.stringify(payload),
      headers: {
        "Content-Type": "application/json",
        Accept: "application/octet-stream",
        ...(api.token && { Authorization: "Bearer " + api.token }),
        ...(api.bridgeToken && { "X-DMRun-Token": api.bridgeToken }),
      },
    });
    if (response.status === 401) api.onUnauthorized();
    if (response.status === 409) throw new Error(tr("saveConflict"));
    if (!response.ok) {
      const errBody = await response.json().catch(() => ({}));
      throw new Error(errBody.error ?? `HTTP ${response.status}`);
    }
    const blob = await response.blob();
    downloadBlob(`${mapBasename(doc)}.dmm`, blob);
  }

  function openMapDialog(): void {
    const filterInp = input("", "search");
    filterInp.placeholder = tr("openMapFilter");
    const listBox = el("div", "wb2-modal-list");
    const previewBox = el("div", "wb2-modal-preview muted", tr("loading"));
    const zSel = select([["1", "Z1"]], "1");
    const openFullBtn = el("button", "primary", tr("openFullMap"));
    openFullBtn.type = "button";
    openFullBtn.disabled = true;

    let selectedPath = "";
    let listTimer = 0;
    let lastListedFiles: { path: string; name?: string }[] = [];
    const mergeQueue: string[] = [];

    // Station presets section (_maps/*.json)
    const stationsSection = el("div", "stack");
    stationsSection.hidden = true;
    stationsSection.style.gap = "6px";
    stationsSection.style.padding = "8px 10px";
    stationsSection.style.borderRadius = "7px";
    stationsSection.style.border = "1px solid var(--bd)";
    stationsSection.style.background = "var(--s2)";

    // Multi-Z merge queue panel (Z1 -> ZN)
    const mergeQueueBox = el("div", "stack");
    mergeQueueBox.hidden = true;
    mergeQueueBox.style.gap = "6px";
    mergeQueueBox.style.padding = "9px 10px";
    mergeQueueBox.style.borderRadius = "7px";
    mergeQueueBox.style.border = "1px solid color-mix(in srgb, var(--tl) 42%, var(--bd))";
    mergeQueueBox.style.background = "var(--s2)";

    // Draft JSON import
    const draftFile = input("", "file");
    draftFile.accept = ".json";

    const browseLocalBtn = action(
      tr("browseLocalDmm"),
      async () => {
        if (!api.demo) {
          const picked = await pickOsPath(
            {
              kind: "file",
              extensions: ["dmm"],
              title: tr("browseLocalDmm"),
            },
            signal,
          );
          if (picked !== null) {
            if (picked.cancelled || !picked.path) return;
            if (!(await mayReplace())) return;
            if (!d.open || signal.aborted) return;
            if (picked.in_workspace && picked.relative_path) {
              await openWorkspaceMap(picked.relative_path, 1);
              d.close();
              return;
            }
            const ws = await switchWorkspacePath(picked.path);
            await fetchProjectIndex(true);
            if (ws.relative_path) {
              await openWorkspaceMap(ws.relative_path, 1);
              toast(tr("workspaceSwitched").replace("{path}", ws.workspace_root));
              d.close();
              return;
            }
          }
        }
        openLocalDmmFilePicker(() => d.close());
      },
      "wb2-open-browse-btn",
    );
    browseLocalBtn.prepend(svgIcon("open", 15));

    const mergeLocalBtn = action(tr("mergeLocalFiles"), () => {
      openLocalDmmFilePicker(() => d.close());
    });
    mergeLocalBtn.prepend(svgIcon("layers", 15));

    const switchWsBtn = !api.demo
      ? action(tr("switchWorkspace"), async () => {
        await pickAndSwitchWorkspace(() => {
          selectedPath = "";
          mergeQueue.length = 0;
          renderMergeQueue();
          void loadStations();
          void loadList();
        });
      })
      : null;
    switchWsBtn?.prepend(svgIcon("folder", 15));

    const d = modal(
      tr("openMap"),
      row(browseLocalBtn, mergeLocalBtn, switchWsBtn),
      stationsSection,
      el("div", "wb2-open-grid",
        el("div", "stack",
          filterInp,
          listBox,
        ),
        el("div", "stack",
          previewBox,
          field("Z-Level", zSel),
          openFullBtn,
          el("hr", "wb2-hr"),
          field(tr("importDraftJson"), draftFile),
        ),
      ),
      mergeQueueBox,
    );
    d.classList.add("wb-dialog", "wb2-open-dialog");

    const loadSummary = async (p: string) => {
      selectedPath = p;
      openFullBtn.disabled = true;
      previewBox.textContent = tr("loading");
      try {
        const s = await api.request<MapSummary>("atelier/dmm/summary", {
          query: { path: p, z: 1 },
          wrap: "summary",
          signal,
        });
        if (!d.open || selectedPath !== p) return;
        zSel.replaceChildren(...s.z_levels.map((z) => new Option(`Z${z}`, String(z))));
        const img = el("img", "wb2-open-minimap");
        img.src = `data:image/png;base64,${s.minimap_png_base64}`;
        previewBox.replaceChildren(
          img,
          el("div", "mono", `${s.width} × ${s.height} · ${s.z_levels.length} Z`),
        );
        openFullBtn.disabled = false;
      } catch (e) {
        previewBox.textContent = (e as Error).message || tr("error");
      }
    };

    const renderMergeQueue = () => {
      if (mergeQueue.length === 0) {
        mergeQueueBox.hidden = true;
        mergeQueueBox.replaceChildren();
        return;
      }
      mergeQueueBox.hidden = false;

      const clearBtn = el("button", "wb-mini-btn", tr("mergeClear"));
      clearBtn.type = "button";
      clearBtn.onclick = () => {
        mergeQueue.length = 0;
        renderMergeQueue();
        renderFileRows();
      };

      const mergeOpenBtn = el(
        "button",
        "primary wb-mini-btn",
        tr("mergeOpenBtn").replace("{n}", String(mergeQueue.length)),
      );
      mergeOpenBtn.type = "button";
      mergeOpenBtn.onclick = async () => {
        if (mergeQueue.length === 0) return;
        if (!(await mayReplace())) return;
        if (!d.open || signal.aborted) return;
        mergeOpenBtn.disabled = true;
        try {
          await openMergedWorkspaceMaps([...mergeQueue]);
          d.close();
        } catch (e) {
          toast((e as Error).message || tr("error"), true);
          mergeOpenBtn.disabled = false;
        }
      };

      const headerRow = el(
        "div",
        "",
        el("strong", "", tr("mergeQueueTitle")),
        el("div", "row", clearBtn, mergeOpenBtn),
      );
      headerRow.style.display = "flex";
      headerRow.style.alignItems = "center";
      headerRow.style.justifyContent = "space-between";
      headerRow.style.gap = "8px";
      headerRow.style.flexWrap = "wrap";

      const itemsEl = el("div", "stack");
      itemsEl.style.gap = "4px";
      itemsEl.style.maxHeight = "156px";
      itemsEl.style.overflowY = "auto";

      mergeQueue.forEach((p, idx) => {
        const badge = el("span", "wb2-chip mono", `Z${idx + 1}`);
        badge.style.flex = "none";

        const pathSpan = el("span", "mono", p);
        pathSpan.title = p;
        pathSpan.style.flex = "1";
        pathSpan.style.minWidth = "0";
        pathSpan.style.overflow = "hidden";
        pathSpan.style.textOverflow = "ellipsis";
        pathSpan.style.whiteSpace = "nowrap";
        pathSpan.style.fontSize = "11px";

        const upBtn = el("button", "wb-icon-mini", "↑");
        upBtn.type = "button";
        upBtn.title = tr("moveUpShort");
        upBtn.disabled = idx === 0;
        upBtn.onclick = () => {
          if (idx <= 0) return;
          const tmp = mergeQueue[idx - 1];
          mergeQueue[idx - 1] = mergeQueue[idx];
          mergeQueue[idx] = tmp;
          renderMergeQueue();
          renderFileRows();
        };

        const downBtn = el("button", "wb-icon-mini", "↓");
        downBtn.type = "button";
        downBtn.title = tr("moveDownShort");
        downBtn.disabled = idx === mergeQueue.length - 1;
        downBtn.onclick = () => {
          if (idx >= mergeQueue.length - 1) return;
          const tmp = mergeQueue[idx + 1];
          mergeQueue[idx + 1] = mergeQueue[idx];
          mergeQueue[idx] = tmp;
          renderMergeQueue();
          renderFileRows();
        };

        const rmBtn = el("button", "wb-icon-mini danger", "×");
        rmBtn.type = "button";
        rmBtn.title = tr("remove");
        rmBtn.onclick = () => {
          mergeQueue.splice(idx, 1);
          renderMergeQueue();
          renderFileRows();
        };

        const itemRow = el("div", "", badge, pathSpan, upBtn, downBtn, rmBtn);
        itemRow.style.display = "flex";
        itemRow.style.alignItems = "center";
        itemRow.style.gap = "5px";
        itemRow.style.padding = "3px 6px";
        itemRow.style.borderRadius = "5px";
        itemRow.style.background = "var(--sf)";
        itemRow.style.border = "1px solid var(--bd)";
        itemsEl.append(itemRow);
      });

      mergeQueueBox.replaceChildren(headerRow, itemsEl);
    };

    const renderFileRows = () => {
      if (!lastListedFiles.length) return;
      listBox.replaceChildren(
        ...lastListedFiles.map((f) => {
          const b = el("button", "file-choice" + (f.path === selectedPath ? " current" : ""), f.path);
          b.type = "button";
          b.style.flex = "1";
          b.style.minWidth = "0";
          b.onclick = () => {
            for (const child of listBox.querySelectorAll("button.file-choice")) {
              child.classList.toggle("current", child === b);
            }
            void loadSummary(f.path);
          };
          b.ondblclick = () => {
            if (!selectedPath) selectedPath = f.path;
            openFullBtn.click();
          };

          const qIdx = mergeQueue.indexOf(f.path);
          const addBtn = el(
            "button",
            "wb-mini-btn mono" + (qIdx >= 0 ? " primary-ghost" : ""),
            qIdx >= 0 ? `Z${qIdx + 1} ✓` : tr("mergeAddZ"),
          );
          addBtn.type = "button";
          addBtn.title = tr("mergeAddZTip");
          addBtn.setAttribute("aria-pressed", String(qIdx >= 0));
          addBtn.style.flex = "none";
          addBtn.onclick = (e) => {
            e.stopPropagation();
            const cur = mergeQueue.indexOf(f.path);
            if (cur >= 0) {
              mergeQueue.splice(cur, 1);
            } else if (mergeQueue.length < 32) {
              mergeQueue.push(f.path);
            }
            renderMergeQueue();
            renderFileRows();
          };

          const line = el("div", "", b, addBtn);
          line.style.display = "flex";
          line.style.alignItems = "center";
          line.style.gap = "4px";
          return line;
        }),
      );
    };

    const loadStations = async () => {
      if (api.demo) {
        stationsSection.hidden = true;
        return;
      }
      try {
        const resp = await api.request<{ stations: DmmStationPreset[] }>("atelier/dmm/stations", {
          signal,
        });
        if (!d.open) return;
        const stations = resp?.stations ?? [];
        if (stations.length === 0) {
          stationsSection.hidden = true;
          stationsSection.replaceChildren();
          return;
        }
        stationsSection.hidden = false;

        const pillsWrap = el("div", "");
        pillsWrap.style.display = "flex";
        pillsWrap.style.flexWrap = "wrap";
        pillsWrap.style.gap = "6px";
        pillsWrap.style.maxHeight = "112px";
        pillsWrap.style.overflowY = "auto";

        for (const st of stations) {
          const zBadge = el(
            "span",
            "wb2-chip mono",
            st.files.length > 1
              ? `${st.files.length} files · ${st.z_levels_hint}Z`
              : `${st.z_levels_hint}Z`,
          );
          const btnEl = el(
            "button",
            "wb-mini-btn",
            el("strong", "", st.name),
            zBadge,
          );
          btnEl.type = "button";
          btnEl.title = `${st.json_path}\n${st.files.join("\n")}`;
          btnEl.style.display = "inline-flex";
          btnEl.style.alignItems = "center";
          btnEl.style.gap = "6px";
          btnEl.onclick = async () => {
            if (!(await mayReplace())) return;
            if (!d.open || signal.aborted) return;
            btnEl.disabled = true;
            try {
              await openMergedWorkspaceMaps(st.files, st.name, st.z_names);
              d.close();
            } catch (e) {
              toast((e as Error).message || tr("error"), true);
              btnEl.disabled = false;
            }
          };
          pillsWrap.append(btnEl);
        }

        const labelEl = el("div", "wb2-lp-sec-label", tr("stationPresetsTitle"));
        stationsSection.replaceChildren(labelEl, pillsWrap);
      } catch {
        stationsSection.hidden = true;
      }
    };

    const loadList = async () => {
      if (api.demo) {
        lastListedFiles = [];
        listBox.replaceChildren(muted(tr("noAssets")));
        return;
      }
      try {
        const files = await api.request<{ path: string; name?: string }[]>("atelier/dmm/list", {
          query: { q: filterInp.value.trim(), limit: 500 },
          wrap: "files",
          signal,
        });
        if (!d.open) return;
        lastListedFiles = files;
        if (!files.length) {
          listBox.replaceChildren(muted(tr("noMatchingTypes")));
          return;
        }
        renderFileRows();
        if (!selectedPath && files[0]) {
          listBox.querySelector("button.file-choice")?.classList.add("current");
          void loadSummary(files[0].path);
        }
      } catch (e) {
        lastListedFiles = [];
        listBox.replaceChildren(muted((e as Error).message || tr("error")));
      }
    };

    filterInp.oninput = () => {
      clearTimeout(listTimer);
      listTimer = window.setTimeout(() => void loadList(), 150);
    };

    openFullBtn.onclick = async () => {
      if (!selectedPath) return;
      if (!(await mayReplace())) return;
      if (!d.open || signal.aborted) return;
      openFullBtn.disabled = true;
      try {
        await openWorkspaceMap(selectedPath, Number(zSel.value) || 1);
        d.close();
      } catch (e) {
        toast((e as Error).message || tr("error"), true);
        openFullBtn.disabled = false;
      }
    };

    draftFile.onchange = async () => {
      const f = draftFile.files?.[0];
      if (!f) return;
      try {
        const snap = JSON.parse(await f.text()) as MapDraftSnapshot;
        if (snap.format !== "dmrun-world-doc-v2") throw new Error(tr("invalid_draft"));
        if (!(await mayReplace())) return;
        if (!d.open || signal.aborted) return;
        const open = desk && snap.path ? maps.byPath(snap.path) : undefined;
        if (open) {
          await showSession(open);
          if (doc !== open.doc) return;
          for (const z of draftLevels(snap)) if (!(await ensureZLoaded(z))) throw new Error(`Z${z}: ${tr("error")}`);
          doc.applyDraftSnapshot(snap);
        } else {
          const restored = await docFromDraft(snap);
          if (signal.aborted) return;
          adoptDocument(restored);
          fitCamera();
        }
        const n = doc.totalChangedTiles;
        onDocMutated();
        toast(`${tr("resume")} (${n})`);
        d.close();
      } catch (e) {
        toast((e as Error).message || tr("invalid_draft"), true);
      }
    };

    d.addEventListener("close", () => clearTimeout(listTimer), { once: true });
    void loadStations();
    void loadList();
  }

  function openNewMapDialog(): void {
    const wInp = numeric(64, 1, 512);
    const hInp = numeric(64, 1, 512);
    const zInp = numeric(1, 1, 16);
    const turfInp = input("/turf/open/space");
    const areaInp = input("/area/space");
    const pathInp = input("");
    pathInp.placeholder = "maps/custom_station.dmm";
    turfInp.className = areaInp.className = pathInp.className = "mono";

    const browseSaveBtn = action(tr("browse"), async () => {
      const curBase = pathInp.value.trim().split(/[\\/]/).at(-1) || "custom_station.dmm";
      const ensureDmm = (p: string) => (/\.dmm$/i.test(p) ? p : `${p}.dmm`);
      const picked = await pickOsPath(
        {
          kind: "save_file",
          extensions: ["dmm"],
          default_name: ensureDmm(curBase),
          title: tr("newMapTitle"),
        },
        signal,
      );
      if (picked === null) {
        toast(tr("pickerUnavailable"), true);
        return;
      }
      if (picked.cancelled || !picked.path) return;
      if (picked.in_workspace && picked.relative_path) {
        pathInp.value = ensureDmm(picked.relative_path);
      } else if (await confirmModal(tr("switchWorkspaceForSave").replace("{path}", picked.path), { signal })) {
        if (signal.aborted) return;
        const ws = await switchWorkspacePath(ensureDmm(picked.path));
        await fetchProjectIndex(true);
        if (ws.relative_path) {
          pathInp.value = ensureDmm(ws.relative_path);
        }
        toast(tr("workspaceSwitched").replace("{path}", ws.workspace_root));
      }
    });

    const d = modal(
      tr("newMapTitle"),
      form(
        tr("createAndOpen"),
        [
          grid(field(tr("width"), wInp), field(tr("height"), hInp)),
          field(tr("zLevelsCount"), zInp),
          grid(field(tr("turfDefault"), turfInp), field(tr("areaDefault"), areaInp)),
          !api.demo && !workspaceReadonly && field(tr("saveToWorkspace"), row(pathInp, browseSaveBtn)),
        ],
        async () => {
          if (!(await mayReplace())) return;
          if (!d.open || signal.aborted) return;
          const w = Math.max(1, Math.min(512, Math.floor(wInp.valueAsNumber || 32)));
          const h = Math.max(1, Math.min(512, Math.floor(hInp.valueAsNumber || 32)));
          const zl = Math.max(1, Math.min(16, Math.floor(zInp.valueAsNumber || 1)));
          const turf = turfInp.value.trim() || "/turf/open/space";
          const areaPath = areaInp.value.trim() || "/area/space";
          const savePath = workspaceReadonly ? "" : studioPath(pathInp.value);

          if (savePath && !api.demo && !workspaceReadonly) {
            await api.request("atelier/dmm/create", {
              method: "POST",
              body: {
                path: savePath,
                width: w,
                height: h,
                z_levels: zl,
                turf,
                area: areaPath,
                tgm: true,
              },
              signal,
            });
            await openWorkspaceMap(savePath, 1);
          } else {
            adoptDocument(MapDocument.createBlank(w, h, zl, turf, areaPath));
            fitCamera();
          }
          d.close();
        },
      ),
      action(tr("demoStation"), async () => {
        if (!(await mayReplace())) return;
        if (!d.open || signal.aborted) return;
        adoptDocument(MapDocument.createStarterStation());
        fitCamera();
        d.close();
      }),
    );
    d.classList.add("wb-dialog");
  }

  function openExportDialog(warningMsg?: string): void {
    const target = session, doc = session.doc!;
    const sanChk = input("", "checkbox");
    sanChk.checked = sanitizeOnSave;
    sanChk.onchange = () => {
      sanitizeOnSave = sanChk.checked;
    };
    const pruneChk = input("", "checkbox");
    pruneChk.checked = pruneKeysOnSave;
    pruneChk.onchange = () => {
      pruneKeysOnSave = pruneChk.checked;
    };

    let saveWsBlock: HTMLElement | null = null;
    const roNotice = workspaceReadonly || doc.isLiveSnapshot
      ? el(
        "div",
        "wb-ro-export-note",
        doc.isLiveSnapshot
          ? (zhUi()
            ? "当前为实机拉回的虚拟快照，仅支持导出 .dmm 或通过「推送到实机」写入运行内存，不会覆盖服务器原图。"
            : "This is a virtual live snapshot. Export as .dmm or push edits to live VM memory; workspace files on disk are never overwritten.")
          : (zhUi()
            ? "当前服务器工作区已开启「生产服只读保护」，禁止直接写盘覆盖仓库地图。请点击下方「导出 .dmm」下载本地，或使用「推送到实机」修改运行内存。"
            : "Production Read-Only Workspace protection is enabled. Direct disk saves are disabled to keep the server git repo clean; export .dmm locally or Push to Live."),
      )
      : null;
    if (!api.demo && !workspaceReadonly && !doc.isLiveSnapshot && (!doc.path || !doc.sha256 || doc.isMerged)) {
      const savePathInp = input(doc.suggestedSavePath || `_maps/${mapBasename(doc)}.dmm`);
      savePathInp.className = "mono";
      savePathInp.placeholder = "_maps/merged_station.dmm";
      const overwriteChk = input("", "checkbox");
      const ensureDmm = (p: string) => (/\.dmm$/i.test(p) ? p : `${p}.dmm`);

      const browseSaveBtn = action(tr("browse"), async () => {
        const curBase = savePathInp.value.trim().split(/[\\/]/).at(-1) || `${mapBasename(doc)}.dmm`;
        const picked = await pickOsPath(
          {
            kind: "save_file",
            extensions: ["dmm"],
            default_name: ensureDmm(curBase),
            title: tr("saveMergedWorkspace"),
          },
          signal,
        );
        if (picked === null) {
          toast(tr("pickerUnavailable"), true);
          return;
        }
        if (picked.cancelled || !picked.path) return;
        if (picked.in_workspace && picked.relative_path) {
          savePathInp.value = ensureDmm(picked.relative_path);
        } else if (await confirmModal(tr("switchWorkspaceForSave").replace("{path}", picked.path), { signal })) {
          if (signal.aborted) return;
          const ws = await switchWorkspacePath(ensureDmm(picked.path));
          await fetchProjectIndex(true);
          if (ws.relative_path) {
            savePathInp.value = ensureDmm(ws.relative_path);
          }
          toast(tr("workspaceSwitched").replace("{path}", ws.workspace_root));
        }
      });

      const writeWsBtn = action(
        tr("saveMergedBtn"),
        async () => {
          const rawPath = studioPath(savePathInp.value);
          if (!rawPath) {
            toast(tr("saveMergedPathHint"), true);
            return;
          }
          const targetPath = ensureDmm(rawPath);
          await ensureAllZLoaded(doc);
          const tiles = doc.tilesNow(), content = doc.serializeTgm();
          const resp = await api.request<SaveMergedResponse>("atelier/dmm/save-merged", {
            method: "POST",
            body: {
              path: targetPath,
              content,
              overwrite: overwriteChk.checked,
            },
            signal,
          });
          if (signal.aborted) return;
          doc.path = resp.path;
          doc.sha256 = resp.sha256;
          doc.zSources = undefined;
          doc.displayTitle = undefined;
          doc.suggestedSavePath = resp.path;
          doc.markSaved(resp.sha256, tiles);
          target.touched = true;
          maps.keep(target);
          if (desk) maps.remember();
          updateUI();
          inspectorPanel.refresh();
          scheduleRender(true);
          toast(
            tr("saveMergedSuccess")
              .replace("{path}", resp.path)
              .replace("{z}", String(resp.z_levels.length)),
          );
          d.close();
        },
        "primary",
      );

      saveWsBlock = el(
        "div",
        "stack",
        field(tr("saveMergedWorkspace"), row(savePathInp, browseSaveBtn)),
        el("label", "check", overwriteChk, tr("saveMergedOverwrite")),
        row(writeWsBtn),
        el("hr", "wb2-hr"),
      );
      saveWsBlock.style.gap = "8px";
    }

    const d = modal(
      tr("export"),
      warningMsg ? el("div", "wb-feedback", warningMsg) : null,
      roNotice,
      saveWsBlock,
      el("label", "check", sanChk, tr("sanitizeOnSave")),
      el("label", "check", pruneChk, tr("pruneKeysOnSave")),
      row(
        action(tr("exportDmm"), async () => {
          await downloadFullDmm(doc);
          d.close();
        }, saveWsBlock ? "" : "primary"),
        action(tr("exportDraft"), () => {
          downloadDraftDoc(doc);
          d.close();
        }),
      ),
    );
    d.classList.add("wb-dialog");
  }

  function launchLiveMode(): void {
    const hook = (window as unknown as {
      __dmrunLiveMapping?: { open?: (ctx: { doc: MapDocument; camera: MapCamera }) => void };
    }).__dmrunLiveMapping;
    if (hook?.open) {
      hook.open({ doc, camera });
      return;
    }
    liveMode.toggleBar();
  }

  // --- Camera & Tools Helpers ---
  function fitCamera(): void {
    const rect = canvas.getBoundingClientRect();
    const w = rect.width || 640;
    const h = rect.height || 480;
    camera.x = doc.width / 2 + 0.5;
    camera.y = doc.height / 2 + 0.5;
    const fitZoom = Math.min((w * 0.92) / doc.width, (h * 0.92) / doc.height);
    camera.zoom = Math.max(4, Math.min(64, fitZoom));
    updateStatusBar();
    scheduleRender(true);
  }

  function zoomBy(factor: number, clientX?: number, clientY?: number): void {
    const rect = canvas.getBoundingClientRect();
    const nextZoom = Math.max(4, Math.min(192, camera.zoom * factor));
    if (nextZoom === camera.zoom) return;
    if (clientX !== undefined && clientY !== undefined && rect.width > 0 && rect.height > 0) {
      const dxPx = clientX - (rect.left + rect.width / 2);
      const dyPx = clientY - (rect.top + rect.height / 2);
      const wx = camera.x + dxPx / camera.zoom;
      const wy = camera.y - dyPx / camera.zoom;
      camera.zoom = nextZoom;
      camera.x = wx - dxPx / nextZoom;
      camera.y = wy + dyPx / nextZoom;
    } else {
      camera.zoom = nextZoom;
    }
    updateStatusBar();
    scheduleRender(false);
  }

  function setTool(next: ToolId): void {
    tool = next;
    frame.dataset.tool = next;
    pickNext = false;
    connectBar.hidden = next !== "connect";
    if (next === "connect") renderConnectBar();
    updateUI();
    scheduleRender(false);
  }

  function rotateActive(): void {
    if (tool === "paste" && clipboard) {
      clipboard = rotateBlockCW(clipboard, projectIndex);
      scheduleRender(false);
      updateUI();
      return;
    }
    if (activeStamp) {
      activeStamp = activeStamp.map((p) => rotatePrefabCW(p, projectIndex));
      updateUI();
      scheduleRender(false);
      return;
    }
    // Rotate explicit dir (or start from meta/default 2)
    const curDir = parseNumericVar(activeBrush, "dir") ?? projectIndex?.types[activeBrush.path]?.dir ?? 2;
    const nextDir = ({ 1: 4, 4: 2, 2: 8, 8: 1, 5: 6, 6: 10, 10: 9, 9: 5 } as Record<number, number>)[curDir] ?? 2;
    activeBrush = {
      ...clonePrefab(activeBrush),
      vars: [
        ...activeBrush.vars.filter((v) => v.key !== "dir"),
        { key: "dir", value: String(nextDir) },
      ],
    };
    updateUI();
    scheduleRender(false);
  }

  function mirrorActive(axis: "h" | "v"): void {
    if (tool === "paste" && clipboard) {
      clipboard = axis === "h"
        ? mirrorBlockH(clipboard, projectIndex)
        : mirrorBlockV(clipboard, projectIndex);
      scheduleRender(false);
      updateUI();
      return;
    }
    if (activeStamp) {
      activeStamp = activeStamp.map((p) =>
        axis === "h" ? mirrorPrefabH(p, projectIndex) : mirrorPrefabV(p, projectIndex)
      );
      updateUI();
      scheduleRender(false);
      return;
    }
    activeBrush = axis === "h"
      ? mirrorPrefabH(activeBrush, projectIndex)
      : mirrorPrefabV(activeBrush, projectIndex);
    updateUI();
    scheduleRender(false);
  }

  function paintSingleTile(x: number, y: number): boolean {
    if (!doc.contains(x, y)) return false;
    if (activeStamp) {
      return doc.setTileStack(x, y, activeStamp);
    }
    return doc.paintPrefab(x, y, activeBrush, smartReplace || replaceStroke ? "replace_same" : "add", projectIndex, filter);
  }

  let replaceStroke = false;

  function selectTile(x: number, y: number): void {
    selectedTile = { x, y };
    selectedTileExplicit = true;
    inspectorPanel.setTile(selectedTile);
    liveMode.onTileSelected(selectedTile);
    scheduleRender(false);
  }

  function clearTile(x: number, y: number): boolean {
    const keep = [makePrefab("/turf/open/space"), makePrefab("/area/space")];
    const stack = doc.getStack(x, y);
    if (!stack || keep.some((item) => isPrefabLocked(item, filter))) return false;
    return doc.setTileStack(x, y, [
      ...stack.filter((item) => item.kind !== "turf" && item.kind !== "area" && isPrefabLocked(item, filter, projectIndex?.types[item.path])),
      ...keep,
    ]);
  }

  function replaceAt(x: number, y: number): boolean {
    if (!deskHandle || activeStamp) return false;
    const stack = doc.getStack(x, y);
    if (!stack) return false;
    const at = activeBrush.kind === "turf" || activeBrush.kind === "area"
      ? stack.findIndex((item) => item.kind === activeBrush.kind)
      : topIndex(deskHandle, x, y);
    const target = stack[at];
    if (!target || isPrefabLocked(target, filter, projectIndex?.types[target.path])) return false;
    const ground = (item: PrefabDto) => item.kind === "turf" || item.kind === "area";
    if (ground(target) !== ground(activeBrush)) return false;
    return doc.setTileStack(x, y, stack.map((item, i) => clonePrefab(i === at ? activeBrush : item)));
  }

  function pickAt(x: number, y: number, wholeStamp: boolean): void {
    if (!doc.contains(x, y)) return;
    if (wholeStamp) {
      const st = cloneStack(doc.getStack(x, y));
      if (!st) return;
      activeStamp = st;
      toast(`${tr("stamp")} (${x}, ${y})`);
    } else {
      const picked = doc.pickTopVisible(x, y, filter, projectIndex);
      if (!picked) return;
      activeStamp = null;
      activeBrush = picked;
      treePanel.revealPath(picked.path);
    }
    if (tool === "erase" || tool === "inspect" || tool === "pan" || tool === "paste" || tool === "connect") {
      setTool("brush");
    } else {
      updateUI();
    }
    scheduleRender(false);
  }

  function onDocMutated(): void {
    ensureLowerZForPreview();
    updateUI();
    inspectorPanel.refresh();
    liveMode.notifyDocDirtyChanged();
    queueAutosave();
    scheduleRender(true);
  }

  // --- Pointer / Gesture State Machine ---
  interface ActiveDrag {
    pointerId: number;
    kind: "pan" | "brush" | "line" | "connect" | "rect" | "rect_outline" | "erase_free" | "erase_rect" | "select" | "move" | "move_area";
    startX: number;
    startY: number;
    lastX: number;
    lastY: number;
    startClientX: number;
    startClientY: number;
    startCamX: number;
    startCamY: number;
    moved: boolean;
    connectPoints?: TilePoint[];
    connectHorizFirst?: boolean;
    grabbed?: ObjectPlace;
    /** Selection before it was dragged */
    area?: SelectionRect;
    shift?: Shift;
    /** Pointer on the map, in tiles */
    lastAt?: Shift;
    /** Where the pointer was when Shift went down, less the offset set before */
    nudgeFrom?: Shift;
    nudge?: Shift;
  }

  let drag: ActiveDrag | null = null;
  const activePointers = new Map<number, PointerEvent>();
  let pinchState: { dist: number; zoom: number; midX: number; midY: number } | null = null;

  /** What was painted so far belongs to the map it was painted on */
  function settlePointer(): void {
    endStroke();
    pinchState = hoverTile = null;
    activePointers.clear();
    releaseKeys();
  }

  /** Strokes that change the map while they are drawn are one undo step each */
  function endStroke(): void {
    if (drag && ["brush", "erase_free", "move", "move_area"].includes(drag.kind)) doc.commitBatch();
    drag = null;
  }

  function startMove(e: PointerEvent, tile: TilePoint): void {
    const base = {
      pointerId: e.pointerId, startX: tile.x, startY: tile.y, lastX: tile.x, lastY: tile.y,
      startClientX: e.clientX, startClientY: e.clientY, startCamX: camera.x, startCamY: camera.y, moved: false,
    };
    if (tool === "select") {
      drag = { ...base, kind: "move_area", area: selection! };
      return;
    }
    if (!deskHandle || !doc.contains(tile.x, tile.y)) return;
    const picked = deskInspector?.chosen;
    const index = picked?.x === tile.x && picked.y === tile.y && movable(tile, picked.index) ? picked.index : topIndex(deskHandle, tile.x, tile.y);
    deskHandle.act.selectTile(tile.x, tile.y, index);
    if (movable(tile, index)) drag = { ...base, kind: "move", grabbed: { ...tile, z: doc.z, index }, lastAt: onMap(e) };
  }

  function movable({ x, y }: TilePoint, index: number): boolean {
    const item = doc.getStack(x, y)?.[index], meta = item && projectIndex?.types[item.path];
    return Boolean(item && item.kind !== "area" && isPrefabVisible(item, filter, meta) && !isPrefabLocked(item, filter, meta));
  }

  /** Every step starts again from the map as it was, tiles on the way stay as they were */
  function dragObject(cur: ActiveDrag, e: PointerEvent, tile: TilePoint): void {
    const at = onMap(e), from = cur.lastAt!, before = cur.nudge ?? { x: 0, y: 0 };
    cur.lastAt = at;
    if (e.shiftKey) {
      cur.nudgeFrom ??= { x: from.x - before.x / 32, y: from.y - before.y / 32 };
      cur.nudge = { x: Math.round((at.x - cur.nudgeFrom.x) * 32), y: Math.round((at.y - cur.nudgeFrom.y) * 32) };
      if (cur.nudge.x === before.x && cur.nudge.y === before.y) return;
    } else {
      cur.nudgeFrom = undefined;
      if (!doc.contains(tile.x, tile.y) || (tile.x === cur.lastX && tile.y === cur.lastY)) return;
      [cur.lastX, cur.lastY] = [tile.x, tile.y];
    }
    doc.abortBatch();
    doc.beginBatch("move");
    const place = moveObject(doc, cur.grabbed!, { x: cur.lastX, y: cur.lastY });
    if (!place) return;
    if (cur.nudge) nudgeObject(doc, place, cur.nudge, projectIndex);
    deskHandle!.act.selectTile(place.x, place.y, place.index);
    onDocMutated();
  }

  function onMap(e: PointerEvent): Shift {
    return { x: camera.x + e.clientX / camera.zoom, y: camera.y - e.clientY / camera.zoom };
  }

  function dragArea(cur: ActiveDrag, tile: TilePoint): void {
    const area = cur.area!, shift = clampShift(doc, area, { x: tile.x - cur.startX, y: tile.y - cur.startY });
    if (shift.x === (cur.shift?.x ?? 0) && shift.y === (cur.shift?.y ?? 0)) return;
    cur.shift = shift;
    doc.abortBatch();
    doc.beginBatch("move_area");
    moveArea(doc, area, shift, doc.z, filter, projectIndex);
    selection = { ...area, x: area.x + shift.x, y: area.y + shift.y };
    selectTile(selection.x, selection.y);
    onDocMutated();
  }

  function cancelMove(cur: ActiveDrag): void {
    doc.abortBatch();
    if (cur.area) selection = cur.area;
    if (cur.grabbed) deskHandle!.act.selectTile(cur.grabbed.x, cur.grabbed.y, cur.grabbed.index);
    onDocMutated();
  }

  function clientToTile(clientX: number, clientY: number): { x: number; y: number } {
    const tPos = renderer.screenToTile(clientX, clientY, camera);
    // Fallback calculation if renderer stub is active before Agent 3 connects
    const rect = canvas.getBoundingClientRect();
    if (
      tPos.x === 1 && tPos.y === 1 &&
      rect.width > 0 && rect.height > 0 &&
      Math.hypot(camera.x - 1, camera.y - 1) > 1.5
    ) {
      const dx = (clientX - (rect.left + rect.width / 2)) / camera.zoom;
      const dy = (rect.top + rect.height / 2 - clientY) / camera.zoom;
      return { x: Math.floor(camera.x + dx + 0.5), y: Math.floor(camera.y + dy + 0.5) };
    }
    return tPos;
  }

  canvas.addEventListener("contextmenu", (e) => e.preventDefault(), { signal });

  canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    const factor = Math.pow(1.0018, -e.deltaY);
    zoomBy(factor, e.clientX, e.clientY);
  }, { passive: false, signal });

  canvas.addEventListener("pointerdown", (e) => {
    focusCanvas();
    activePointers.set(e.pointerId, e);

    // Two-finger pinch zoom
    if (activePointers.size === 2) {
      endStroke();
      const [a, b] = Array.from(activePointers.values());
      pinchState = {
        dist: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) || 1,
        zoom: camera.zoom,
        midX: (a.clientX + b.clientX) / 2,
        midY: (a.clientY + b.clientY) / 2,
      };
      return;
    }

    canvas.setPointerCapture(e.pointerId);
    const tile = clientToTile(e.clientX, e.clientY);
    hoverTile = doc.contains(tile.x, tile.y) ? tile : null;

    // Middle button, Right button, Space+Left, or Pan tool -> Pan
    if (e.button === 1 || e.button === 2 || (e.button === 0 && (spaceHeld || tool === "pan"))) {
      drag = {
        pointerId: e.pointerId,
        kind: "pan",
        startX: tile.x,
        startY: tile.y,
        lastX: tile.x,
        lastY: tile.y,
        startClientX: e.clientX,
        startClientY: e.clientY,
        startCamX: camera.x,
        startCamY: camera.y,
        moved: false,
      };
      return;
    }

    if (e.button !== 0) return;

    if (deskView?.held === "replace") {
      if (replaceAt(tile.x, tile.y)) onDocMutated();
      selectTile(tile.x, tile.y);
      return;
    }
    if (deskView?.held === "delete" && e.altKey) {
      if (clearTile(tile.x, tile.y)) onDocMutated();
      return;
    }
    replaceStroke = Boolean(deskView?.strong && e.altKey);

    // Hold Alt -> Eyedropper (Shift+Alt picks full tile stamp!)
    if (altHeld || pickNext || deskView?.held === "pick" || (e.altKey && !replaceStroke)) {
      pickNext = false;
      pickAt(tile.x, tile.y, e.shiftKey);
      updateModifierBadge();
      return;
    }

    // Hold X -> Quick Eraser
    if (xHeld || deskView?.held === "delete") {
      if (e.ctrlKey || e.metaKey) {
        drag = {
          pointerId: e.pointerId,
          kind: "erase_rect",
          startX: tile.x,
          startY: tile.y,
          lastX: tile.x,
          lastY: tile.y,
          startClientX: e.clientX,
          startClientY: e.clientY,
          startCamX: camera.x,
          startCamY: camera.y,
          moved: false,
        };
      } else {
        doc.beginBatch("quick_erase");
        if (doc.eraseTopVisible(tile.x, tile.y, filter, projectIndex)) {
          onDocMutated();
        }
        drag = {
          pointerId: e.pointerId,
          kind: "erase_free",
          startX: tile.x,
          startY: tile.y,
          lastX: tile.x,
          lastY: tile.y,
          startClientX: e.clientX,
          startClientY: e.clientY,
          startCamX: camera.x,
          startCamY: camera.y,
          moved: false,
        };
      }
      scheduleRender(false);
      return;
    }

    // Inspect tool
    if (tool === "inspect") {
      if (doc.contains(tile.x, tile.y)) {
        selectedTile = { x: tile.x, y: tile.y };
        selectedTileExplicit = true;
        inspectorPanel.setTile(selectedTile);
        liveMode.onTileSelected(selectedTile);
        scheduleRender(false);
      }
      return;
    }

    const inArea = selection && tile.x >= selection.x && tile.x < selection.x + selection.width && tile.y >= selection.y && tile.y < selection.y + selection.height;
    if (desk && (tool === "move" || (tool === "select" && inArea))) {
      startMove(e, tile);
      return;
    }

    // Smart Pipe / Cable / Disposal Auto-Connect tool
    if (tool === "connect") {
      drag = {
        pointerId: e.pointerId,
        kind: "connect",
        startX: tile.x,
        startY: tile.y,
        lastX: tile.x,
        lastY: tile.y,
        startClientX: e.clientX,
        startClientY: e.clientY,
        startCamX: camera.x,
        startCamY: camera.y,
        moved: false,
        connectPoints: doc.contains(tile.x, tile.y) ? [{ x: tile.x, y: tile.y }] : [],
      };
      scheduleRender(false);
      return;
    }

    // Paste tool
    if (tool === "paste") {
      if (clipboard && doc.contains(tile.x, tile.y)) {
        selectedTile = { x: tile.x, y: tile.y };
        selectedTileExplicit = true;
        inspectorPanel.setTile(selectedTile);
        liveMode.onTileSelected(selectedTile);
        const changed = doc.pasteBlock(tile.x, tile.y, clipboard, pasteMergeMode, projectIndex);
        if (changed > 0) onDocMutated();
      }
      return;
    }

    // Fill tool
    if (tool === "fill") {
      if (!doc.contains(tile.x, tile.y)) return;
      selectedTile = { x: tile.x, y: tile.y };
      selectedTileExplicit = true;
      inspectorPanel.setTile(selectedTile);
      liveMode.onTileSelected(selectedTile);
      const originStack = doc.getStack(tile.x, tile.y);
      if (!originStack) return;
      const targetKind = activeStamp ? "turf" : activeBrush.kind;
      const targetMatch = targetKind === "area"
        ? originStack.find((p) => p.kind === "area")?.path
        : originStack.find((p) => p.kind === "turf")?.path;
      const pts = floodFillPoints(doc, tile.x, tile.y, (st) => {
        if (!st) return false;
        const p = targetKind === "area"
          ? st.find((a) => a.kind === "area")?.path
          : st.find((a) => a.kind === "turf")?.path;
        return p === targetMatch;
      });
      if (pts.length > 0) {
        doc.beginBatch("fill");
        let changed = 0;
        for (const pt of pts) {
          if (paintSingleTile(pt.x, pt.y)) changed++;
        }
        doc.commitBatch();
        if (changed > 0) onDocMutated();
      }
      return;
    }

    // Select tool
    if (tool === "select") {
      drag = {
        pointerId: e.pointerId,
        kind: "select",
        startX: tile.x,
        startY: tile.y,
        lastX: tile.x,
        lastY: tile.y,
        startClientX: e.clientX,
        startClientY: e.clientY,
        startCamX: camera.x,
        startCamY: camera.y,
        moved: false,
      };
      selection = { x: tile.x, y: tile.y, width: 1, height: 1 };
      scheduleRender(false);
      return;
    }

    // Erase tool (drag = rect erase, click = single erase!)
    if (tool === "erase") {
      drag = {
        pointerId: e.pointerId,
        kind: "erase_rect",
        startX: tile.x,
        startY: tile.y,
        lastX: tile.x,
        lastY: tile.y,
        startClientX: e.clientX,
        startClientY: e.clientY,
        startCamX: camera.x,
        startCamY: camera.y,
        moved: false,
      };
      scheduleRender(false);
      return;
    }

    // Shape modifiers in brush tool: Shift-drag = Line, Ctrl-drag = Box
    const effectiveShape: ActiveDrag["kind"] =
      tool === "line" || (tool === "brush" && e.shiftKey)
        ? "line"
        : tool === "rect" || (tool === "brush" && (e.ctrlKey || e.metaKey))
        ? "rect"
        : tool === "rect_outline"
        ? "rect_outline"
        : "brush";

    if (effectiveShape === "brush") {
      doc.beginBatch("paint");
      if (doc.contains(tile.x, tile.y)) {
        selectedTile = { x: tile.x, y: tile.y };
        selectedTileExplicit = true;
        inspectorPanel.setTile(selectedTile);
        liveMode.onTileSelected(selectedTile);
      }
      if (paintSingleTile(tile.x, tile.y)) {
        onDocMutated();
      }
    }

    drag = {
      pointerId: e.pointerId,
      kind: effectiveShape,
      startX: tile.x,
      startY: tile.y,
      lastX: tile.x,
      lastY: tile.y,
      startClientX: e.clientX,
      startClientY: e.clientY,
      startCamX: camera.x,
      startCamY: camera.y,
      moved: false,
    };
    scheduleRender(false);
  }, { signal });

  canvas.addEventListener("pointermove", (e) => {
    if (activePointers.has(e.pointerId)) {
      activePointers.set(e.pointerId, e);
    }

    if (pinchState && activePointers.size === 2) {
      const [a, b] = Array.from(activePointers.values());
      const dist = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) || 1;
      const midX = (a.clientX + b.clientX) / 2;
      const midY = (a.clientY + b.clientY) / 2;
      const nextZoom = Math.max(4, Math.min(192, pinchState.zoom * (dist / pinchState.dist)));
      const dx = midX - pinchState.midX;
      const dy = midY - pinchState.midY;
      camera.zoom = nextZoom;
      camera.x -= dx / camera.zoom;
      camera.y += dy / camera.zoom;
      pinchState.midX = midX;
      pinchState.midY = midY;
      updateStatusBar();
      scheduleRender(false);
      return;
    }

    const tile = clientToTile(e.clientX, e.clientY);
    const nextHover = doc.contains(tile.x, tile.y) ? tile : null;
    const hoverChanged =
      hoverTile?.x !== nextHover?.x || hoverTile?.y !== nextHover?.y;
    hoverTile = nextHover;

    if (!drag || drag.pointerId !== e.pointerId) {
      if (hoverChanged) {
        updateStatusBar();
        scheduleRender(false);
      }
      return;
    }

    if (Math.hypot(e.clientX - drag.startClientX, e.clientY - drag.startClientY) > 4) {
      drag.moved = true;
    }

    if (drag.kind === "pan") {
      camera.x = drag.startCamX - (e.clientX - drag.startClientX) / camera.zoom;
      camera.y = drag.startCamY + (e.clientY - drag.startClientY) / camera.zoom;
      scheduleRender(false);
      return;
    }

    if (drag.kind === "move") {
      dragObject(drag, e, tile);
      return;
    }
    if (tile.x === drag.lastX && tile.y === drag.lastY) return;

    if (drag.kind === "move_area") {
      [drag.lastX, drag.lastY] = [tile.x, tile.y];
      dragArea(drag, tile);
      return;
    }

    if (drag.kind === "brush") {
      const pts = linePoints(drag.lastX, drag.lastY, tile.x, tile.y);
      let changed = false;
      for (const pt of pts) {
        if (paintSingleTile(pt.x, pt.y)) changed = true;
      }
      drag.lastX = tile.x;
      drag.lastY = tile.y;
      if (changed) onDocMutated();
      else scheduleRender(false);
      return;
    }

    if (drag.kind === "erase_free") {
      const pts = linePoints(drag.lastX, drag.lastY, tile.x, tile.y);
      let changed = false;
      for (const pt of pts) {
        if (doc.eraseTopVisible(pt.x, pt.y, filter, projectIndex)) changed = true;
      }
      drag.lastX = tile.x;
      drag.lastY = tile.y;
      if (changed) onDocMutated();
      else scheduleRender(false);
      return;
    }

    drag.lastX = tile.x;
    drag.lastY = tile.y;

    if (drag.kind === "connect") {
      if (drag.connectHorizFirst === undefined && (tile.x !== drag.startX || tile.y !== drag.startY)) {
        drag.connectHorizFirst = Math.abs(tile.x - drag.startX) >= Math.abs(tile.y - drag.startY);
      }
      if (e.shiftKey) {
        drag.connectPoints = manhattanPoints(
          drag.startX,
          drag.startY,
          tile.x,
          tile.y,
          drag.connectHorizFirst,
        ).filter((p) => doc.contains(p.x, p.y));
      } else {
        const base = drag.connectPoints?.length ? drag.connectPoints : [{ x: drag.startX, y: drag.startY }];
        drag.connectPoints = appendOrthogonalStep(base, tile.x, tile.y).filter((p) => doc.contains(p.x, p.y));
      }
      updateStatusBar();
      scheduleRender(false);
      return;
    }

    if (drag.kind === "select") {
      const minX = Math.max(1, Math.min(drag.startX, drag.lastX));
      const maxX = Math.min(doc.width, Math.max(drag.startX, drag.lastX));
      const minY = Math.max(1, Math.min(drag.startY, drag.lastY));
      const maxY = Math.min(doc.height, Math.max(drag.startY, drag.lastY));
      selection = { x: minX, y: minY, width: maxX - minX + 1, height: maxY - minY + 1 };
    }

    updateStatusBar();
    scheduleRender(false);
  }, { signal });

  const finishPointer = (e: PointerEvent, canceled: boolean) => {
    activePointers.delete(e.pointerId);
    if (activePointers.size < 2) pinchState = null;

    if (!drag || drag.pointerId !== e.pointerId) return;
    const cur = drag;
    endStroke();

    if (canceled) {
      updateUI();
      scheduleRender(false);
      return;
    }

    // A click inside the selection starts a new one, as anywhere else
    if (cur.kind === "move_area" && !cur.shift) {
      cur.kind = "select";
      selection = { x: cur.startX, y: cur.startY, width: 1, height: 1 };
    }

    if (cur.kind === "pan") {
      // Quick right-click cancels paste mode cleanly
      if (e.button === 2 && !cur.moved && tool === "paste") {
        setTool("brush");
      } else if (e.button === 2 && !cur.moved && doc.contains(cur.startX, cur.startY)) {
        deskView?.menuAt({ x: cur.startX, y: cur.startY }, e.clientX, e.clientY);
      }
      return;
    }

    if (cur.kind === "brush" || cur.kind === "erase_free" || cur.kind === "move" || cur.kind === "move_area") {
      updateUI();
      scheduleRender(true);
      return;
    }

    if (cur.kind === "line") {
      const pts = linePoints(cur.startX, cur.startY, cur.lastX, cur.lastY);
      doc.beginBatch("line");
      let changed = 0;
      for (const pt of pts) {
        if (paintSingleTile(pt.x, pt.y)) changed++;
      }
      doc.commitBatch();
      if (doc.contains(cur.lastX, cur.lastY)) {
        selectedTile = { x: cur.lastX, y: cur.lastY };
        selectedTileExplicit = true;
        inspectorPanel.setTile(selectedTile);
        liveMode.onTileSelected(selectedTile);
      }
      if (changed > 0) onDocMutated();
      else scheduleRender(false);
      return;
    }

    if (cur.kind === "connect") {
      const pts = cur.connectPoints?.length ? cur.connectPoints : [{ x: cur.startX, y: cur.startY }];
      const cfg = getActiveSmartConfig();
      const count = applySmartStroke(doc, pts, cfg, projectIndex);
      if (count > 0) {
        selectedTile = { x: pts[pts.length - 1].x, y: pts[pts.length - 1].y };
        selectedTileExplicit = true;
        inspectorPanel.setTile(selectedTile);
        liveMode.onTileSelected(selectedTile);
        onDocMutated();
      } else {
        scheduleRender(false);
      }
      return;
    }

    if (cur.kind === "rect" || cur.kind === "rect_outline") {
      const pts = rectPoints(cur.startX, cur.startY, cur.lastX, cur.lastY, cur.kind === "rect");
      doc.beginBatch(cur.kind);
      let changed = 0;
      for (const pt of pts) {
        if (paintSingleTile(pt.x, pt.y)) changed++;
      }
      doc.commitBatch();
      if (doc.contains(cur.lastX, cur.lastY)) {
        selectedTile = { x: cur.lastX, y: cur.lastY };
        selectedTileExplicit = true;
        inspectorPanel.setTile(selectedTile);
        liveMode.onTileSelected(selectedTile);
      }
      if (changed > 0) onDocMutated();
      else scheduleRender(false);
      return;
    }

    if (cur.kind === "erase_rect") {
      const count = doc.eraseRect(cur.startX, cur.startY, cur.lastX, cur.lastY, filter, projectIndex);
      if (doc.contains(cur.lastX, cur.lastY)) {
        selectedTile = { x: cur.lastX, y: cur.lastY };
        selectedTileExplicit = true;
        inspectorPanel.setTile(selectedTile);
        liveMode.onTileSelected(selectedTile);
      }
      if (count > 0) onDocMutated();
      else scheduleRender(false);
      return;
    }

    if (cur.kind === "select" && selection) {
      const x1 = selection.x;
      const y1 = selection.y;
      const x2 = selection.x + selection.width - 1;
      const y2 = selection.y + selection.height - 1;
      clipboard = doc.copyRegion(x1, y1, x2, y2);
      selectedTile = { x: x1, y: y1 };
      selectedTileExplicit = true;
      inspectorPanel.setTile(selectedTile);
      liveMode.onTileSelected(selectedTile);
      updateUI();
      if (leftTab === "prefabs") renderPrefabsPane();
      toast(copiedText(clipboard));
      scheduleRender(false);
    }
  };

  function copiedText({ width, height }: { width: number; height: number }): string {
    if (desk) return copiedNote(desk.keys, width, height);
    return tr("clipboardReady").replace("{w}", String(width)).replace("{h}", String(height));
  }

  canvas.addEventListener("pointerup", (e) => finishPointer(e, false), { signal });
  canvas.addEventListener("pointercancel", (e) => finishPointer(e, true), { signal });
  canvas.addEventListener("pointerleave", () => {
    if (!drag) {
      hoverTile = null;
      updateStatusBar();
      scheduleRender(false);
    }
  }, { signal });

  // --- Keyboard Shortcuts & Modifier States (Alt Eyedropper, X Quick Eraser, Space Pan) ---
  window.addEventListener("keydown", (e) => {
    if (desk && (!desk.onMap || frame.inert || document.querySelector("dialog[open]"))) return;
    const mod = e.ctrlKey || e.metaKey;
    if ((drag?.kind === "move" || drag?.kind === "move_area") && e.key !== "Shift" && e.key !== "Escape") endStroke();

    // Global Ctrl shortcuts even if focus is in sidebars
    if (mod && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void saveCurrentMap();
      return;
    }
    if (mod && e.key.toLowerCase() === "f") {
      e.preventDefault();
      searchModal.open(activeBrush.path);
      return;
    }
    if (mod && e.key.toLowerCase() === "o") {
      e.preventDefault();
      openMapDialog();
      return;
    }

    if (isInputFocused(e.target) && !/^F\d+$/.test(e.key)) return;
    if (deskView?.keydown(e)) return;

    if (e.key === "Alt") {
      if (!altHeld && !deskView?.strong) {
        altHeld = true;
        updateModifierBadge();
        scheduleRender(false);
      }
      return;
    }
    if (e.code === "Space") {
      e.preventDefault();
      if (!spaceHeld) {
        spaceHeld = true;
        frame.classList.add("wb2-panning");
      }
      return;
    }
    if (!mod && e.key.toLowerCase() === "x" && !e.repeat) {
      xHeld = true;
      updateModifierBadge();
      scheduleRender(false);
      return;
    }

    if (mod) {
      const k = e.key.toLowerCase();
      if (k === "z" && !e.shiftKey) {
        e.preventDefault();
        if (doc.undo()) onDocMutated();
      } else if (k === "y" || (k === "z" && e.shiftKey)) {
        e.preventDefault();
        if (doc.redo()) onDocMutated();
      } else if (k === "c") {
        e.preventDefault();
        if (selection) {
          clipboard = doc.copyRegion(
            selection.x,
            selection.y,
            selection.x + selection.width - 1,
            selection.y + selection.height - 1,
          );
          toast(copiedText(clipboard));
          updateUI();
        } else if (selectedTile) {
          clipboard = doc.copyRegion(selectedTile.x, selectedTile.y, selectedTile.x, selectedTile.y);
          updateUI();
        }
      } else if (k === "x") {
        e.preventDefault();
        if (selection) {
          const x1 = selection.x;
          const y1 = selection.y;
          const x2 = x1 + selection.width - 1;
          const y2 = y1 + selection.height - 1;
          clipboard = doc.copyRegion(x1, y1, x2, y2);
          doc.eraseRect(x1, y1, x2, y2, filter, projectIndex);
          onDocMutated();
        }
      } else if (k === "v") {
        if (clipboard) {
          e.preventDefault();
          setTool("paste");
        }
      }
      return;
    }

    // Number keys 1..9 -> Hotbar slots
    if (e.key >= "1" && e.key <= "9") {
      e.preventDefault();
      hotbar.selectSlot(Number(e.key) - 1);
      return;
    }
    if (e.key === "[") {
      e.preventDefault();
      hotbar.stepPage(-1);
      return;
    }
    if (e.key === "]") {
      e.preventDefault();
      hotbar.stepPage(1);
      return;
    }

    switch (e.key.toLowerCase()) {
      case "b": setTool("brush"); break;
      case "l": setTool("line"); break;
      case "c": setTool("connect"); break;
      case "r":
        if (tool === "paste" || e.shiftKey) rotateActive();
        else setTool("rect");
        break;
      case "f": setTool("fill"); break;
      case "e": setTool("erase"); break;
      case "s": setTool("select"); break;
      case "v":
        if (clipboard) setTool("paste");
        break;
      case "i": setTool("inspect"); break;
      case "m":
        if (desk) setTool("move");
        break;
      case "p": {
        const target = hoverTile ?? selectedTile;
        if (target) pickAt(target.x, target.y, e.shiftKey);
        break;
      }
      case "q": rotateActive(); break;
      case "h": mirrorActive("h"); break;
      case "j": mirrorActive("v"); break;
      case "g":
        showGrid = !showGrid;
        updateUI();
        scheduleRender(false);
        break;
      case "0": fitCamera(); break;
      case "delete":
      case "backspace":
        if (selection) {
          e.preventDefault();
          const c = doc.eraseRect(
            selection.x,
            selection.y,
            selection.x + selection.width - 1,
            selection.y + selection.height - 1,
            filter,
            projectIndex,
          );
          if (c > 0) onDocMutated();
        }
        break;
      case "escape":
        if (pickNext) {
          pickNext = false;
          updateModifierBadge();
        } else if (drag) {
          const cur = drag;
          if (cur.kind === "move" || cur.kind === "move_area") cancelMove(cur);
          endStroke();
        } else if (searchModal.isOpen) {
          searchModal.close();
        } else if (!layerPopover.hidden) {
          layerPopover.hidden = true;
          layersBtn.setAttribute("aria-pressed", "false");
        } else if (tool === "paste") {
          setTool("brush");
        } else if (selection) {
          selection = null;
        } else if (frame.classList.contains("wb-focus")) {
          focusBtn.click();
        }
        scheduleRender(false);
        break;
    }
  }, { signal });

  window.addEventListener("keyup", (e) => {
    deskView?.keyup(e);
    if (e.key === "Alt") {
      altHeld = false;
      updateModifierBadge();
      scheduleRender(false);
    } else if (e.code === "Space") {
      spaceHeld = false;
      frame.classList.remove("wb2-panning");
    } else if (e.key.toLowerCase() === "x") {
      xHeld = false;
      updateModifierBadge();
      scheduleRender(false);
    }
  }, { signal });

  window.addEventListener("blur", releaseKeys, { signal });

  function releaseKeys(): void {
    altHeld = false;
    xHeld = false;
    spaceHeld = false;
    deskView?.release();
    frame.classList.remove("wb2-panning");
    updateModifierBadge();
    scheduleRender(false);
  }

  // --- Ghost & Frame Rendering ---
  function buildHoverAndGhost(): { hover: HoverHighlight | null; ghost: GhostPreview | null } {
    if (!hoverTile && !drag) return { hover: null, ghost: null };

    if ((altHeld || pickNext || deskView?.held === "pick") && hoverTile) {
      return {
        hover: { x: hoverTile.x, y: hoverTile.y, color: "pick" },
        ghost: { points: [hoverTile], valid: true, mode: "pick" },
      };
    }

    if (drag) {
      if (drag.kind === "line") {
        const pts = linePoints(drag.startX, drag.startY, drag.lastX, drag.lastY);
        return {
          hover: hoverTile ? { x: hoverTile.x, y: hoverTile.y, color: "hover" } : null,
          ghost: {
            points: pts,
            valid: true,
            mode: "line",
            prefabs: activeStamp ?? [activeBrush],
          },
        };
      }
      if (drag.kind === "connect") {
        const pts = drag.connectPoints?.length ? drag.connectPoints : [{ x: drag.startX, y: drag.startY }];
        const cfg = getActiveSmartConfig();
        const previews = previewSmartStroke(pts, cfg, projectIndex);
        const rep = previews.length ? [previews[Math.floor(previews.length / 2)]] : undefined;
        return {
          hover: hoverTile ? { x: hoverTile.x, y: hoverTile.y, color: "hover" } : null,
          ghost: {
            points: pts,
            valid: true,
            mode: "line",
            prefabs: rep,
          },
        };
      }
      if (drag.kind === "rect" || drag.kind === "rect_outline") {
        const pts = rectPoints(drag.startX, drag.startY, drag.lastX, drag.lastY, drag.kind === "rect");
        return {
          hover: hoverTile ? { x: hoverTile.x, y: hoverTile.y, color: "hover" } : null,
          ghost: {
            points: pts,
            valid: true,
            mode: "rect",
            prefabs: activeStamp ?? [activeBrush],
          },
        };
      }
      if (drag.kind === "erase_rect") {
        const pts = rectPoints(drag.startX, drag.startY, drag.lastX, drag.lastY, true);
        return {
          hover: hoverTile ? { x: hoverTile.x, y: hoverTile.y, color: "delete" } : null,
          ghost: { points: pts, valid: true, mode: "erase" },
        };
      }
      if (drag.kind === "select") {
        return {
          hover: hoverTile ? { x: hoverTile.x, y: hoverTile.y, color: "select" } : null,
          ghost: null,
        };
      }
    }

    if (!hoverTile) return { hover: null, ghost: null };

    if (xHeld || deskView?.held === "delete" || tool === "erase") {
      return {
        hover: { x: hoverTile.x, y: hoverTile.y, color: "delete" },
        ghost: { points: [hoverTile], valid: true, mode: "erase" },
      };
    }

    if (tool === "paste" && clipboard) {
      return {
        hover: { x: hoverTile.x, y: hoverTile.y, color: "hover" },
        ghost: {
          points: [hoverTile],
          valid: true,
          mode: "paste",
          block: {
            width: clipboard.width,
            height: clipboard.height,
            tiles: clipboard.tiles,
          },
        },
      };
    }

    if (tool === "connect") {
      const cfg = getActiveSmartConfig();
      const previews = previewSmartStroke([hoverTile], cfg, projectIndex);
      return {
        hover: { x: hoverTile.x, y: hoverTile.y, color: "hover" },
        ghost: {
          points: [hoverTile],
          valid: true,
          mode: "place",
          prefabs: previews.length ? [previews[0]] : undefined,
        },
      };
    }

    if (tool === "brush" || tool === "line" || tool === "rect" || tool === "rect_outline") {
      return {
        hover: { x: hoverTile.x, y: hoverTile.y, color: "hover" },
        ghost: {
          points: [hoverTile],
          valid: true,
          mode: "place",
          prefabs: activeStamp ?? [activeBrush],
        },
      };
    }

    return {
      hover: { x: hoverTile.x, y: hoverTile.y, color: tool === "inspect" ? "select" : "hover" },
      ghost: null,
    };
  }

  function drawFrame(): void {
    const lightTheme = document.documentElement.dataset.theme === "light";
    const { hover, ghost } = buildHoverAndGhost();
    const activeSel = selection ?? (selectedTile ? { x: selectedTile.x, y: selectedTile.y, width: 1, height: 1 } : null);

    const viewport = renderer.render(doc, {
      camera,
      filter,
      grid: showGrid,
      lightTheme,
      neutral: !!desk,
      multiZPreview: multiZPreview && doc.zLevels.length > 1,
      selection: activeSel,
      hover,
      ghost,
    });

    if (viewport && !minimapCollapsed && !minimapCanvas.parentElement?.hidden) {
      renderer.renderMinimap(minimapCanvas, doc, camera, viewport.cssW, viewport.cssH, !!desk);
    }

    updateStatusBar();
  }

  // --- UI Sync ---
  function updateModifierBadge(): void {
    if (deskView) {
      const mode = altHeld || pickNext || deskView.held === "pick" ? "pick" : xHeld || deskView.held === "delete" ? "erase" : "";
      if (mode) frame.dataset.mod = mode;
      else delete frame.dataset.mod;
      deskView.status();
      return;
    }
    if (altHeld) {
      modStatus.hidden = false;
      modStatus.className = "wb2-mod-pill is-pick";
      modStatus.textContent = `ALT · ${tr("eyedropper")}`;
      frame.dataset.mod = "pick";
    } else if (xHeld) {
      modStatus.hidden = false;
      modStatus.className = "wb2-mod-pill is-erase";
      modStatus.textContent = `X · ${tr("quickErase")}`;
      frame.dataset.mod = "erase";
    } else {
      modStatus.hidden = true;
      delete frame.dataset.mod;
    }
  }

  function setLabel(node: HTMLElement, value: string) {
    if (node.textContent !== value) node.textContent = value;
  }

  function updateStatusBar(): void {
    deskView?.status();
    const p = hoverTile ?? selectedTile;
    setLabel(coordStatus, p ? `X ${p.x}  Y ${p.y}  Z ${doc.z}` : `${doc.width}×${doc.height} Z${doc.z}`);
    setLabel(zoomLabel, `${Math.round((camera.zoom / 32) * 100)}%`);
    setLabel(backendStatus, renderer.backend.toUpperCase());
    const tip = renderer.backend === "webgl2"
      ? tr("backendWebgl2Tip")
      : tr("backendCanvas2dTip");
    if (backendStatus.title !== tip) backendStatus.title = tip;

    if (tool === "connect") {
      const cfg = getActiveSmartConfig();
      const layerTag = cfg.kind === "pipe" ? ` · L${cfg.pipingLayer}` : "";
      setLabel(brushStatus, `CONNECT(${cfg.kind.toUpperCase()}) · ${cfg.basePath}${layerTag}`);
    } else if (activeStamp) {
      setLabel(brushStatus, `${tr("stamp")} (${activeStamp.length} atoms)`);
    } else {
      const d = parseNumericVar(activeBrush, "dir") ?? projectIndex?.types[activeBrush.path]?.dir ?? 2;
      const g = DIR_GLYPH[d] ?? "";
      setLabel(brushStatus, `${activeBrush.path}${g ? ` ${g}` : ""} · ${smartReplace ? "SMART" : "ADD"}`);
    }

    const changedCount = doc.totalChangedTiles;
    setLabel(editsStatus, changedCount > 0 ? `${changedCount} Δ` : tr("editedBadge") + ": 0");
    editsStatus.classList.toggle("has-edits", changedCount > 0);

    const st = atlas.getStats();
    setLabel(atlasStatus, `${st.sheetsLoaded} DMI · ${st.spritesCached} spr${st.pending ? ` · ${st.pending}…` : ""}`);
  }

  function updateUI(): void {
    const dirty = doc.dirty;
    document.documentElement.dataset.worldDirty = frame.dataset.dirty = String(dirty);
    const displayName = doc.displayTitle
      ? doc.displayTitle
      : doc.path
      ? doc.path.split(/[\\/]/).at(-1)!
      : tr("untitled");
    titleEl.textContent = displayName;
    titleEl.title = doc.path ?? doc.displayTitle ?? tr("untitled");
    dimsBadge.textContent = `${doc.width}×${doc.height}`;

    // Sync Z selector options
    const wantedOptions = doc.zLevels.map((z) => `${z}:${doc.zNames?.get(z) ?? ""}`);
    const currentOptions = Array.from(zSelect.options).map((o) => `${o.value}:${o.dataset.zname ?? ""}`);
    if (wantedOptions.join(",") !== currentOptions.join(",")) {
      zSelect.replaceChildren(
        ...doc.zLevels.map((z) => {
          const zName = doc.zNames?.get(z);
          const opt = new Option(zName ? `Z${z} · ${zName}` : `Z${z}`, String(z));
          if (zName) opt.dataset.zname = zName;
          return opt;
        }),
      );
    }
    zSelect.value = String(doc.z);

    multiZBtn.hidden = doc.zLevels.length <= 1;
    multiZBtn.setAttribute("aria-pressed", String(multiZPreview));

    undoBtn.disabled = !doc.canUndo;
    redoBtn.disabled = !doc.canRedo;

    for (const [id, b] of toolButtons) {
      b.setAttribute("aria-pressed", String(id === tool));
      if (id === "paste") b.disabled = !clipboard;
    }

    smartBtn.setAttribute("aria-pressed", String(smartReplace));
    gridBtn.setAttribute("aria-pressed", String(showGrid));
    areaTintBtn.setAttribute("aria-pressed", String(filter.areaTint));
    pasteModeBtn.hidden = !clipboard;
    pasteModeBtn.textContent = pasteMergeMode === "replace" ? tr("pasteModeReplace") : tr("pasteModeOverlay");

    const exportOnly = workspaceReadonly || doc.isLiveSnapshot;
    if (doc.isLiveSnapshot) {
      roBadge.hidden = false;
      roBadge.classList.add("is-snapshot");
      roBadge.textContent = zhUi() ? "实机快照 · 仅导出" : "LIVE SNAPSHOT · EXPORT ONLY";
      roBadge.title = zhUi()
        ? `来源：实机 Z${doc.liveZ ?? 1} 起点 (${doc.liveOriginX}, ${doc.liveOriginY})，不会污染服务器磁盘`
        : `Virtual snapshot from live Z${doc.liveZ ?? 1} origin (${doc.liveOriginX}, ${doc.liveOriginY}); export-only`;
    } else if (workspaceReadonly) {
      roBadge.hidden = false;
      roBadge.classList.remove("is-snapshot");
      roBadge.textContent = zhUi() ? "只读保护 · 仅导出" : "READ-ONLY · EXPORT ONLY";
      roBadge.title = zhUi()
        ? "生产服工作区只读保护已启用：禁止覆盖服务器磁盘地图，仅支持导出 .dmm 与实时推送"
        : "Workspace read-only guard active: disk writes blocked, export .dmm or push live edits";
    } else {
      roBadge.hidden = true;
    }
    saveBtnLabel.textContent = exportOnly ? tr("exportDmm") : tr("saveMap");
    saveBtn.title = exportOnly
      ? `${tr("exportDmm")} (Ctrl+S)`
      : `${tr("saveMap")} (Ctrl+S)`;
    workspaceBtn.hidden = Boolean(api.demo) || workspaceReadonly;
    saveBtn.classList.toggle("is-dirty", dirty);
    liveBtn.setAttribute("aria-pressed", String(liveMode.isOpen || liveMode.isActive));
    liveBtn.classList.toggle("is-live-ready", liveMode.isReady);
    liveBtn.classList.toggle("is-live-booting", liveMode.currentPhase === "booting");
    vvTabDot.hidden = !liveMode.isReady;
    updateModifierBadge();
    updateStatusBar();
    deskView?.sync();
  }

  // --- Observers & Lifecycle ---
  const resizeObserver = new ResizeObserver(() => scheduleRender(true));
  resizeObserver.observe(canvas);
  // Moving between displays can change DPR without changing CSS dimensions.
  window.addEventListener("resize", () => scheduleRender(true), { signal });
  canvas.addEventListener("webglcontextrestored", () => scheduleRender(true), { signal });

  const themeObserver = new MutationObserver(() => scheduleRender(false));
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });

  const refreshLocale = () => {
    const setBtnLabel = (button: HTMLElement, text: string) => {
      const span = button.querySelector("span");
      if (span) span.textContent = text;
    };
    setBtnLabel(multiZBtn, tr("multiZPreview"));
    multiZBtn.title = tr("multiZPreviewTip");
    workspaceBtn.title = tr("switchWorkspace");
    workspaceBtn.setAttribute("aria-label", tr("switchWorkspace"));
    setBtnLabel(openBtn, tr("openMap"));
    openBtn.title = `${tr("openMap")} (Ctrl+O)`;
    setBtnLabel(newBtn, tr("new"));
    setBtnLabel(exportBtn, tr("exportDmm"));
    setBtnLabel(liveBtn, tr("liveMode"));
    focusBtn.title = tr("expand");
    toggleLeftBtn.title = tr("toggleLeft");
    toggleRightBtn.title = tr("toggleRight");
    setBtnLabel(smartBtn, tr("smartReplace"));
    smartBtn.title = tr("smartReplaceTip");
    setBtnLabel(gridBtn, tr("grid"));
    gridBtn.title = `${tr("grid")} (G)`;
    setBtnLabel(areaTintBtn, tr("areaTint"));
    setBtnLabel(layersBtn, tr("layerFilter"));
    setBtnLabel(searchBtn, tr("globalSearch"));
    searchBtn.title = `${tr("globalSearch")} (Ctrl+F)`;
    setBtnLabel(lintBtn, tr("lintMap"));
    undoBtn.title = `${tr("undo")} (Ctrl+Z)`;
    redoBtn.title = `${tr("redo")} (Ctrl+Y)`;
    rotateBtn.title = `${tr("rotate")} (Q / R)`;
    mirrorHBtn.title = `${tr("mirrorH")} (H)`;
    mirrorVBtn.title = `${tr("mirrorV")} (J)`;
    fitBtn.title = `${tr("fit")} (0)`;
    tabTypesBtn.textContent = tr("tabTypes");
    tabPrefabsBtn.textContent = tr("tabPrefabs");
    tabLintBtn.replaceChildren(tr("tabLint"), lintBadgeEl);
    tabInspBtn.textContent = tr("tabInspector");
    tabLiveVvBtn.replaceChildren(tr("tabLiveVv"), vvTabDot);
    if (projectIndex) {
      dmeBadge.textContent = tr("dmeReady")
        .replace("{n}", String(projectIndex.type_count ?? Object.keys(projectIndex.types).length))
        .replace("{ms}", String(projectIndex.parse_ms ?? 0));
      dmeBadge.title = `${projectIndex.dme || ".dme"} · ${tr("reindexDme")}`;
    } else if (api.demo) {
      dmeBadge.textContent = tr("dmeFallback");
    }
    renderConnectBar();
    if (leftTab === "lint") renderLintPane();
    liveMode.refreshLocale();
    updateUI();
    deskView?.relabel();
  };
  window.addEventListener("dmrun-studio-lang-changed", refreshLocale, { signal });

  signal.addEventListener("abort", () => {
    if (maps.active) leaveSession();
    if (desk) maps.remember();
    clearTimeout(autosaveTimer);
    cancelAnimationFrame(renderRaf);
    resizeObserver.disconnect();
    themeObserver.disconnect();
    renderer.dispose();
    atlas.dispose();
  }, { once: true });

  // Initial sync & boot
  deskView = deskHandle && createDeskView(deskHandle);
  if (desk && hadSessionDoc) enterSession(session);
  else {
    selectedTile = { x: Math.ceil(doc.width / 2), y: Math.ceil(doc.height / 2) };
    selectedTileExplicit = false;
  }
  syncTreeAndHotbar();
  inspectorPanel.setTile(selectedTile);
  liveMode.onTileSelected(selectedTile);
  updateUI();

  // Check crash-safe autosave recovery on fresh boot
  const draftId = desk || crop || doc.dirty ? undefined : maps.drafts.ids().find((id) => !maps.list.some((item) => item.id === id && item.doc));
  const snap = draftId === undefined ? undefined : maps.drafts.read(draftId);
  if (snap && draftId !== undefined) {
    run(async () => {
      if (await confirmModal(tr("draftRecovered"), { signal })) {
        if (signal.aborted) return;
        const restored = await docFromDraft(snap);
        if (signal.aborted) return;
        enterSession(maps.restore(draftId, restored));
        fitCamera();
        if (restored.path) toast(`${restored.path} (${doc.width}×${doc.height} · Z${doc.z})`);
        onDocMutated();
      } else if (!signal.aborted) {
        maps.drafts.drop(draftId);
      }
    });
  }

  // Kick off automatic .dme indexing and Studio readonly capability check in background
  void fetchProjectIndex(false);
  if (!api.demo) {
    void api
      .request<{ info?: { workspace_readonly?: boolean } }>("studio/info", { signal })
      .then((resp) => {
        if (signal.aborted) return;
        const ro = Boolean(resp?.info?.workspace_readonly);
        if (ro !== workspaceReadonly) {
          workspaceReadonly = ro;
          updateUI();
        }
      })
      .catch(() => {
        // ignore studio/info probe failure
      });
  }

  // If opened from Atelier DMM inspector with a Crop, load the full Z-level and center camera on crop!
  if (crop && !api.demo) {
    run(() =>
      openWorkspaceMap(crop.path, crop.z, {
        centerX: crop.x + crop.width / 2,
        centerY: crop.y + crop.height / 2,
        zoom: 32,
      })
    );
  } else if (deskAttachedAction || wanted) {
    // createDeskView() -> desk.attach() already initiated a map load, switch, close, or crop.
  } else if (waiting && !maps.active) {
    run(async () => {
      await showSession(waiting);
      if (signal.aborted || maps.active || (wanted && wanted !== waiting)) return;
      enterSession(maps.add(MapDocument.createStarterStation(), true));
      fitCamera();
    });
  } else if (!hadSessionDoc || !session.camera) {
    requestAnimationFrame(() => fitCamera());
  } else {
    requestAnimationFrame(() => scheduleRender(true));
  }
}

function wireSidebarResizer(
  handle: HTMLElement,
  cssVar: string,
  minPx: number,
  maxPx: number,
  direction: 1 | -1,
  signal: AbortSignal,
): void {
  let startX = 0;
  let startW = 0;
  let hostEl: HTMLElement | null = null;
  let dragging = false;

  handle.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    hostEl = handle.closest(".wb2");
    if (!hostEl) return;
    dragging = true;
    startX = e.clientX;
    const sibling = direction === 1 ? handle.previousElementSibling : handle.nextElementSibling;
    startW = sibling ? sibling.getBoundingClientRect().width : 260;
    handle.setPointerCapture(e.pointerId);
    handle.classList.add("is-dragging");
  }, { signal });

  handle.addEventListener("pointermove", (e) => {
    if (!dragging || !hostEl) return;
    const delta = (e.clientX - startX) * direction;
    const next = Math.max(minPx, Math.min(maxPx, Math.round(startW + delta)));
    hostEl.style.setProperty(cssVar, `${next}px`);
  }, { signal });

  const stop = () => {
    dragging = false;
    handle.classList.remove("is-dragging");
  };
  handle.addEventListener("pointerup", stop, { signal });
  handle.addEventListener("pointercancel", stop, { signal });
}

(host as WorldScript).mount = mount;
if (typeof window !== "undefined") {
  (window as unknown as Record<string, unknown>).__dmrunWorld = { mount };
}
