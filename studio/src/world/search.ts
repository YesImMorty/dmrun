import { el, input, mono, muted, select, toast } from "../tools-host";
import { inferAtomKind, type MapDocument, setPrefabVar } from "./map-doc";
import type { PrefabDto } from "./project-types";
import { tr } from "./copy";

export type PathMatchMode = "contains" | "exact" | "subtype";

export interface SearchCriteria {
  pathQuery: string;
  matchMode: PathMatchMode;
  varKey: string;
  varValue: string;
  allLoadedZ: boolean;
}

export interface SearchHit {
  x: number;
  y: number;
  z: number;
  stackIdx: number;
  prefab: PrefabDto;
}

export interface SearchMemo {
  hits: SearchHit[];
  truncated: boolean;
  page: number;
  active: number;
}

const PAGE_SIZE = 100;

function matchesPath(path: string, query: string, mode: PathMatchMode): boolean {
  if (!query) return true;
  if (mode === "exact") return path === query;
  if (mode === "subtype") return path === query || path.startsWith(query + "/");
  return path.toLowerCase().includes(query.toLowerCase());
}

function matchesVar(prefab: PrefabDto, varKey: string, varValue: string): boolean {
  if (!varKey && !varValue) return true;
  const kLow = varKey.toLowerCase();
  const vLow = varValue.toLowerCase();
  for (const v of prefab.vars) {
    const keyOk = !kLow || v.key.toLowerCase() === kLow;
    const valOk = !vLow || v.value.toLowerCase().includes(vLow);
    if (keyOk && valOk) return true;
  }
  return false;
}

export function findPrefabMatches(
  doc: MapDocument,
  criteria: SearchCriteria,
  limit = 50000,
): { hits: SearchHit[]; truncated: boolean } {
  const pathQ = criteria.pathQuery.trim();
  const varKey = criteria.varKey.trim();
  const varValue = criteria.varValue.trim();
  if (!pathQ && !varKey && !varValue) {
    return { hits: [], truncated: false };
  }

  const zList = criteria.allLoadedZ ? doc.getLoadedZLevels() : [doc.z];
  const hits: SearchHit[] = [];
  let truncated = false;

  for (const z of zList) {
    for (let y = 1; y <= doc.height; y++) {
      for (let x = 1; x <= doc.width; x++) {
        const stack = doc.getStack(x, y, z);
        if (!stack) continue;
        for (let i = 0; i < stack.length; i++) {
          const p = stack[i];
          if (!matchesPath(p.path, pathQ, criteria.matchMode)) continue;
          if (!matchesVar(p, varKey, varValue)) continue;
          if (hits.length >= limit) {
            truncated = true;
            return { hits, truncated };
          }
          hits.push({ x, y, z, stackIdx: i, prefab: p });
        }
      }
    }
  }
  return { hits, truncated };
}

export interface GlobalSearchCallbacks {
  getDoc: () => MapDocument;
  onJumpTo: (x: number, y: number, z: number) => void;
  onHighlightsChanged: () => void;
  onMutated: () => void;
  onVisibility?: (open: boolean) => void;
}

export class GlobalSearchModal {
  readonly root: HTMLElement;
  private pathInput: HTMLInputElement;
  private modeSelect: HTMLSelectElement;
  private varKeyInput: HTMLInputElement;
  private varValInput: HTMLInputElement;
  private allZCheck: HTMLInputElement;

  private replaceModeSelect: HTMLSelectElement;
  private replaceValA: HTMLInputElement;
  private replaceValB: HTMLInputElement;

  private summaryEl: HTMLElement;
  private resultsEl: HTMLElement;
  private pagerEl: HTMLElement;

  private hits: SearchHit[] = [];
  private truncated = false;
  private page = 0;
  private activeHitIdx = -1;

  constructor(private cb: GlobalSearchCallbacks, signal: AbortSignal) {
    this.pathInput = input("", "search");
    this.pathInput.className = "mono";
    this.pathInput.placeholder = "/obj/machinery/door/airlock";
    this.pathInput.spellcheck = false;

    this.modeSelect = select([
      ["contains", tr("matchContains")],
      ["subtype", tr("matchSubtype")],
      ["exact", tr("matchExact")],
    ], "contains");

    this.varKeyInput = input("", "text");
    this.varKeyInput.className = "mono";
    this.varKeyInput.placeholder = tr("varKeyOptional");
    this.varKeyInput.spellcheck = false;

    this.varValInput = input("", "text");
    this.varValInput.className = "mono";
    this.varValInput.placeholder = tr("varValOptional");
    this.varValInput.spellcheck = false;

    this.allZCheck = input("", "checkbox");
    const allZLabel = el("label", "check wb-srch-check", this.allZCheck, tr("searchAllZ"));

    const searchBtn = el("button", "primary wb-mini-btn", tr("searchRun"));
    searchBtn.type = "button";
    searchBtn.onclick = () => this.runSearch();

    const clearHlBtn = el("button", "wb-mini-btn", tr("clearHighlight"));
    clearHlBtn.type = "button";
    clearHlBtn.onclick = () => this.clearHighlights();

    const closeBtn = el("button", "wb-icon-mini", "×");
    closeBtn.type = "button";
    closeBtn.title = "Esc";
    closeBtn.onclick = () => this.close();

    // Batch replace controls
    this.replaceModeSelect = select([
      ["path", tr("replacePath")],
      ["set_var", tr("replaceSetVar")],
      ["del_var", tr("replaceDelVar")],
      ["delete", tr("replaceDeleteAtom")],
    ], "path");

    this.replaceValA = input("", "text");
    this.replaceValA.className = "mono";
    this.replaceValA.placeholder = "/obj/...";
    this.replaceValA.spellcheck = false;

    this.replaceValB = input("", "text");
    this.replaceValB.className = "mono";
    this.replaceValB.placeholder = tr("varValue");
    this.replaceValB.spellcheck = false;
    this.replaceValB.hidden = true;

    this.replaceModeSelect.onchange = () => this.updateReplaceInputs();

    const applyReplaceBtn = el("button", "wb-mini-btn danger", tr("batchReplaceBtn"));
    applyReplaceBtn.type = "button";
    applyReplaceBtn.onclick = () => this.runBatchReplace();

    this.summaryEl = el("div", "wb-srch-summary muted", tr("searchReady"));
    this.resultsEl = el("div", "wb-srch-results");
    this.pagerEl = el("div", "wb-srch-pager");

    const onEnter = (e: KeyboardEvent) => {
      if (e.key === "Enter") {
        e.preventDefault();
        this.runSearch();
      } else if (e.key === "Escape") {
        e.preventDefault();
        this.close();
      }
    };
    for (const inp of [this.pathInput, this.varKeyInput, this.varValInput]) {
      inp.addEventListener("keydown", onEnter, { signal });
    }

    const head = el(
      "div",
      "wb-srch-head",
      el("strong", "", tr("globalSearchTitle")),
      closeBtn,
    );

    const queryBox = el(
      "div",
      "wb-srch-form",
      el("div", "wb-srch-row", this.pathInput, this.modeSelect),
      el("div", "wb-srch-row", this.varKeyInput, this.varValInput),
      el("div", "wb-srch-row wb-srch-actions", allZLabel, clearHlBtn, searchBtn),
    );

    const replaceBox = el(
      "details",
      "wb-srch-replace",
      el("summary", "", tr("batchReplaceTitle")),
      el(
        "div",
        "wb-srch-replace-body",
        this.replaceModeSelect,
        this.replaceValA,
        this.replaceValB,
        applyReplaceBtn,
      ),
    );

    this.root = el(
      "section",
      "wb-search-modal",
      head,
      queryBox,
      replaceBox,
      this.summaryEl,
      this.resultsEl,
      this.pagerEl,
    );
    this.root.hidden = true;
  }

  get isOpen(): boolean {
    return !this.root.hidden;
  }

  get hitCount(): number {
    return this.hits.length;
  }

  find(path: string, mode: PathMatchMode): void {
    this.pathInput.value = path;
    this.modeSelect.value = mode;
    this.modeSelect.dispatchEvent(new Event("change"));
    this.varKeyInput.value = this.varValInput.value = "";
    this.open();
    this.runSearch();
  }

  step(delta: number): void {
    if (!this.hits.length) return;
    this.activeHitIdx = this.activeHitIdx < 0 && delta < 0
      ? this.hits.length - 1
      : (this.activeHitIdx + delta + this.hits.length) % this.hits.length;
    this.page = Math.floor(this.activeHitIdx / PAGE_SIZE);
    const hit = this.hits[this.activeHitIdx];
    this.cb.onJumpTo(hit.x, hit.y, hit.z);
    this.renderResults();
    this.resultsEl.querySelector(".is-active")?.scrollIntoView({ block: "nearest" });
  }

  open(prefillPath?: string): void {
    this.root.hidden = false;
    this.cb.onVisibility?.(true);
    if (prefillPath && !this.pathInput.value) {
      this.pathInput.value = prefillPath;
    }
    this.pathInput.focus();
    this.pathInput.select();
  }

  close(): void {
    this.root.hidden = true;
    this.cb.onVisibility?.(false);
  }

  toggle(prefillPath?: string): void {
    if (this.isOpen) this.close();
    else this.open(prefillPath);
  }

  private updateReplaceInputs(): void {
    const mode = this.replaceModeSelect.value;
    if (mode === "path") {
      this.replaceValA.hidden = false;
      this.replaceValA.placeholder = "/turf/... or /obj/...";
      this.replaceValB.hidden = true;
    } else if (mode === "set_var") {
      this.replaceValA.hidden = false;
      this.replaceValA.placeholder = tr("varKey");
      this.replaceValB.hidden = false;
      this.replaceValB.placeholder = tr("varValue");
    } else if (mode === "del_var") {
      this.replaceValA.hidden = false;
      this.replaceValA.placeholder = tr("varKey");
      this.replaceValB.hidden = true;
    } else {
      this.replaceValA.hidden = true;
      this.replaceValB.hidden = true;
    }
  }

  clearHighlights(): void {
    const doc = this.cb.getDoc();
    doc.searchHighlights.clear();
    this.hits = [];
    this.page = 0;
    this.activeHitIdx = -1;
    this.summaryEl.textContent = tr("searchReady");
    this.resultsEl.replaceChildren();
    this.pagerEl.replaceChildren();
    this.cb.onHighlightsChanged();
  }

  memo(): SearchMemo | undefined {
    return this.hits.length ? { hits: this.hits, truncated: this.truncated, page: this.page, active: this.activeHitIdx } : undefined;
  }

  recall({ hits, truncated, page, active }: SearchMemo): void {
    this.hits = hits;
    this.truncated = truncated;
    this.page = page;
    this.activeHitIdx = active;
    this.syncHighlightsForActiveZ();
    this.renderResults();
  }

  syncHighlightsForActiveZ(): void {
    const doc = this.cb.getDoc();
    doc.searchHighlights.clear();
    for (const hit of this.hits) {
      if (hit.z === doc.z) {
        doc.searchHighlights.add(doc.tileIndex(hit.x, hit.y));
      }
    }
    this.cb.onHighlightsChanged();
  }

  runSearch(): void {
    const doc = this.cb.getDoc();
    const criteria: SearchCriteria = {
      pathQuery: this.pathInput.value,
      matchMode: this.modeSelect.value as PathMatchMode,
      varKey: this.varKeyInput.value,
      varValue: this.varValInput.value,
      allLoadedZ: this.allZCheck.checked,
    };
    const { hits, truncated } = findPrefabMatches(doc, criteria);
    this.hits = hits;
    this.truncated = truncated;
    this.page = 0;
    this.activeHitIdx = -1;
    this.syncHighlightsForActiveZ();
    this.renderResults();
  }

  private renderResults(): void {
    const total = this.hits.length;
    if (total === 0) {
      this.summaryEl.textContent = tr("searchNoHits");
      this.resultsEl.replaceChildren(muted(tr("searchNoHits")));
      this.pagerEl.replaceChildren();
      return;
    }

    const totalPages = Math.ceil(total / PAGE_SIZE);
    this.page = Math.max(0, Math.min(this.page, totalPages - 1));
    const start = this.page * PAGE_SIZE;
    const end = Math.min(total, start + PAGE_SIZE);

    this.summaryEl.textContent =
      tr("searchHitCount").replace("{n}", String(total)) +
      (this.truncated ? " (50,000+)" : "");

    const frag = document.createDocumentFragment();
    for (let i = start; i < end; i++) {
      const hit = this.hits[i];
      const varPreview = hit.prefab.vars.length
        ? hit.prefab.vars.slice(0, 3).map((v) => `${v.key}=${v.value}`).join("; ") +
          (hit.prefab.vars.length > 3 ? " …" : "")
        : "";
      const btn = el(
        "button",
        "wb-srch-hit" + (i === this.activeHitIdx ? " is-active" : ""),
        mono(`(${hit.x},${hit.y},Z${hit.z})`),
        el("span", "wb-srch-hit-path mono", hit.prefab.path),
        varPreview ? el("span", "wb-srch-hit-vars mono", varPreview) : null,
      );
      btn.type = "button";
      btn.title = hit.prefab.path + (varPreview ? `\n${varPreview}` : "");
      btn.onclick = () => {
        this.activeHitIdx = i;
        this.cb.onJumpTo(hit.x, hit.y, hit.z);
        this.renderResults();
      };
      frag.append(btn);
    }
    this.resultsEl.replaceChildren(frag);

    if (totalPages > 1) {
      const prev = el("button", "wb-mini-btn", "‹");
      prev.type = "button";
      prev.disabled = this.page <= 0;
      prev.onclick = () => {
        this.page--;
        this.renderResults();
      };

      const next = el("button", "wb-mini-btn", "›");
      next.type = "button";
      next.disabled = this.page >= totalPages - 1;
      next.onclick = () => {
        this.page++;
        this.renderResults();
      };

      this.pagerEl.replaceChildren(
        prev,
        mono(`${this.page + 1} / ${totalPages}`),
        next,
      );
    } else {
      this.pagerEl.replaceChildren();
    }
  }

  private runBatchReplace(): void {
    if (this.hits.length === 0) {
      toast(tr("searchNoHits"), true);
      return;
    }

    const mode = this.replaceModeSelect.value;
    const valA = this.replaceValA.value.trim();
    const valB = this.replaceValB.value.trim();

    if (mode === "path" && !/^\/[A-Za-z_][\w/]*$/.test(valA)) {
      toast(tr("invalidReplacePath"), true);
      return;
    }
    if ((mode === "set_var" || mode === "del_var") && !/^[A-Za-z_]\w*$/.test(valA)) {
      toast(tr("invalidVarName"), true);
      return;
    }

    const doc = this.cb.getDoc();
    // Group hits by (z, x, y) so multiple matches on the same tile modify cleanly in reverse index order
    const byTile = new Map<string, SearchHit[]>();
    for (const hit of this.hits) {
      const k = `${hit.z}:${hit.x}:${hit.y}`;
      let list = byTile.get(k);
      if (!list) {
        list = [];
        byTile.set(k, list);
      }
      list.push(hit);
    }

    let modifiedAtoms = 0;
    doc.beginBatch("batch_replace");
    for (const list of byTile.values()) {
      const { x, y, z } = list[0];
      const cur = doc.getStack(x, y, z);
      if (!cur) continue;
      const next = cur.map((p) => ({
        kind: p.kind,
        path: p.path,
        vars: p.vars.map((v) => ({ key: v.key, value: v.value })),
      }));

      // Sort descending so deletions never shift earlier indices
      list.sort((a, b) => b.stackIdx - a.stackIdx);
      let tileMutated = false;

      for (const hit of list) {
        const idx = hit.stackIdx;
        if (idx < 0 || idx >= next.length) continue;
        const target = next[idx];

        if (mode === "path") {
          next[idx] = {
            kind: inferAtomKind(valA),
            path: valA,
            vars: target.vars,
          };
          tileMutated = true;
          modifiedAtoms++;
        } else if (mode === "set_var") {
          next[idx] = setPrefabVar(target, valA, valB || "null");
          tileMutated = true;
          modifiedAtoms++;
        } else if (mode === "del_var") {
          if (target.vars.some((v) => v.key === valA)) {
            next[idx] = setPrefabVar(target, valA, null);
            tileMutated = true;
            modifiedAtoms++;
          }
        } else if (mode === "delete") {
          if (target.kind === "turf" || target.kind === "area") continue;
          next.splice(idx, 1);
          tileMutated = true;
          modifiedAtoms++;
        }
      }

      if (tileMutated) {
        doc.setTileStack(x, y, next, z);
      }
    }
    doc.commitBatch();

    if (modifiedAtoms > 0) {
      this.cb.onMutated();
      this.runSearch();
      toast(tr("batchReplacedCount").replace("{n}", String(modifiedAtoms)));
    } else {
      toast(tr("sanitizeNone"));
    }
  }
}
