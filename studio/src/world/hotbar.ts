import { el, toast } from "../tools-host";
import type { AtlasManager, SpriteEntry } from "./atlas";
import { createDragGrip } from "./floating-panel";
import { clonePrefab, cloneStack, makePrefab, parseNumericVar } from "./map-doc";
import type { PrefabDto, ProjectIndexV2 } from "./project-types";
import { drawThumbCanvas } from "./tree";
import { tr } from "./copy";

export type HotbarSlot =
  | {
    kind: "prefab";
    prefab: PrefabDto;
    label: string;
  }
  | {
    kind: "stamp";
    stack: PrefabDto[];
    label: string;
  };

export interface HotbarPage {
  id: string;
  name: string;
  builtin?: boolean;
  slots: (HotbarSlot | null)[];
}

const STORAGE_KEY = "dmrun.world2.hotbar.v1";
const SLOTS_PER_PAGE = 9;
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

interface BuiltinSpec {
  id: string;
  nameKey: string;
  items: { label: string; candidates: string[]; fallbackPattern?: RegExp }[];
}

const BUILTIN_PAGES: BuiltinSpec[] = [
  {
    id: "common",
    nameKey: "hbCommon",
    items: [
      { label: "Floor", candidates: ["/turf/open/floor/iron", "/turf/open/floor/plasteel", "/turf/simulated/floor/plasteel"], fallbackPattern: /\/turf\/.*floor/ },
      { label: "Plating", candidates: ["/turf/open/floor/plating", "/turf/simulated/floor/plating"], fallbackPattern: /\/turf\/.*plating/ },
      { label: "Wall", candidates: ["/turf/closed/wall", "/turf/simulated/wall"], fallbackPattern: /\/turf\/.*wall$/ },
      { label: "R-Wall", candidates: ["/turf/closed/wall/r_wall", "/turf/simulated/wall/r_wall"], fallbackPattern: /\/turf\/.*r_wall/ },
      { label: "Space", candidates: ["/turf/open/space", "/turf/space"], fallbackPattern: /\/turf\/.*space/ },
      { label: "Airlock", candidates: ["/obj/machinery/door/airlock", "/obj/machinery/door/airlock/public"], fallbackPattern: /\/obj\/machinery\/door\/airlock/ },
      { label: "Light", candidates: ["/obj/machinery/light", "/obj/machinery/light/small"], fallbackPattern: /\/obj\/machinery\/light/ },
      { label: "Table", candidates: ["/obj/structure/table", "/obj/structure/table/reinforced"], fallbackPattern: /\/obj\/structure\/table/ },
      { label: "Chair", candidates: ["/obj/structure/chair", "/obj/structure/chair/office"], fallbackPattern: /\/obj\/structure\/chair/ },
    ],
  },
  {
    id: "structure",
    nameKey: "hbStructure",
    items: [
      { label: "Wall", candidates: ["/turf/closed/wall", "/turf/simulated/wall"], fallbackPattern: /\/turf\/.*wall$/ },
      { label: "R-Wall", candidates: ["/turf/closed/wall/r_wall", "/turf/simulated/wall/r_wall"], fallbackPattern: /\/turf\/.*r_wall/ },
      { label: "Window", candidates: ["/obj/structure/window/reinforced/fulltile", "/obj/structure/window/fulltile", "/obj/structure/window"], fallbackPattern: /\/obj\/structure\/window/ },
      { label: "Grille", candidates: ["/obj/structure/grille"], fallbackPattern: /\/obj\/structure\/grille/ },
      { label: "Airlock", candidates: ["/obj/machinery/door/airlock"], fallbackPattern: /\/obj\/machinery\/door\/airlock$/ },
      { label: "GlassDoor", candidates: ["/obj/machinery/door/airlock/public/glass", "/obj/machinery/door/airlock/glass"], fallbackPattern: /\/obj\/machinery\/door\/airlock.*glass/ },
      { label: "Firelock", candidates: ["/obj/machinery/door/firedoor"], fallbackPattern: /\/obj\/machinery\/door\/firedoor/ },
      { label: "ExtLock", candidates: ["/obj/machinery/door/airlock/external"], fallbackPattern: /\/obj\/machinery\/door\/airlock\/external/ },
      { label: "Lattice", candidates: ["/obj/structure/lattice", "/obj/structure/lattice/catwalk"], fallbackPattern: /\/obj\/structure\/lattice/ },
    ],
  },
  {
    id: "atmos",
    nameKey: "hbAtmos",
    items: [
      { label: "Supply", candidates: ["/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4", "/obj/machinery/atmospherics/pipe/simple/supply/hidden"], fallbackPattern: /\/obj\/machinery\/atmospherics\/pipe.*supply/ },
      { label: "Scrub", candidates: ["/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2", "/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden"], fallbackPattern: /\/obj\/machinery\/atmospherics\/pipe.*scrub/ },
      { label: "Pipe", candidates: ["/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible", "/obj/machinery/atmospherics/pipe/simple/general/visible"], fallbackPattern: /\/obj\/machinery\/atmospherics\/pipe/ },
      { label: "Vent", candidates: ["/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4", "/obj/machinery/atmospherics/unary/vent_pump/on"], fallbackPattern: /vent_pump/ },
      { label: "Scrubber", candidates: ["/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2", "/obj/machinery/atmospherics/unary/vent_scrubber/on"], fallbackPattern: /vent_scrubber/ },
      { label: "AirAlarm", candidates: ["/obj/machinery/airalarm/directional/north", "/obj/machinery/airalarm"], fallbackPattern: /airalarm/ },
      { label: "Disposal", candidates: ["/obj/structure/disposalpipe/segment"], fallbackPattern: /\/obj\/structure\/disposalpipe\/segment/ },
      { label: "Trunk", candidates: ["/obj/structure/disposalpipe/trunk"], fallbackPattern: /\/obj\/structure\/disposalpipe\/trunk/ },
      { label: "Bin", candidates: ["/obj/machinery/disposal/bin", "/obj/machinery/disposal"], fallbackPattern: /\/obj\/machinery\/disposal/ },
    ],
  },
  {
    id: "power",
    nameKey: "hbPower",
    items: [
      { label: "Cable", candidates: ["/obj/structure/cable", "/obj/structure/cable/yellow"], fallbackPattern: /\/obj\/structure\/cable/ },
      { label: "APC", candidates: ["/obj/machinery/power/apc/auto_name/directional/north", "/obj/machinery/power/apc"], fallbackPattern: /\/obj\/machinery\/power\/apc/ },
      { label: "Terminal", candidates: ["/obj/machinery/power/terminal"], fallbackPattern: /\/obj\/machinery\/power\/terminal/ },
      { label: "SMES", candidates: ["/obj/machinery/power/smes/engineering", "/obj/machinery/power/smes"], fallbackPattern: /\/obj\/machinery\/power\/smes/ },
      { label: "Light", candidates: ["/obj/machinery/light"], fallbackPattern: /\/obj\/machinery\/light/ },
      { label: "FireAlarm", candidates: ["/obj/machinery/firealarm/directional/north", "/obj/machinery/firealarm"], fallbackPattern: /firealarm/ },
      { label: "Console", candidates: ["/obj/machinery/computer/communications", "/obj/machinery/computer"], fallbackPattern: /\/obj\/machinery\/computer/ },
      { label: "Closet", candidates: ["/obj/structure/closet", "/obj/structure/closet/crate"], fallbackPattern: /\/obj\/structure\/closet/ },
      { label: "Area", candidates: ["/area/station/hallway/primary", "/area/station/maintenance/department", "/area/space"], fallbackPattern: /\/area\/station/ },
    ],
  },
];

function shortLabel(path: string): string {
  const seg = path.slice(path.lastIndexOf("/") + 1) || path;
  return seg.length > 10 ? seg.slice(0, 9) + "…" : seg;
}

function resolveCandidate(
  candidates: string[],
  availablePaths: Set<string>,
  fallbackPattern?: RegExp,
): string {
  for (const c of candidates) {
    if (availablePaths.has(c)) return c;
  }
  if (fallbackPattern && availablePaths.size > 0) {
    for (const p of availablePaths) {
      if (fallbackPattern.test(p)) return p;
    }
  }
  return candidates[0];
}

export interface HotbarLook {
  thumb: (canvas: HTMLCanvasElement, entry: SpriteEntry | undefined) => void;
}

export interface HotbarCallbacks {
  getIndex: () => ProjectIndexV2 | undefined;
  captureCurrent: () => HotbarSlot;
  onActivateSlot: (slot: HotbarSlot) => void;
}

export class MappingHotbar {
  readonly root: HTMLElement;
  readonly headEl: HTMLElement;
  private pageTabsEl: HTMLElement;
  readonly slotsEl: HTMLElement;

  private pages: HotbarPage[] = [];
  private activePageIdx = 0;
  private activeSlotIdx = -1;
  private draggingSlotIdx: number | null = null;
  private unwatchAtlas: () => void;
  private thumbRaf = 0;
  private userCustomized = false;

  constructor(
    private atlas: AtlasManager,
    private cb: HotbarCallbacks,
    signal: AbortSignal,
    private look?: HotbarLook,
  ) {
    this.pageTabsEl = el("div", "wb-hb-pages");
    this.slotsEl = el("div", "wb-hb-slots");

    const prevBtn = el("button", "wb-hb-nav", "‹");
    prevBtn.type = "button";
    prevBtn.title = tr("prevPage") + " ([)";
    prevBtn.onclick = () => this.stepPage(-1);

    const nextBtn = el("button", "wb-hb-nav", "›");
    nextBtn.type = "button";
    nextBtn.title = tr("nextPage") + " (])";
    nextBtn.onclick = () => this.stepPage(1);

    const storeBtn = el("button", "wb-hb-store", tr("storeSlot"));
    storeBtn.type = "button";
    storeBtn.title = tr("storeSlotTip");
    storeBtn.onclick = () => this.storeCurrentBrush();

    const addPageBtn = el("button", "wb-hb-nav", "+");
    addPageBtn.type = "button";
    addPageBtn.title = tr("newHotbarPage");
    addPageBtn.onclick = () => this.addCustomPage();

    const dragGrip = createDragGrip();
    dragGrip.title = tr("dragPanelTip");
    const topBar = el("div", "wb-hb-head", dragGrip, prevBtn, this.pageTabsEl, nextBtn, addPageBtn, storeBtn);
    topBar.title = tr("dragPanelTip");
    this.headEl = topBar;
    this.root = el("div", "wb-hotbar", topBar, this.slotsEl);

    this.loadPages();
    this.render();

    this.unwatchAtlas = this.atlas.watch(() => {
      if (!this.thumbRaf) {
        this.thumbRaf = requestAnimationFrame(() => {
          this.thumbRaf = 0;
          this.refreshThumbs();
        });
      }
    });

    signal.addEventListener("abort", () => {
      cancelAnimationFrame(this.thumbRaf);
      this.unwatchAtlas();
    }, { once: true });
  }

  private buildDefaultPages(availablePaths: Set<string>): HotbarPage[] {
    return BUILTIN_PAGES.map((spec) => ({
      id: spec.id,
      name: tr(spec.nameKey),
      builtin: true,
      slots: spec.items.slice(0, SLOTS_PER_PAGE).map((item) => {
        const resolved = resolveCandidate(item.candidates, availablePaths, item.fallbackPattern);
        return {
          kind: "prefab" as const,
          prefab: makePrefab(resolved),
          label: item.label,
        };
      }),
    }));
  }

  private loadPages(): void {
    try {
      const raw = localStorage.getItem(STORAGE_KEY);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed) && parsed.length > 0) {
          this.pages = parsed.map((p: HotbarPage) => ({
            id: String(p.id || Math.random()),
            name: String(p.name || "Page"),
            builtin: !!p.builtin,
            slots: Array.from({ length: SLOTS_PER_PAGE }, (_, i) => p.slots?.[i] ?? null),
          }));
          this.userCustomized = true;
          return;
        }
      }
    } catch {
      // Fallback to defaults
    }
    this.pages = this.buildDefaultPages(new Set());
  }

  private savePages(): void {
    this.userCustomized = true;
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(this.pages));
    } catch {
      // Ignore quota errors
    }
  }

  /**
   * Auto-remap built-in starter pages to exact paths present in the loaded `.dme` / `.dmm`
   * if the user hasn't customized them yet.
   */
  syncAvailablePaths(availablePaths: Set<string>): void {
    if (this.userCustomized || availablePaths.size === 0) return;
    this.pages = this.buildDefaultPages(availablePaths);
    this.render();
  }

  stepPage(delta: number): void {
    if (this.pages.length === 0) return;
    this.activePageIdx = (this.activePageIdx + delta + this.pages.length) % this.pages.length;
    this.activeSlotIdx = -1;
    this.render();
  }

  selectSlot(slotIdx: number): void {
    const page = this.pages[this.activePageIdx];
    if (!page || slotIdx < 0 || slotIdx >= SLOTS_PER_PAGE) return;
    const slot = page.slots[slotIdx];
    if (!slot) {
      // Clicking empty slot captures current brush into it
      page.slots[slotIdx] = this.cloneSlot(this.cb.captureCurrent());
      this.activeSlotIdx = slotIdx;
      this.savePages();
      this.render();
      toast(tr("slotSaved").replace("{n}", String(slotIdx + 1)));
      return;
    }
    this.activeSlotIdx = slotIdx;
    this.cb.onActivateSlot(this.cloneSlot(slot));
    this.render();
  }

  pinPath(path: string): void {
    const page = this.pages[this.activePageIdx];
    if (!page) return;
    const slot: HotbarSlot = {
      kind: "prefab",
      prefab: makePrefab(path),
      label: shortLabel(path),
    };
    const emptyIdx = page.slots.findIndex((s) => s === null);
    const targetIdx = emptyIdx >= 0 ? emptyIdx : (this.activeSlotIdx >= 0 ? this.activeSlotIdx : SLOTS_PER_PAGE - 1);
    page.slots[targetIdx] = slot;
    this.activeSlotIdx = targetIdx;
    this.savePages();
    this.render();
    toast(tr("slotSaved").replace("{n}", String(targetIdx + 1)));
  }

  storeCurrentBrush(): void {
    const page = this.pages[this.activePageIdx];
    if (!page) return;
    const captured = this.cloneSlot(this.cb.captureCurrent());
    const emptyIdx = page.slots.findIndex((s) => s === null);
    const targetIdx = emptyIdx >= 0 ? emptyIdx : (this.activeSlotIdx >= 0 ? this.activeSlotIdx : 0);
    page.slots[targetIdx] = captured;
    this.activeSlotIdx = targetIdx;
    this.savePages();
    this.render();
    toast(tr("slotSaved").replace("{n}", String(targetIdx + 1)));
  }

  pageList(): { name: string; active: boolean; builtin: boolean }[] {
    return this.pages.map((page, i) => ({ name: page.name, active: i === this.activePageIdx, builtin: !!page.builtin }));
  }

  showPage(index: number): void {
    this.activePageIdx = index;
    this.activeSlotIdx = -1;
    this.render();
  }

  removePage(index: number): void {
    if (this.pages.length <= 1) return;
    this.pages.splice(index, 1);
    this.activePageIdx = Math.max(0, Math.min(this.activePageIdx, this.pages.length - 1));
    this.savePages();
    this.render();
  }

  addCustomPage(): void {
    const num = this.pages.length + 1;
    const page: HotbarPage = {
      id: `custom-${Date.now()}`,
      name: `${tr("customPage")} ${num}`,
      builtin: false,
      slots: new Array(SLOTS_PER_PAGE).fill(null),
    };
    this.pages.push(page);
    this.activePageIdx = this.pages.length - 1;
    this.activeSlotIdx = -1;
    this.savePages();
    this.render();
  }

  private cloneSlot(slot: HotbarSlot): HotbarSlot {
    if (slot.kind === "prefab") {
      return { kind: "prefab", prefab: clonePrefab(slot.prefab), label: slot.label };
    }
    return { kind: "stamp", stack: cloneStack(slot.stack) ?? [], label: slot.label };
  }

  private render(): void {
    this.pageTabsEl.replaceChildren(
      ...this.pages.map((p, idx) => {
        const b = el("button", "wb-hb-tab" + (idx === this.activePageIdx ? " is-active" : ""), p.name);
        b.type = "button";
        b.onclick = () => this.showPage(idx);
        if (!p.builtin) {
          b.oncontextmenu = (e) => {
            e.preventDefault();
            this.removePage(idx);
          };
          b.title = tr("rightClickRemovePage");
        }
        return b;
      }),
    );

    const page = this.pages[this.activePageIdx];
    const index = this.cb.getIndex();
    const frag = document.createDocumentFragment();

    for (let i = 0; i < SLOTS_PER_PAGE; i++) {
      const slot = page?.slots[i] ?? null;
      const btn = el(
        "button",
        "wb-hb-slot" + (i === this.activeSlotIdx ? " is-active" : "") + (!slot ? " is-empty" : ""),
      );
      btn.type = "button";
      btn.dataset.slot = String(i);
      btn.draggable = !!slot;

      const keyCap = el("span", "wb-hb-key mono", String(i + 1));

      if (slot) {
        const canvas = el("canvas", "wb-hb-thumb");
        canvas.width = 28;
        canvas.height = 28;
        canvas.dataset.hbSlot = String(i);
        this.paintSlotThumb(canvas, slot, index);

        const label = el("span", "wb-hb-label", slot.label);
        let dirBadge: HTMLElement | null = null;
        if (slot.kind === "prefab") {
          const d = parseNumericVar(slot.prefab, "dir");
          if (d && DIR_GLYPH[d]) {
            dirBadge = el("span", "wb-hb-dir", DIR_GLYPH[d]);
          }
          btn.title = `${slot.prefab.path} (${tr("rightClickClear")})`;
        } else {
          dirBadge = el("span", "wb-hb-dir", "⧉");
          btn.title = `${slot.label} · ${slot.stack.length} atoms (${tr("rightClickClear")})`;
        }
        btn.append(keyCap);
        if (dirBadge) btn.append(dirBadge);
        btn.append(canvas, label);
      } else {
        btn.title = tr("emptySlotTip");
        btn.append(keyCap, el("span", "wb-hb-plus", "+"));
      }

      btn.onclick = () => this.selectSlot(i);
      btn.oncontextmenu = (e) => {
        e.preventDefault();
        if (page && page.slots[i]) {
          page.slots[i] = null;
          if (this.activeSlotIdx === i) this.activeSlotIdx = -1;
          this.savePages();
          this.render();
        }
      };

      if (slot) {
        btn.ondragstart = (e) => {
          this.draggingSlotIdx = i;
          btn.classList.add("is-dragging");
          if (e.dataTransfer) {
            e.dataTransfer.effectAllowed = "copyMove";
            e.dataTransfer.setData("application/x-dmrun-hotbar-slot", String(i));
            if (slot.kind === "prefab") {
              e.dataTransfer.setData("application/x-dmrun-prefab", JSON.stringify({ path: slot.prefab.path }));
              e.dataTransfer.setData("text/plain", slot.prefab.path);
            }
          }
        };
        btn.ondragend = () => {
          this.draggingSlotIdx = null;
          btn.classList.remove("is-dragging");
          for (const node of this.slotsEl.querySelectorAll(".is-drop")) {
            node.classList.remove("is-drop");
          }
        };
      }

      // Drag-and-drop: reorder hotbar slots or drop prefab from TypeTreePanel
      btn.ondragover = (e) => {
        e.preventDefault();
        if (e.dataTransfer) {
          const isReorder =
            this.draggingSlotIdx !== null ||
            Array.from(e.dataTransfer.types ?? []).includes("application/x-dmrun-hotbar-slot");
          e.dataTransfer.dropEffect = isReorder ? "move" : "copy";
        }
        if (this.draggingSlotIdx !== i) {
          btn.classList.add("is-drop");
        }
      };
      btn.ondragleave = () => btn.classList.remove("is-drop");
      btn.ondrop = (e) => {
        e.preventDefault();
        btn.classList.remove("is-drop");
        if (!page) return;
        const rawSlot = e.dataTransfer?.getData("application/x-dmrun-hotbar-slot");
        const hasSlotReorder = (rawSlot !== undefined && rawSlot !== "") || this.draggingSlotIdx !== null;
        if (hasSlotReorder) {
          const srcIdx = rawSlot !== undefined && rawSlot !== "" ? Number(rawSlot) : this.draggingSlotIdx!;
          this.draggingSlotIdx = null;
          if (Number.isInteger(srcIdx) && srcIdx >= 0 && srcIdx < SLOTS_PER_PAGE && srcIdx !== i) {
            const tmp = page.slots[srcIdx];
            page.slots[srcIdx] = page.slots[i];
            page.slots[i] = tmp;
            if (this.activeSlotIdx === srcIdx) {
              this.activeSlotIdx = i;
            } else if (this.activeSlotIdx === i) {
              this.activeSlotIdx = srcIdx;
            }
            this.savePages();
            this.render();
          }
          return;
        }
        const raw = e.dataTransfer?.getData("application/x-dmrun-prefab");
        if (!raw) return;
        try {
          const data = JSON.parse(raw) as { path?: string };
          if (data.path && data.path.startsWith("/")) {
            page.slots[i] = {
              kind: "prefab",
              prefab: makePrefab(data.path),
              label: shortLabel(data.path),
            };
            this.activeSlotIdx = i;
            this.savePages();
            this.render();
          }
        } catch {
          // Ignore malformed drop
        }
      };

      frag.append(btn);
    }

    this.slotsEl.replaceChildren(frag);
  }

  private paintSlotThumb(
    canvas: HTMLCanvasElement,
    slot: HotbarSlot,
    index: ProjectIndexV2 | undefined,
  ): void {
    const primary = slot.kind === "prefab"
      ? slot.prefab
      : (slot.stack.find((p) => p.kind === "obj" || p.kind === "mob") ??
        slot.stack.find((p) => p.kind === "turf") ??
        slot.stack[0]);
    if (!primary) return;
    const visual = this.atlas.resolveVisual(primary);
    const sprite = visual ? this.atlas.getSprite(visual) : this.atlas.getTypeThumbnail(primary.path);
    if (this.look) this.look.thumb(canvas, sprite);
    else drawThumbCanvas(canvas, sprite, primary.path, index?.types[primary.path]);
  }

  private refreshThumbs(): void {
    const page = this.pages[this.activePageIdx];
    if (!page) return;
    const index = this.cb.getIndex();
    const canvases = this.slotsEl.querySelectorAll<HTMLCanvasElement>("canvas[data-hb-slot]");
    for (const c of canvases) {
      const idx = Number(c.dataset.hbSlot);
      const slot = page.slots[idx];
      if (slot) this.paintSlotThumb(c, slot, index);
    }
  }
}
