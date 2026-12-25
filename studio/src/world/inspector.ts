import { api, el, input, mono, muted, toast } from "../tools-host";
import type { AtlasManager } from "./atlas";
import { areaHueColor, isPrefabLocked, isPrefabVisible } from "./layers";
import { makePrefab, type MapDocument } from "./map-doc";
import type {
  LayerFilterState,
  PrefabDto,
  ProjectIndexV2,
  TypeMeta,
  TypeVarMeta,
  TypeVarsResponse,
} from "./project-types";
import { drawThumbCanvas } from "./tree";
import { tr } from "./copy";

const COMPASS_GRID: (readonly [number, string, string] | null)[] = [
  [9, "↖", "NW (9)"],
  [1, "↑", "N (1)"],
  [5, "↗", "NE (5)"],
  [8, "←", "W (8)"],
  null,
  [4, "→", "E (4)"],
  [10, "↙", "SW (10)"],
  [2, "↓", "S (2)"],
  [6, "↘", "SE (6)"],
];

function stripQuotes(raw: string): string {
  const s = raw.trim();
  if (s.length >= 2 && s.startsWith('"') && s.endsWith('"')) {
    return s.slice(1, -1);
  }
  return s;
}

function quoteDmString(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed === "null") return "null";
  if (trimmed.startsWith('"') && trimmed.endsWith('"')) return trimmed;
  return `"${trimmed.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}

export function parseHexColor(raw: string | undefined): string {
  if (!raw) return "#ffffff";
  const clean = stripQuotes(raw).trim();
  if (/^#[0-9a-fA-F]{6}$/.test(clean)) return clean.toLowerCase();
  if (/^#[0-9a-fA-F]{3}$/.test(clean)) {
    return (
      "#" +
      clean[1] + clean[1] +
      clean[2] + clean[2] +
      clean[3] + clean[3]
    ).toLowerCase();
  }
  if (/^#[0-9a-fA-F]{8}$/.test(clean)) return clean.slice(0, 7).toLowerCase();
  return "#ffffff";
}

export function synthesizeFallbackVars(path: string, meta?: TypeMeta): TypeVarMeta[] {
  const base: TypeVarMeta[] = [
    { name: "name", default: meta?.name ? quoteDmString(meta.name) : '""', declared_on: "/atom", val_type: "text" },
    { name: "desc", default: meta?.desc ? quoteDmString(meta.desc) : "null", declared_on: "/atom", val_type: "text" },
    { name: "icon", default: meta?.icon ? `'${meta.icon}'` : "null", declared_on: "/atom", val_type: "resource" },
    { name: "icon_state", default: meta?.icon_state ? quoteDmString(meta.icon_state) : '""', declared_on: "/atom", val_type: "text" },
    { name: "dir", default: String(meta?.dir ?? 2), declared_on: "/atom", val_type: "dir" },
    { name: "color", default: meta?.color ? quoteDmString(meta.color) : "null", declared_on: "/atom", val_type: "color" },
    { name: "alpha", default: String(meta?.alpha ?? 255), declared_on: "/atom", val_type: "number" },
    { name: "layer", default: String(meta?.layer ?? 2), declared_on: "/atom", val_type: "number" },
    { name: "plane", default: String(meta?.plane ?? 0), declared_on: "/atom", val_type: "number" },
    { name: "pixel_x", default: String(meta?.pixel_x ?? 0), declared_on: "/atom", val_type: "number" },
    { name: "pixel_y", default: String(meta?.pixel_y ?? 0), declared_on: "/atom", val_type: "number" },
    { name: "density", default: meta?.density ? "1" : "0", declared_on: "/atom", val_type: "bool" },
    { name: "opacity", default: meta?.opacity ? "1" : "0", declared_on: "/atom", val_type: "bool" },
    { name: "invisibility", default: String(meta?.invisibility ?? 0), declared_on: "/atom", val_type: "number" },
  ];
  if (path.includes("atmospherics") || meta?.piping_layer != null) {
    base.push({
      name: "piping_layer",
      default: String(meta?.piping_layer ?? 2),
      declared_on: "/obj/machinery/atmospherics",
      val_type: "number",
    });
  }
  return base;
}

export interface InspectorCallbacks {
  getDoc: () => MapDocument;
  getFilter: () => LayerFilterState;
  getIndex: () => ProjectIndexV2 | undefined;
  getActiveBrush: () => PrefabDto;
  onMutated: () => void;
  onPickPrefab: (prefab: PrefabDto) => void;
  onCopyTileStamp: (x: number, y: number) => void;
}

export class TileInspectorPanel {
  readonly root: HTMLElement;
  protected headerEl: HTMLElement;
  protected stackSection: HTMLElement;
  protected varSection: HTMLElement;

  protected tile: { x: number; y: number } | null = null;
  protected selectedStackIdx = 0;
  protected varFilter = "";

  protected typeVarsCache = new Map<string, TypeVarMeta[]>();
  private inflightVars = new Map<string, Promise<TypeVarMeta[]>>();
  private unwatchAtlas: () => void;
  protected thumbRaf = 0;
  protected datalistSeq = 0;

  constructor(
    protected atlas: AtlasManager,
    protected cb: InspectorCallbacks,
    protected signal: AbortSignal,
  ) {
    this.headerEl = el("div", "wb-insp-head");
    this.stackSection = el("div", "wb-insp-stack");
    this.varSection = el("div", "wb-insp-vars");
    this.root = el("div", "wb-insp-panel", this.headerEl, this.stackSection, this.varSection);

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

  clearTypeVarsCache(): void {
    this.typeVarsCache.clear();
    this.inflightVars.clear();
  }

  setTile(pos: { x: number; y: number } | null): void {
    const changed = !this.tile || !pos || this.tile.x !== pos.x || this.tile.y !== pos.y;
    this.tile = pos ? { x: pos.x, y: pos.y } : null;
    if (changed) {
      this.selectedStackIdx = 0;
    }
    this.render();
  }

  refresh(): void {
    this.render();
  }

  protected async ensureTypeVars(path: string): Promise<TypeVarMeta[]> {
    const cached = this.typeVarsCache.get(path);
    if (cached) return cached;
    const inflight = this.inflightVars.get(path);
    if (inflight) return inflight;

    const index = this.cb.getIndex();
    const meta = index?.types[path];

    const promise = (async (): Promise<TypeVarMeta[]> => {
      if (!api.demo) {
        try {
          const resp = await api.request<TypeVarsResponse | { types?: Record<string, TypeVarsResponse>; vars?: TypeVarMeta[] }>(
            "atelier/project/types-vars",
            {
              method: "POST",
              body: { paths: [path], ...(index?.dme ? { dme: index.dme } : {}) },
              signal: this.signal,
            },
          );
          let vars: TypeVarMeta[] | undefined;
          if (resp && "vars" in resp && Array.isArray(resp.vars)) {
            vars = resp.vars;
          } else if (resp && "types" in resp && resp.types && resp.types[path]?.vars) {
            vars = resp.types[path].vars;
          }
          if (vars && vars.length > 0) {
            this.typeVarsCache.set(path, vars);
            return vars;
          }
        } catch {
          // Graceful fallback when workspace has no .dme or route is unavailable
        }
      }
      const fallback = synthesizeFallbackVars(path, meta);
      this.typeVarsCache.set(path, fallback);
      return fallback;
    })();

    this.inflightVars.set(path, promise);
    try {
      return await promise;
    } finally {
      this.inflightVars.delete(path);
    }
  }

  protected getDefaultsMap(path: string): Record<string, string> | undefined {
    const vars = this.typeVarsCache.get(path);
    if (!vars) return undefined;
    const map: Record<string, string> = {};
    for (const v of vars) map[v.name] = v.default;
    return map;
  }

  protected render(): void {
    const doc = this.cb.getDoc();
    if (!this.tile || !doc.contains(this.tile.x, this.tile.y)) {
      this.headerEl.replaceChildren(
        el("div", "wb-insp-title", el("strong", "", tr("tileInspector"))),
        muted(tr("selectTileHint")),
      );
      this.stackSection.replaceChildren();
      this.varSection.replaceChildren();
      return;
    }

    const { x, y } = this.tile;
    const stack = doc.getStack(x, y);
    const areaPrefab = stack?.find((p) => p.kind === "area");
    const isModified = doc.diffTiles.has(doc.tileIndex(x, y));

    const areaBadge = areaPrefab
      ? el("span", "wb-area-badge mono", areaPrefab.path.split("/").slice(-2).join("/"))
      : null;
    if (areaBadge && areaPrefab) {
      areaBadge.title = areaPrefab.path;
      areaBadge.style.borderColor = areaHueColor(areaPrefab.path, 0.8);
      areaBadge.style.background = areaHueColor(areaPrefab.path, 0.2);
    }

    const stampBtn = el("button", "wb-mini-btn", tr("stamp"));
    stampBtn.type = "button";
    stampBtn.title = tr("stamp") + " (Shift+Alt+Click)";
    stampBtn.onclick = () => this.cb.onCopyTileStamp(x, y);

    const sanitizeTileBtn = el("button", "wb-mini-btn", tr("sanitizeTile"));
    sanitizeTileBtn.type = "button";
    sanitizeTileBtn.title = tr("sanitizeTileTip");
    sanitizeTileBtn.onclick = async () => {
      if (!stack) return;
      await Promise.all(stack.map((p) => this.ensureTypeVars(p.path)));
      const removed = doc.sanitizeTile(x, y, (p) => this.getDefaultsMap(p));
      if (removed > 0) {
        this.cb.onMutated();
        toast(tr("sanitizedCount").replace("{n}", String(removed)));
      } else {
        toast(tr("sanitizeNone"));
      }
    };

    this.headerEl.replaceChildren(
      el(
        "div",
        "wb-insp-head-top",
        el("strong", "", tr("tileInspector")),
        mono(`(${x}, ${y}, Z${doc.z})`),
        isModified ? el("span", "wb-dirty-pill", tr("editedBadge")) : null,
      ),
      el("div", "wb-insp-head-meta", areaBadge, stampBtn, sanitizeTileBtn),
    );

    if (!stack || stack.length === 0) {
      this.stackSection.replaceChildren(muted(tr("hole")));
      this.varSection.replaceChildren();
      return;
    }

    if (this.selectedStackIdx >= stack.length) {
      this.selectedStackIdx = Math.max(0, stack.length - 1);
    }

    this.renderStackList(x, y, stack);
    this.renderVarEditor(x, y, stack, this.selectedStackIdx);
  }

  private renderStackList(x: number, y: number, stack: readonly PrefabDto[]): void {
    const doc = this.cb.getDoc();
    const filter = this.cb.getFilter();
    const index = this.cb.getIndex();

    const addBrushBtn = el("button", "wb-mini-btn primary-ghost", "+ " + tr("addAtom"));
    addBrushBtn.type = "button";
    addBrushBtn.title = tr("addAtomTip");
    addBrushBtn.onclick = () => {
      const brush = this.cb.getActiveBrush();
      if (doc.addStackItem(x, y, brush)) {
        const nextStack = doc.getStack(x, y);
        if (nextStack) {
          const found = nextStack.findIndex((p) => p.path === brush.path);
          if (found >= 0) this.selectedStackIdx = found;
        }
        this.cb.onMutated();
      }
    };

    const customAddInput = input("", "text");
    customAddInput.className = "wb-insp-add-input mono";
    customAddInput.placeholder = "/obj/...";
    customAddInput.spellcheck = false;
    customAddInput.onkeydown = (e) => {
      if (e.key === "Enter") {
        const val = customAddInput.value.trim();
        if (val.startsWith("/")) {
          if (doc.addStackItem(x, y, makePrefab(val))) {
            customAddInput.value = "";
            this.cb.onMutated();
          }
        }
      }
    };

    const listEl = el("div", "wb-stack-list");

    // Display top-to-bottom visually: objs/mobs (reverse stack order) then turf then area
    const orderedIndices: number[] = [];
    for (let i = stack.length - 1; i >= 0; i--) {
      if (stack[i].kind !== "turf" && stack[i].kind !== "area") orderedIndices.push(i);
    }
    for (let i = 0; i < stack.length; i++) {
      if (stack[i].kind === "turf") orderedIndices.push(i);
    }
    for (let i = 0; i < stack.length; i++) {
      if (stack[i].kind === "area") orderedIndices.push(i);
    }

    for (const idx of orderedIndices) {
      const p = stack[idx];
      const meta = index?.types[p.path];
      const vis = isPrefabVisible(p, filter, meta);
      const locked = isPrefabLocked(p, filter, meta);
      const isSelected = idx === this.selectedStackIdx;

      const row = el(
        "div",
        "wb-stack-item" + (isSelected ? " is-selected" : "") + (!vis ? " is-hidden" : ""),
      );
      row.dataset.kind = p.kind;

      const thumb = el("canvas", "wb-stack-thumb");
      thumb.width = 24;
      thumb.height = 24;
      thumb.dataset.stackIdx = String(idx);
      const visual = this.atlas.resolveVisual(p);
      const sprite = visual ? this.atlas.getSprite(visual) : this.atlas.getTypeThumbnail(p.path);
      drawThumbCanvas(thumb, sprite, p.path, meta);

      const seg = p.path.slice(p.path.lastIndexOf("/") + 1) || p.path;
      const varCount = p.vars.length;
      const info = el(
        "div",
        "wb-stack-info",
        el(
          "div",
          "wb-stack-name",
          el("span", "wb-kind-tag", p.kind.slice(0, 1).toUpperCase()),
          el("span", "", meta?.name || seg),
          varCount > 0 ? el("span", "wb-var-count mono", `${varCount}v`) : null,
          !vis ? el("span", "wb-vis-tag", tr("hiddenTag")) : null,
          locked ? el("span", "wb-vis-tag", "🔒") : null,
        ),
        el("div", "wb-stack-path mono", p.path),
      );
      info.title = p.path;

      const actions = el("div", "wb-stack-acts");

      const pickBtn = el("button", "wb-icon-mini", "◎");
      pickBtn.type = "button";
      pickBtn.title = tr("pickAsBrush");
      pickBtn.onclick = (e) => {
        e.stopPropagation();
        this.cb.onPickPrefab(p);
      };

      const upBtn = el("button", "wb-icon-mini", "↑");
      upBtn.type = "button";
      upBtn.title = tr("moveUp");
      upBtn.disabled = idx >= stack.length - 1 || p.kind === "turf" || p.kind === "area";
      upBtn.onclick = (e) => {
        e.stopPropagation();
        if (doc.reorderStack(x, y, idx, idx + 1)) {
          this.selectedStackIdx = idx + 1;
          this.cb.onMutated();
        }
      };

      const downBtn = el("button", "wb-icon-mini", "↓");
      downBtn.type = "button";
      downBtn.title = tr("moveDown");
      downBtn.disabled = idx <= 0 || p.kind === "turf" || p.kind === "area";
      downBtn.onclick = (e) => {
        e.stopPropagation();
        if (doc.reorderStack(x, y, idx, idx - 1)) {
          this.selectedStackIdx = idx - 1;
          this.cb.onMutated();
        }
      };

      const dupBtn = el("button", "wb-icon-mini", "⧉");
      dupBtn.type = "button";
      dupBtn.title = tr("duplicateAtom");
      dupBtn.disabled = p.kind === "turf" || p.kind === "area";
      dupBtn.onclick = (e) => {
        e.stopPropagation();
        if (doc.duplicateStackItem(x, y, idx)) {
          this.selectedStackIdx = idx + 1;
          this.cb.onMutated();
        }
      };

      const delBtn = el("button", "wb-icon-mini danger", "×");
      delBtn.type = "button";
      delBtn.title = tr("remove");
      delBtn.disabled =
        (p.kind === "turf" && stack.filter((s) => s.kind === "turf").length <= 1) ||
        (p.kind === "area" && stack.filter((s) => s.kind === "area").length <= 1);
      delBtn.onclick = (e) => {
        e.stopPropagation();
        if (doc.deleteStackItem(x, y, idx)) {
          this.selectedStackIdx = Math.max(0, Math.min(this.selectedStackIdx, stack.length - 2));
          this.cb.onMutated();
        }
      };

      actions.append(pickBtn, upBtn, downBtn, dupBtn, delBtn);
      row.append(thumb, info, actions);
      row.onclick = () => {
        this.selectedStackIdx = idx;
        this.render();
      };
      listEl.append(row);
    }

    this.stackSection.replaceChildren(
      el("div", "wb-section-bar", el("h3", "", `${tr("tileStack")} (${stack.length})`), addBrushBtn),
      listEl,
      el("div", "wb-insp-quick-add", customAddInput),
    );
  }

  private renderVarEditor(x: number, y: number, stack: readonly PrefabDto[], stackIdx: number): void {
    const doc = this.cb.getDoc();
    const prefab = stack[stackIdx];
    if (!prefab) {
      this.varSection.replaceChildren();
      return;
    }

    const index = this.cb.getIndex();
    const meta = index?.types[prefab.path];
    const cachedVars = this.typeVarsCache.get(prefab.path);

    if (!cachedVars) {
      // Trigger async load and re-render when ready
      const targetPath = prefab.path;
      void this.ensureTypeVars(targetPath).then(() => {
        if (this.signal.aborted) return;
        const curStack = this.tile ? doc.getStack(this.tile.x, this.tile.y) : null;
        if (curStack?.[this.selectedStackIdx]?.path === targetPath) {
          this.renderVarEditor(this.tile!.x, this.tile!.y, curStack, this.selectedStackIdx);
        }
      });
    }

    const schemaVars = cachedVars ?? synthesizeFallbackVars(prefab.path, meta);
    const schemaMap = new Map<string, TypeVarMeta>();
    for (const v of schemaVars) schemaMap.set(v.name, v);

    const overrides = new Map<string, string>();
    for (const v of prefab.vars) overrides.set(v.key, v.value);

    const filterInput = input(this.varFilter, "search");
    filterInput.className = "wb-var-filter";
    filterInput.placeholder = tr("filterVars");
    filterInput.oninput = () => {
      this.varFilter = filterInput.value;
      renderRows();
    };

    const sanitizeBtn = el("button", "wb-mini-btn", tr("sanitizePrefab"));
    sanitizeBtn.type = "button";
    sanitizeBtn.disabled = prefab.vars.length === 0;
    sanitizeBtn.onclick = () => {
      const defs: Record<string, string> = {};
      for (const v of schemaVars) defs[v.name] = v.default;
      const removed = doc.sanitizePrefab(x, y, stackIdx, defs);
      if (removed > 0) {
        this.cb.onMutated();
        toast(tr("sanitizedCount").replace("{n}", String(removed)));
      } else {
        toast(tr("sanitizeNone"));
      }
    };

    const rowsHost = el("div", "wb-var-rows");

    const mutate = (key: string, val: string | null) => {
      if (doc.mutateVar(x, y, stackIdx, key, val)) {
        this.cb.onMutated();
      }
    };

    // Resolve icon path for icon_state datalist
    const rawIconVar = overrides.get("icon");
    const effectiveIcon = rawIconVar
      ? rawIconVar.trim().replace(/^['"]|['"]$/g, "")
      : (meta?.icon ?? undefined);
    const sheetStates = effectiveIcon ? this.atlas.getSheetStates(effectiveIcon) : undefined;

    const buildVarRow = (
      name: string,
      overrideVal: string | undefined,
      schema: TypeVarMeta | undefined,
    ): HTMLElement => {
      const isEdited = overrideVal !== undefined;
      const effectiveVal = overrideVal ?? schema?.default ?? "";
      const row = el("div", "wb-var-row" + (isEdited ? " is-edited" : ""));

      const resetBtn = el("button", "wb-var-reset", "↺");
      resetBtn.type = "button";
      resetBtn.title = tr("resetDefault");
      resetBtn.hidden = !isEdited;
      resetBtn.onclick = () => mutate(name, null);

      const head = el(
        "div",
        "wb-var-head",
        el("span", "wb-var-name mono", name),
        schema ? el("span", "wb-var-def mono", `= ${schema.default}`) : null,
        resetBtn,
      );
      if (schema?.declared_on) {
        head.title = `${name} (${schema.val_type}) · ${schema.declared_on}`;
      }

      const ctrlWrap = el("div", "wb-var-ctrl");

      if (name === "dir" || schema?.val_type === "dir") {
        const curDir = Number(effectiveVal.trim());
        const compass = el("div", "wb-compass");
        for (const cell of COMPASS_GRID) {
          if (!cell) {
            compass.append(el("span", "wb-compass-mid mono", Number.isFinite(curDir) ? String(curDir) : "·"));
            continue;
          }
          const [dVal, sym, tip] = cell;
          const b = el("button", "wb-compass-btn" + (curDir === dVal ? " is-active" : ""), sym);
          b.type = "button";
          b.title = tip;
          b.onclick = () => mutate(name, String(dVal));
          compass.append(b);
        }
        ctrlWrap.append(compass);
      } else if (name === "color" || schema?.val_type === "color") {
        const picker = input(parseHexColor(effectiveVal), "color");
        picker.className = "wb-color-swatch";
        const text = input(effectiveVal, "text");
        text.className = "mono";
        picker.oninput = () => {
          text.value = `"${picker.value}"`;
        };
        picker.onchange = () => mutate(name, `"${picker.value}"`);
        text.onchange = () => {
          const val = text.value.trim();
          mutate(name, val === "" ? null : val);
        };
        ctrlWrap.append(el("div", "wb-color-row", picker, text));
      } else if (name === "piping_layer") {
        const curLayer = Number(effectiveVal.trim());
        const pills = el("div", "wb-pipe-pills");
        for (const l of [1, 2, 3, 4, 5]) {
          const b = el("button", "wb-pipe-pill" + (curLayer === l ? " is-active" : ""), `L${l}`);
          b.type = "button";
          b.onclick = () => mutate(name, String(l));
          pills.append(b);
        }
        ctrlWrap.append(pills);
      } else if (name === "alpha") {
        const curAlpha = Math.max(0, Math.min(255, Number(effectiveVal.trim()) || 255));
        const slider = input(String(curAlpha), "range");
        slider.min = "0";
        slider.max = "255";
        const num = input(String(curAlpha), "number");
        num.min = "0";
        num.max = "255";
        num.className = "mono wb-alpha-num";
        slider.oninput = () => {
          num.value = slider.value;
        };
        slider.onchange = () => mutate(name, slider.value);
        num.onchange = () => {
          const clamped = Math.max(0, Math.min(255, Math.round(Number(num.value) || 0)));
          mutate(name, String(clamped));
        };
        ctrlWrap.append(el("div", "wb-alpha-row", slider, num));
      } else if (name === "icon_state") {
        const dlId = `wb-icon-states-${++this.datalistSeq}`;
        const text = input(stripQuotes(effectiveVal), "text");
        text.className = "mono";
        text.spellcheck = false;
        if (sheetStates && sheetStates.length > 0) {
          const dl = el("datalist");
          dl.id = dlId;
          for (const st of sheetStates.slice(0, 300)) {
            dl.append(new Option(st, st));
          }
          text.setAttribute("list", dlId);
          ctrlWrap.append(dl);
        }
        text.onchange = () => {
          const raw = text.value.trim();
          if (!raw) mutate(name, '""');
          else mutate(name, quoteDmString(raw));
        };
        ctrlWrap.append(text);
      } else if (schema?.val_type === "bool") {
        const cur = effectiveVal.trim() === "1" || effectiveVal.trim().toLowerCase() === "true";
        const b0 = el("button", "wb-pipe-pill" + (!cur ? " is-active" : ""), "0 (FALSE)");
        const b1 = el("button", "wb-pipe-pill" + (cur ? " is-active" : ""), "1 (TRUE)");
        b0.type = b1.type = "button";
        b0.onclick = () => mutate(name, "0");
        b1.onclick = () => mutate(name, "1");
        ctrlWrap.append(el("div", "wb-pipe-pills", b0, b1));
      } else {
        const text = input(effectiveVal, "text");
        text.className = "mono";
        text.spellcheck = false;
        text.onchange = () => {
          const raw = text.value.trim();
          mutate(name, raw === "" ? null : raw);
        };
        ctrlWrap.append(text);
      }

      row.append(head, ctrlWrap);
      return row;
    };

    const renderRows = () => {
      const q = this.varFilter.trim().toLowerCase();
      const frag = document.createDocumentFragment();

      // 1. Overridden / edited vars first
      const editedKeys = Array.from(overrides.keys());
      const matchedEdited = editedKeys.filter((k) => !q || k.toLowerCase().includes(q));
      if (matchedEdited.length > 0) {
        frag.append(el("div", "wb-var-group-title", `${tr("editedVars")} (${matchedEdited.length})`));
        for (const k of matchedEdited) {
          frag.append(buildVarRow(k, overrides.get(k), schemaMap.get(k)));
        }
      }

      // 2. Remaining declared/inherited vars from .dme
      const inherited = schemaVars.filter(
        (v) => !overrides.has(v.name) && (!q || v.name.toLowerCase().includes(q) || v.default.toLowerCase().includes(q)),
      );
      if (inherited.length > 0) {
        frag.append(el("div", "wb-var-group-title", `${tr("inheritedVars")} (${inherited.length})`));
        // Render up to 120 rows so DOM stays snappy even on /mob/living with 600 vars
        const visible = inherited.slice(0, 120);
        for (const v of visible) {
          frag.append(buildVarRow(v.name, undefined, v));
        }
        if (inherited.length > visible.length) {
          frag.append(muted(tr("moreVarsHint").replace("{n}", String(inherited.length - visible.length))));
        }
      }

      if (!matchedEdited.length && !inherited.length) {
        frag.append(muted(tr("noMatchingVars")));
      }

      rowsHost.replaceChildren(frag);
    };

    renderRows();

    // Custom "+ Add Var" row
    const keyInput = input("", "text");
    keyInput.placeholder = tr("varKey");
    keyInput.className = "mono";
    keyInput.spellcheck = false;

    const valInput = input("", "text");
    valInput.placeholder = tr("varValue");
    valInput.className = "mono";
    valInput.spellcheck = false;

    const addVarBtn = el("button", "wb-mini-btn", "+");
    addVarBtn.type = "button";
    addVarBtn.title = tr("addCustomVar");
    const submitCustomVar = () => {
      const k = keyInput.value.trim();
      const v = valInput.value.trim();
      if (!/^[A-Za-z_]\w*$/.test(k)) {
        toast(tr("invalidVarName"), true);
        return;
      }
      mutate(k, v || "null");
      keyInput.value = "";
      valInput.value = "";
    };
    addVarBtn.onclick = submitCustomVar;
    valInput.onkeydown = (e) => {
      if (e.key === "Enter") submitCustomVar();
    };

    const pathBadge = el("div", "wb-var-target mono", prefab.path);
    pathBadge.title = prefab.path;

    this.varSection.replaceChildren(
      el("div", "wb-section-bar", el("h3", "", tr("varEditor")), sanitizeBtn),
      pathBadge,
      filterInput,
      rowsHost,
      el("div", "wb-var-add-row", keyInput, valInput, addVarBtn),
    );
  }

  protected refreshThumbs(): void {
    if (!this.tile) return;
    const doc = this.cb.getDoc();
    const stack = doc.getStack(this.tile.x, this.tile.y);
    if (!stack) return;
    const index = this.cb.getIndex();
    const canvases = this.stackSection.querySelectorAll<HTMLCanvasElement>("canvas[data-stack-idx]");
    for (const c of canvases) {
      const idx = Number(c.dataset.stackIdx);
      const p = stack[idx];
      if (!p) continue;
      const visual = this.atlas.resolveVisual(p);
      const sprite = visual ? this.atlas.getSprite(visual) : this.atlas.getTypeThumbnail(p.path);
      drawThumbCanvas(c, sprite, p.path, index?.types[p.path]);
    }
  }
}
