import { el, input } from "../tools-host";
import type { AtlasManager, SpriteEntry } from "./atlas";
import { areaHueColor } from "./layers";
import { inferAtomKind } from "./map-doc";
import type { AtomKind, ProjectIndexV2, TypeMeta } from "./project-types";
import { tr } from "./copy";

export type TreeCategory = "all" | "turf" | "obj" | "mob" | "area" | "favorites" | "recent";

interface TreeNode {
  path: string;
  segment: string;
  kind: AtomKind;
  parentPath: string | null;
  meta?: TypeMeta;
  children: TreeNode[];
  searchHaystack: string;
}

interface FlatRow {
  node: TreeNode;
  depth: number;
  hasChildren: boolean;
  expanded: boolean;
  flatMode: boolean;
}

const ROW_HEIGHT = 30;
const OVERSCAN = 8;
const FAVORITES_KEY = "dmrun.world2.favorites";
const RECENT_KEY = "dmrun.world2.recent";
const MAX_RECENT = 60;
const ROOTS: readonly string[] = ["/turf", "/obj", "/mob", "/area"];

export function drawThumbCanvas(
  canvas: HTMLCanvasElement,
  entry: SpriteEntry | undefined,
  path: string,
  meta?: TypeMeta,
): void {
  const size = canvas.width || 24;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.clearRect(0, 0, size, size);
  ctx.imageSmoothingEnabled = false;

  if (entry && entry.sw > 0 && entry.sh > 0) {
    const scale = Math.min(size / entry.sw, size / entry.sh);
    const dw = Math.max(1, Math.round(entry.sw * scale));
    const dh = Math.max(1, Math.round(entry.sh * scale));
    const dx = Math.floor((size - dw) / 2);
    const dy = Math.floor((size - dh) / 2);
    try {
      ctx.drawImage(entry.source, entry.sx, entry.sy, entry.sw, entry.sh, dx, dy, dw, dh);
      return;
    } catch {
      // Fallback swatch if source image isn't ready yet
    }
  }

  // Crisp semantic fallback tile swatch when sprite sheet hasn't loaded yet
  const kind = meta?.kind ?? inferAtomKind(path);
  const bg = kind === "area"
    ? areaHueColor(path, 0.55)
    : kind === "turf"
    ? path.includes("wall") || path.includes("closed")
      ? "#4a5c72"
      : path.includes("space")
      ? "#0b1424"
      : "#2f4a5c"
    : kind === "mob"
    ? "#7b4e8d"
    : path.includes("cable")
    ? "#d9822b"
    : path.includes("pipe") || path.includes("atmospherics")
    ? "#3694c9"
    : path.includes("door") || path.includes("airlock")
    ? "#4ca89b"
    : "#3d5e7a";

  ctx.fillStyle = bg;
  ctx.fillRect(2, 2, size - 4, size - 4);
  ctx.strokeStyle = "rgba(255,255,255,0.22)";
  ctx.lineWidth = 1;
  ctx.strokeRect(2.5, 2.5, size - 5, size - 5);

  const badge = kind === "turf" ? "T" : kind === "obj" ? "O" : kind === "mob" ? "M" : kind === "area" ? "A" : "?";
  ctx.fillStyle = "rgba(255,255,255,0.85)";
  ctx.font = `600 ${Math.max(9, Math.round(size * 0.45))}px ui-monospace, monospace`;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(badge, size / 2, size / 2 + 0.5);
}

function loadStringList(key: string): string[] {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function saveStringList(key: string, items: Iterable<string>): void {
  try {
    localStorage.setItem(key, JSON.stringify(Array.from(items)));
  } catch {
    // Ignore storage quota / private mode errors
  }
}

export interface TypeTreeLook {
  rowHeight: number;
  thumb: (canvas: HTMLCanvasElement, entry: SpriteEntry | undefined) => void;
  mark: (name: "open" | "closed" | "star" | "pin" | "favorites" | "recent") => Node;
  placeholder: (count: number) => string;
}

export interface TypeTreeCallbacks {
  onSelect: (path: string) => void;
  onPinToHotbar: (path: string) => void;
}

export class TypeTreePanel {
  readonly root: HTMLElement;
  private searchInput: HTMLInputElement;
  private countLabel: HTMLElement;
  private pillsRow: HTMLElement;
  private viewport: HTMLElement;
  private spacer: HTMLElement;
  private content: HTMLElement;

  private index?: ProjectIndexV2;
  private fallbackPaths = new Set<string>();
  private nodeMap = new Map<string, TreeNode>();
  private rootNodes: TreeNode[] = [];

  private expanded = new Set<string>(ROOTS);
  private favorites = new Set<string>(loadStringList(FAVORITES_KEY));
  private recent: string[] = loadStringList(RECENT_KEY);

  private category: TreeCategory = "all";
  private query = "";
  private activePath = "";
  private rows: FlatRow[] = [];

  private rowHeight: number;
  private below = new WeakMap<TreeNode, number>();
  private scrollRaf = 0;
  private thumbRaf = 0;
  private searchTimer = 0;
  private unwatchAtlas: () => void;

  constructor(
    private atlas: AtlasManager,
    private callbacks: TypeTreeCallbacks,
    signal: AbortSignal,
    private look?: TypeTreeLook,
  ) {
    this.rowHeight = look?.rowHeight ?? ROW_HEIGHT;
    this.searchInput = input("", "search");
    this.searchInput.className = "wb-tree-search";
    this.searchInput.placeholder = tr("treeSearchPlaceholder");
    this.searchInput.setAttribute("aria-label", tr("treeSearchPlaceholder"));
    this.searchInput.spellcheck = false;

    this.countLabel = el("span", "wb-tree-count mono", "0");
    this.pillsRow = el("div", "wb-tree-pills");
    this.buildPills();

    this.spacer = el("div", "wb-tree-spacer");
    this.content = el("div", "wb-tree-items");
    this.spacer.append(this.content);

    this.viewport = el("div", "wb-tree-viewport", this.spacer);
    this.viewport.setAttribute("role", "tree");

    const searchWrap = el("div", "wb-tree-search-wrap", this.searchInput, this.countLabel);
    this.root = el("div", "wb-tree-panel", searchWrap, this.pillsRow, this.viewport);

    this.searchInput.addEventListener("input", () => {
      clearTimeout(this.searchTimer);
      this.searchTimer = window.setTimeout(() => {
        this.query = this.searchInput.value.trim().toLowerCase();
        this.recomputeVisible();
        this.viewport.scrollTop = 0;
        this.renderVisible();
      }, 90);
    }, { signal });

    this.viewport.addEventListener("scroll", () => {
      if (!this.scrollRaf) {
        this.scrollRaf = requestAnimationFrame(() => {
          this.scrollRaf = 0;
          this.renderVisible();
        });
      }
    }, { passive: true, signal });

    const ro = new ResizeObserver(() => this.renderVisible());
    ro.observe(this.viewport);

    this.unwatchAtlas = this.atlas.watch(() => {
      if (!this.thumbRaf) {
        this.thumbRaf = requestAnimationFrame(() => {
          this.thumbRaf = 0;
          this.refreshVisibleThumbs();
        });
      }
    });

    signal.addEventListener("abort", () => {
      clearTimeout(this.searchTimer);
      cancelAnimationFrame(this.scrollRaf);
      cancelAnimationFrame(this.thumbRaf);
      ro.disconnect();
      this.unwatchAtlas();
    }, { once: true });
  }

  private buildPills(): void {
    const defs: [TreeCategory, string][] = [
      ["all", tr("catAll")],
      ["turf", "Turf"],
      ["obj", "Obj"],
      ["mob", "Mob"],
      ["area", "Area"],
      ["favorites", tr("catFavorites")],
      ["recent", tr("catRecent")],
    ];
    this.pillsRow.replaceChildren(
      ...defs.map(([cat, label]) => {
        const mark = this.look && (cat === "favorites" || cat === "recent") ? this.look.mark(cat) : label;
        const btn = el("button", "wb-pill", mark);
        if (mark !== label) btn.title = label;
        btn.type = "button";
        btn.dataset.cat = cat;
        btn.setAttribute("aria-pressed", String(this.category === cat));
        btn.onclick = () => {
          this.category = cat;
          for (const child of this.pillsRow.querySelectorAll("button")) {
            child.setAttribute("aria-pressed", String(child.dataset.cat === cat));
          }
          this.recomputeVisible();
          this.viewport.scrollTop = 0;
          this.renderVisible();
        };
        return btn;
      }),
    );
  }

  setData(index: ProjectIndexV2 | undefined, fallbackPaths: Iterable<string>): void {
    this.index = index;
    this.fallbackPaths = new Set(fallbackPaths);
    this.rebuildTree();
    this.refreshLocale();
    this.recomputeVisible();
    this.renderVisible();
  }

  refreshLocale(): void {
    if (!this.look) return;
    this.buildPills();
    this.searchInput.placeholder = this.look.placeholder(this.index?.type_count ?? this.nodeMap.size);
    this.searchInput.setAttribute("aria-label", this.searchInput.placeholder);
  }

  find(query: string, limit: number): { path: string; name?: string | null }[] {
    const tokens = query.toLowerCase().split(/\s+/).filter(Boolean);
    const last = tokens.at(-1) ?? "";
    return [...this.nodeMap.values()]
      .filter((node) => tokens.every((token) => node.searchHaystack.includes(token)))
      .map((node) => ({ node, rank: node.segment === last ? 0 : node.segment.startsWith(last) ? 1 : 2 }))
      .sort((a, b) => a.rank - b.rank || a.node.path.length - b.node.path.length)
      .slice(0, limit)
      .map(({ node }) => ({ path: node.path, name: node.meta?.name }));
  }

  recentPaths(): string[] {
    return this.recent.filter((path) => this.nodeMap.has(path));
  }

  isFavorite(path: string): boolean {
    return this.favorites.has(path);
  }

  toggleFavorite(path: string): void {
    if (this.favorites.has(path)) this.favorites.delete(path);
    else this.favorites.add(path);
    saveStringList(FAVORITES_KEY, this.favorites);
    if (this.category === "favorites") this.recomputeVisible();
    this.renderVisible();
  }

  setActivePath(path: string, recordRecent = false): void {
    this.activePath = path;
    if (recordRecent && path) {
      const idx = this.recent.indexOf(path);
      if (idx >= 0) this.recent.splice(idx, 1);
      this.recent.unshift(path);
      if (this.recent.length > MAX_RECENT) this.recent.length = MAX_RECENT;
      saveStringList(RECENT_KEY, this.recent);
      if (this.category === "recent") {
        this.recomputeVisible();
      }
    }
    this.renderVisible();
  }

  revealPath(path: string): void {
    this.activePath = path;
    const node = this.nodeMap.get(path);
    if (!node) return;
    // Expand all ancestors
    let cur = node.parentPath;
    while (cur) {
      this.expanded.add(cur);
      cur = this.nodeMap.get(cur)?.parentPath ?? null;
    }
    // If filtered out by search/category, switch to all + clear search so it can be revealed
    const findRowIdx = () => this.rows.findIndex((r) => r.node.path === path);
    let rowIdx = findRowIdx();
    if (rowIdx < 0) {
      this.query = "";
      this.searchInput.value = "";
      this.category = "all";
      for (const child of this.pillsRow.querySelectorAll("button")) {
        child.setAttribute("aria-pressed", String(child.dataset.cat === "all"));
      }
      this.recomputeVisible();
      rowIdx = findRowIdx();
    } else {
      this.recomputeVisible();
      rowIdx = findRowIdx();
    }
    if (rowIdx >= 0) {
      const targetTop = Math.max(0, rowIdx * this.rowHeight - this.viewport.clientHeight / 2 + this.rowHeight / 2);
      this.viewport.scrollTop = targetTop;
    }
    this.renderVisible();
  }

  private rebuildTree(): void {
    this.nodeMap.clear();
    const allPaths = new Set<string>(ROOTS);
    if (this.index?.types) {
      for (const p of Object.keys(this.index.types)) {
        if (p.startsWith("/")) allPaths.add(p);
      }
    }
    for (const p of this.fallbackPaths) {
      if (p.startsWith("/")) allPaths.add(p);
    }

    const ensureNode = (path: string): TreeNode => {
      const existing = this.nodeMap.get(path);
      if (existing) return existing;

      const meta = this.index?.types[path];
      const kind = meta?.kind ?? inferAtomKind(path);
      const lastSlash = path.lastIndexOf("/");
      const segment = lastSlash >= 0 ? path.slice(lastSlash + 1) : path;
      let parentPath: string | null = null;
      if (!ROOTS.includes(path)) {
        if (meta?.parent && meta.parent.startsWith("/") && meta.parent !== path) {
          parentPath = meta.parent;
        } else if (lastSlash > 0) {
          parentPath = path.slice(0, lastSlash);
        }
      }
      const haystack = (
        path +
        (meta?.name ? " " + meta.name : "") +
        (meta?.desc ? " " + meta.desc : "")
      ).toLowerCase();

      const node: TreeNode = {
        path,
        segment: segment || path,
        kind,
        parentPath,
        meta,
        children: [],
        searchHaystack: haystack,
      };
      this.nodeMap.set(path, node);
      if (parentPath) {
        const parent = ensureNode(parentPath);
        parent.children.push(node);
      }
      return node;
    };

    for (const p of allPaths) {
      if (
        p === "/turf" || p.startsWith("/turf/") ||
        p === "/obj" || p.startsWith("/obj/") ||
        p === "/mob" || p.startsWith("/mob/") ||
        p === "/area" || p.startsWith("/area/")
      ) {
        ensureNode(p);
      }
    }

    for (const node of this.nodeMap.values()) {
      if (node.children.length > 1) {
        node.children.sort((a, b) => a.segment.localeCompare(b.segment));
      }
    }

    this.rootNodes = ROOTS
      .map((r) => this.nodeMap.get(r))
      .filter((n): n is TreeNode => !!n);

    // If small fallback tree (< 120 types), auto-expand 2nd level so user immediately sees useful items
    if (this.nodeMap.size < 120) {
      for (const root of this.rootNodes) {
        this.expanded.add(root.path);
        for (const child of root.children) this.expanded.add(child.path);
      }
    }
  }

  private recomputeVisible(): void {
    const rows: FlatRow[] = [];
    const q = this.query;

    if (this.category === "favorites") {
      const list = Array.from(this.favorites)
        .map((p) => this.nodeMap.get(p))
        .filter((n): n is TreeNode => !!n && (!q || n.searchHaystack.includes(q)))
        .sort((a, b) => a.path.localeCompare(b.path));
      for (const node of list) {
        rows.push({ node, depth: 0, hasChildren: false, expanded: false, flatMode: true });
      }
    } else if (this.category === "recent") {
      for (const p of this.recent) {
        const node = this.nodeMap.get(p);
        if (!node) continue;
        if (q && !node.searchHaystack.includes(q)) continue;
        rows.push({ node, depth: 0, hasChildren: false, expanded: false, flatMode: true });
      }
    } else if (q) {
      const tokens = q.split(/\s+/).filter(Boolean);
      const matched: { node: TreeNode; score: number }[] = [];
      for (const node of this.nodeMap.values()) {
        if (this.category !== "all" && node.kind !== this.category) continue;
        let ok = true;
        for (let i = 0; i < tokens.length; i++) {
          if (!node.searchHaystack.includes(tokens[i])) {
            ok = false;
            break;
          }
        }
        if (!ok) continue;
        let score = 0;
        const segLow = node.segment.toLowerCase();
        if (segLow === q) score += 100;
        else if (segLow.startsWith(q)) score += 60;
        else if (segLow.includes(q)) score += 30;
        if (node.meta?.name?.toLowerCase().includes(q)) score += 20;
        if (this.favorites.has(node.path)) score += 15;
        matched.push({ node, score });
      }
      matched.sort((a, b) => b.score - a.score || a.node.path.length - b.node.path.length || a.node.path.localeCompare(b.node.path));
      for (let i = 0; i < matched.length; i++) {
        rows.push({ node: matched[i].node, depth: 0, hasChildren: false, expanded: false, flatMode: true });
      }
    } else {
      const roots = this.category === "all"
        ? this.rootNodes
        : this.rootNodes.filter((r) => r.kind === this.category);
      const walk = (node: TreeNode, depth: number) => {
        const hasChildren = node.children.length > 0;
        const isExpanded = this.expanded.has(node.path);
        rows.push({ node, depth, hasChildren, expanded: isExpanded, flatMode: false });
        if (hasChildren && isExpanded) {
          for (let i = 0; i < node.children.length; i++) {
            walk(node.children[i], depth + 1);
          }
        }
      };
      for (const r of roots) walk(r, 0);
    }

    this.rows = rows;
    this.countLabel.textContent = String(rows.length);
    this.spacer.style.height = `${rows.length * this.rowHeight}px`;
  }

  private renderVisible(): void {
    const total = this.rows.length;
    if (total === 0) {
      this.content.style.transform = "translateY(0px)";
      this.content.replaceChildren(el("div", "wb-tree-empty muted", tr("noMatchingTypes")));
      return;
    }

    const viewH = this.viewport.clientHeight || 420;
    const scrollTop = this.viewport.scrollTop;
    const startIdx = Math.max(0, Math.floor(scrollTop / this.rowHeight) - OVERSCAN);
    const endIdx = Math.min(total, Math.ceil((scrollTop + viewH) / this.rowHeight) + OVERSCAN);

    this.content.style.transform = `translateY(${startIdx * this.rowHeight}px)`;
    const frag = document.createDocumentFragment();

    for (let i = startIdx; i < endIdx; i++) {
      const row = this.rows[i];
      const { node } = row;
      const item = el("div", "wb-tree-row");
      item.setAttribute("role", "treeitem");
      item.dataset.path = node.path;
      item.dataset.kind = node.kind;
      if (node.path === this.activePath) item.classList.add("is-selected");
      item.style.height = `${this.rowHeight}px`;
      item.style.paddingInlineStart = `${row.flatMode ? 6 : row.depth * 13 + 4}px`;
      item.title = node.meta?.name
        ? `${node.meta.name}\n${node.path}${node.meta.desc ? "\n" + node.meta.desc : ""}`
        : node.path;

      // Drag support to pin to MappingHotbar
      item.draggable = true;
      item.addEventListener("dragstart", (e) => {
        e.dataTransfer?.setData("application/x-dmrun-prefab", JSON.stringify({ path: node.path }));
        e.dataTransfer?.setData("text/plain", node.path);
      });

      if (!row.flatMode) {
        const twisty = el(
          "button",
          "wb-tree-twisty",
          !row.hasChildren ? "" : this.look ? this.look.mark(row.expanded ? "open" : "closed") : row.expanded ? "▾" : "▸",
        );
        twisty.type = "button";
        twisty.tabIndex = -1;
        if (!row.hasChildren) twisty.style.visibility = "hidden";
        twisty.onclick = (e) => {
          e.stopPropagation();
          if (this.expanded.has(node.path)) this.expanded.delete(node.path);
          else this.expanded.add(node.path);
          this.recomputeVisible();
          this.renderVisible();
        };
        item.append(twisty);
      }

      const thumb = el("canvas", "wb-tree-thumb");
      thumb.width = 24;
      thumb.height = 24;
      thumb.dataset.thumbPath = node.path;
      this.drawThumb(thumb, node.path, node.meta);

      const labelWrap = el("div", "wb-tree-label");
      const primary = el("span", "wb-tree-name", row.flatMode ? node.segment : node.segment);
      labelWrap.append(primary);
      if (row.flatMode) {
        const sub = el("span", "wb-tree-sub mono", node.path);
        labelWrap.append(sub);
      } else if (node.meta?.name && node.meta.name.toLowerCase() !== node.segment.toLowerCase()) {
        const sub = el("span", "wb-tree-sub", node.meta.name);
        labelWrap.append(sub);
      }

      const isFav = this.favorites.has(node.path);
      const favBtn = el("button", "wb-tree-act" + (isFav ? " is-fav" : ""), this.look?.mark("star") ?? (isFav ? "★" : "☆"));
      favBtn.type = "button";
      favBtn.tabIndex = -1;
      favBtn.title = tr("toggleFavorite");
      favBtn.onclick = (e) => {
        e.stopPropagation();
        this.toggleFavorite(node.path);
      };

      const pinBtn = el("button", "wb-tree-act", this.look?.mark("pin") ?? "+");
      pinBtn.type = "button";
      pinBtn.tabIndex = -1;
      pinBtn.title = tr("pinHotbar");
      pinBtn.onclick = (e) => {
        e.stopPropagation();
        this.callbacks.onPinToHotbar(node.path);
      };

      item.onclick = () => {
        this.setActivePath(node.path, true);
        this.callbacks.onSelect(node.path);
      };
      item.ondblclick = () => {
        if (!row.flatMode && row.hasChildren) {
          if (this.expanded.has(node.path)) this.expanded.delete(node.path);
          else this.expanded.add(node.path);
          this.recomputeVisible();
          this.renderVisible();
        }
      };

      item.append(thumb, labelWrap);
      if (this.look && !row.flatMode && row.hasChildren && !row.expanded) {
        item.append(el("span", "dk-count", this.countBelow(node)));
      }
      item.append(favBtn, pinBtn);
      frag.append(item);
    }

    this.content.replaceChildren(frag);
  }

  private refreshVisibleThumbs(): void {
    const canvases = this.content.querySelectorAll<HTMLCanvasElement>("canvas[data-thumb-path]");
    for (const c of canvases) {
      const p = c.dataset.thumbPath;
      if (!p) continue;
      this.drawThumb(c, p, this.index?.types[p]);
    }
  }

  private drawThumb(canvas: HTMLCanvasElement, path: string, meta?: TypeMeta): void {
    const sprite = this.atlas.getTypeThumbnail(path);
    if (this.look) this.look.thumb(canvas, sprite);
    else drawThumbCanvas(canvas, sprite, path, meta);
  }

  private countBelow(node: TreeNode): number {
    let total = this.below.get(node);
    if (total === undefined) {
      total = node.children.reduce((sum, child) => sum + 1 + this.countBelow(child), 0);
      this.below.set(node, total);
    }
    return total;
  }
}
