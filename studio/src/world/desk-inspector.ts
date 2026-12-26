import { el, input, t, toast } from "../tools-host";
import { icon } from "../desk/icons";
import { type MenuItem, openMenu, toggles } from "../desk/menu";
import type { AtlasManager } from "./atlas";
import { deskIcon } from "../desk/buttons";
import { deskThumb, drawDeskThumb, prefabSprite } from "./desk-look";
import { type InspectorCallbacks, parseHexColor, synthesizeFallbackVars, TileInspectorPanel } from "./inspector";
import { isPrefabLocked, isPrefabVisible } from "./layers";
import { makePrefab, setPrefabVar } from "./map-doc";
import type { PrefabDto, TypeVarMeta } from "./project-types";
import { dmText, readText } from "./dm-text";

const PLACEMENT = ["dir", "pixel_x", "pixel_y", "layer", "plane", "density", "anchored", "piping_layer"];
const APPEARANCE = ["icon", "icon_state", "color", "alpha", "opacity"];
const DIRS: [number, string][] = [[1, "up"], [2, "arrowDown"], [4, "arrowRight"], [8, "arrowLeft"]];
const DIAGONALS: [number, string][] = [[5, "NE"], [6, "SE"], [9, "NW"], [10, "SW"]];
const FOUND_LIMIT = 150;

export interface DeskInspectorCallbacks extends InspectorCallbacks {
  sections: () => Record<string, boolean>;
  onSection: (key: string, open: boolean) => void;
  isStarred: (path: string) => boolean;
  onStar: (path: string) => void;
  onOpenIcon: (path: string) => void;
  objectMenu: (x: number, y: number, index: number) => MenuItem[];
  tileMenu: (x: number, y: number) => MenuItem[];
}

interface Subject {
  x: number;
  y: number;
  index: number;
  prefab: PrefabDto;
  schema: Map<string, TypeVarMeta>;
  changed: Map<string, string>;
}

export class DeskInspector extends TileInspectorPanel {
  private scroller = el("div", "dk-insp-scroll");
  private foot = el("div", "dk-insp-foot");
  /** The object somebody clicked, not the one the panel shows by itself */
  chosen?: { x: number; y: number; index: number };

  constructor(atlas: AtlasManager, private desk: DeskInspectorCallbacks, signal: AbortSignal) {
    super(atlas, desk, signal);
    this.root.className = "wb-insp-panel dk-insp";
    this.root.replaceChildren(this.scroller, this.foot);
  }

  select(index: number): void {
    this.selectedStackIdx = index;
    this.chosen = this.selected;
    this.render();
  }

  get selected(): { x: number; y: number; index: number } | undefined {
    const stack = this.tile && this.desk.getDoc().getStack(this.tile.x, this.tile.y);
    return this.tile && stack?.[this.selectedStackIdx] ? { ...this.tile, index: this.selectedStackIdx } : undefined;
  }

  async defaultsFor(paths: string[]): Promise<(path: string) => Record<string, string> | undefined> {
    await Promise.all(paths.map((path) => this.ensureTypeVars(path)));
    return (path) => this.getDefaultsMap(path);
  }

  protected override render(): void {
    const focused = this.root.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.var : undefined;
    const top = this.scroller.scrollTop;
    this.draw();
    this.scroller.scrollTop = top;
    if (focused) this.root.querySelector<HTMLElement>(`[data-var="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
  }

  protected override refreshThumbs(): void {
    for (const canvas of this.scroller.querySelectorAll<HTMLCanvasElement>("canvas[data-stack-idx]")) {
      const prefab = this.tile && this.desk.getDoc().getStack(this.tile.x, this.tile.y)?.[Number(canvas.dataset.stackIdx)];
      if (prefab) drawDeskThumb(canvas, prefabSprite(this.atlas, prefab));
    }
  }

  private draw(): void {
    const doc = this.desk.getDoc();
    const stack = this.tile && doc.getStack(this.tile.x, this.tile.y);
    this.foot.hidden = !stack?.length;
    if (!this.tile || !stack?.length) {
      this.scroller.replaceChildren(el("p", "dk-empty", t("dk_selectTile")));
      return;
    }
    this.selectedStackIdx = Math.max(0, Math.min(this.selectedStackIdx, stack.length - 1));
    const prefab = stack[this.selectedStackIdx];
    const cached = this.typeVarsCache.get(prefab.path);
    if (!cached) {
      void this.ensureTypeVars(prefab.path).then(() => {
        if (!this.signal.aborted && this.typeVarsCache.has(prefab.path)) this.render();
      });
    }
    const vars = cached ?? synthesizeFallbackVars(prefab.path, this.desk.getIndex()?.types[prefab.path]);
    const subject: Subject = {
      ...this.tile,
      index: this.selectedStackIdx,
      prefab,
      schema: new Map(vars.map((item) => [item.name, item])),
      changed: new Map(prefab.vars.map((item) => [item.key, item.value])),
    };
    const groups = el("div", "dk-groups");
    this.scroller.replaceChildren(
      this.head(subject), this.tileSection(subject, stack), this.finder(subject, () => this.drawGroups(groups, subject)), groups,
    );
    this.drawGroups(groups, subject);
    this.foot.replaceChildren(...this.addVariable(subject));
  }

  private head({ x, y, index, prefab }: Subject): HTMLElement {
    const use = el("button", "dk-btn", icon("pick", 14), el("span", "", t("dk_useAsBrush")));
    use.type = "button";
    use.onclick = () => this.desk.onPickPrefab(prefab);
    const star = deskIcon("star", t("dk_star"), () => {
      this.desk.onStar(prefab.path);
      this.render();
    });
    star.setAttribute("aria-pressed", String(this.desk.isStarred(prefab.path)));
    star.classList.add("dk-star");
    const more = deskIcon("more", t("dk_more"));
    toggles(more, () => openMenu(more, this.desk.objectMenu(x, y, index), { end: true, width: 262, search: t("dk_search") }));
    const path = el("div", "dk-path", prefab.path);
    path.title = prefab.path;
    return el(
      "header", "dk-insp-head", this.thumb(prefab, index),
      el("div", "dk-insp-title", el("b", "dk-cut", this.typeName(prefab)), el("div", "dk-row", use, el("span", "dk-gap"), star, more)),
      path,
    );
  }

  private typeName(prefab: PrefabDto): string {
    const own = prefab.vars.find((item) => item.key === "name")?.value;
    const name = (own && readText(own)) || this.desk.getIndex()?.types[prefab.path]?.name;
    return (name || prefab.path.split("/").at(-1) || prefab.path).replace(/\\(?:improper|proper|the|The)\s?/g, "");
  }

  private thumb(prefab: PrefabDto, index: number): HTMLCanvasElement {
    const canvas = deskThumb(this.atlas, prefab);
    canvas.dataset.stackIdx = String(index);
    return canvas;
  }

  private tileSection({ x, y }: Subject, stack: readonly PrefabDto[]): HTMLElement {
    const doc = this.desk.getDoc();
    const add = deskIcon("plus", t("dk_addToTile"));
    toggles(add, () => openMenu(add, [
      { label: t("dk_addBrush"), icon: "pick", note: this.typeName(this.desk.getActiveBrush()), run: () => this.add(x, y, this.desk.getActiveBrush()) },
      { label: t("dk_addPath"), icon: "tree", run: () => this.askPath(x, y) },
    ], { end: true, width: 280 }));
    const more = deskIcon("more", t("dk_more"));
    toggles(more, () => openMenu(more, this.desk.tileMenu(x, y), { end: true, width: 280 }));
    const list = el("div", "dk-list");
    const objects = stack.map((_, i) => i).filter((i) => stack[i].kind !== "turf" && stack[i].kind !== "area").reverse();
    const ground = (["turf", "area"] as const).flatMap((kind) => stack.map((_, i) => i).filter((i) => stack[i].kind === kind));
    for (const index of [...objects, ...ground]) list.append(this.stackRow(x, y, stack, index));
    const changed = doc.diffTiles.has(doc.tileIndex(x, y));
    const note = [t("dk_objects", { n: stack.length }), changed && t("dk_changedTile")].filter(Boolean).join(", ");
    return this.section("tile", t("dk_tile", { x, y }), note, () => [list], [add, more]);
  }

  private stackRow(x: number, y: number, stack: readonly PrefabDto[], index: number): HTMLElement {
    const doc = this.desk.getDoc(), prefab = stack[index];
    const meta = this.desk.getIndex()?.types[prefab.path];
    const ground = prefab.kind === "turf" || prefab.kind === "area";
    const name = el("button", "dk-li-name", this.thumb(prefab, index), el("span", "dk-cut", this.typeName(prefab)));
    name.type = "button";
    name.title = prefab.path;
    name.onclick = () => this.select(index);
    const row = el("div", "dk-li" + (index === this.selectedStackIdx ? " on" : ""), name);
    row.oncontextmenu = (e) => {
      e.preventDefault();
      this.select(index);
      openMenu({ x: e.clientX, y: e.clientY }, this.desk.objectMenu(x, y, index), { width: 262, search: t("dk_search") });
    };
    const mark = (icons: string, title: string) => {
      const sign = el("span", "dk-sign", icon(icons, 13));
      sign.title = title;
      row.append(sign);
    };
    if (!isPrefabVisible(prefab, this.desk.getFilter(), meta)) mark("hidden", t("dk_hidden"));
    const locked = isPrefabLocked(prefab, this.desk.getFilter(), meta);
    if (locked) mark("lock", t("dk_locked"));
    if (index === this.selectedStackIdx) {
      const copy = deskIcon("duplicate", t("dk_duplicate"), () => !locked && this.change(doc.duplicateStackItem(x, y, index), index + 1));
      const remove = deskIcon("trash", t("dk_delete"), () => !locked && this.change(doc.deleteStackItem(x, y, index), index - 1));
      copy.disabled = locked || ground;
      remove.disabled = locked || (ground && stack.filter((item) => item.kind === prefab.kind).length < 2);
      row.append(deskIcon("pick", t("dk_useAsBrush"), () => this.desk.onPickPrefab(prefab)), copy, remove);
    } else if (ground) {
      row.append(el("span", "dk-note", prefab.kind));
    }
    if (!ground && !locked) this.allowOrder(row, x, y, index);
    return row;
  }

  private allowOrder(row: HTMLElement, x: number, y: number, index: number): void {
    const kind = "application/x-dmrun-stack";
    row.draggable = true;
    row.ondragstart = (e) => e.dataTransfer?.setData(kind, String(index));
    row.ondragover = (e) => {
      if (!e.dataTransfer?.types.includes(kind)) return;
      e.preventDefault();
      row.classList.add("dk-drop");
    };
    row.ondragleave = () => row.classList.remove("dk-drop");
    row.ondrop = (e) => {
      e.preventDefault();
      row.classList.remove("dk-drop");
      const from = Number(e.dataTransfer?.getData(kind) || NaN);
      const doc = this.desk.getDoc(), stack = doc.getStack(x, y);
      const source = Number.isInteger(from) ? stack?.[from] : undefined, target = stack?.[index];
      const types = this.desk.getIndex()?.types;
      if (!source || !target) return;
      if (isPrefabLocked(source, this.desk.getFilter(), types?.[source.path])) return;
      if (isPrefabLocked(target, this.desk.getFilter(), types?.[target.path])) return;
      this.change(doc.reorderStack(x, y, from, index), index);
    };
  }

  private add(x: number, y: number, prefab: PrefabDto): void {
    const doc = this.desk.getDoc();
    const added = doc.addStackItem(x, y, prefab);
    this.change(added, (doc.getStack(x, y) ?? []).map((item) => item.path).lastIndexOf(prefab.path));
  }

  private askPath(x: number, y: number): void {
    const field = input("", "text"), row = el("form", "dk-add-path", field, el("button", "dk-btn", t("dk_add")));
    field.placeholder = "/obj/structure/table";
    field.spellcheck = false;
    row.onsubmit = (e) => {
      e.preventDefault();
      const path = field.value.trim();
      if (/^\/(?:obj|mob|turf|area)(?:\/\w+)+$/.test(path)) this.add(x, y, makePrefab(path));
      else field.focus();
    };
    this.scroller.querySelector(".dk-list")?.after(row);
    field.focus();
  }

  private change(done: boolean, selected: number): void {
    if (!done) return;
    this.select(Math.max(0, selected));
    this.desk.onMutated();
  }

  private finder(subject: Subject, redraw: () => void): HTMLElement {
    const field = input(this.varFilter, "search");
    field.placeholder = t("dk_findVariables", { n: new Set([...subject.schema.keys(), ...subject.changed.keys()]).size });
    field.setAttribute("aria-label", field.placeholder);
    field.dataset.var = " find";
    field.oninput = () => {
      this.varFilter = field.value;
      redraw();
    };
    return el("div", "dk-insp-find", el("label", "dk-in", icon("search", 14), field));
  }

  private drawGroups(host: HTMLElement, subject: Subject): void {
    const { schema, changed, x, y, index } = subject;
    const names = [...new Set([...changed.keys(), ...schema.keys()])];
    const rows = (list: string[]) => list.map((name) => this.variable(name, subject));
    const query = this.varFilter.trim().toLowerCase();
    if (query) {
      const found = names.filter((name) => `${name} ${changed.get(name) ?? schema.get(name)?.default}`.toLowerCase().includes(query))
        .sort((a, b) => Number(b.includes(query)) - Number(a.includes(query)));
      const list = el("div", "dk-sec", ...rows(found.slice(0, FOUND_LIMIT)));
      if (!found.length) list.append(el("p", "dk-empty", t("dk_nothingFound")));
      host.replaceChildren(list);
      return;
    }
    const nodes: HTMLElement[] = [];
    if (changed.size) {
      const reset = deskIcon("reset", t("dk_resetAll"), () => {
        const doc = this.desk.getDoc();
        doc.beginBatch("reset");
        for (const name of changed.keys()) doc.mutateVar(x, y, index, name, null);
        doc.commitBatch();
        this.desk.onMutated();
      });
      nodes.push(this.section("changed", t("dk_changed"), String(changed.size), () => rows([...changed.keys()]), [reset]));
    }
    const known = (list: string[]) => list.filter((name) => schema.has(name));
    nodes.push(
      this.section("placement", t("dk_placement"), "", () => this.placement(known(PLACEMENT), subject)),
      this.section("appearance", t("dk_appearance"), "", () => rows(known(APPEARANCE))),
    );
    const shown = new Set([...PLACEMENT, ...APPEARANCE]);
    const parents = new Map<string, string[]>();
    for (const item of schema.values()) {
      if (shown.has(item.name)) continue;
      const parent = item.declared_on || subject.prefab.path;
      parents.set(parent, [...parents.get(parent) ?? [], item.name]);
    }
    const deep = [...parents].sort(([a], [b]) => b.split("/").length - a.split("/").length || a.localeCompare(b));
    for (const [parent, list] of deep) {
      nodes.push(this.section(`type:${parent}`, parent, String(list.length), () => rows(list.sort()), [], false));
    }
    host.replaceChildren(...nodes);
  }

  private section(key: string, title: string, note: string, body: () => HTMLElement[], actions: HTMLElement[] = [], open = true): HTMLElement {
    const fold = el("button", "dk-sec-head", el("b", "dk-cut", title), note ? el("span", "dk-count", note) : null);
    fold.type = "button";
    fold.title = title;
    const section = el("section", "dk-sec", el("header", "", fold, ...actions));
    const draw = (shown: boolean) => {
      fold.setAttribute("aria-expanded", String(shown));
      fold.querySelector("svg")?.remove();
      fold.prepend(icon(shown ? "down" : "right", 12));
      while (section.children.length > 1) section.lastChild!.remove();
      if (shown) section.append(...body());
    };
    fold.onclick = () => {
      const next = fold.getAttribute("aria-expanded") !== "true";
      this.desk.onSection(key, next);
      draw(next);
    };
    draw(this.desk.sections()[key] ?? open);
    return section;
  }

  private placement(names: string[], subject: Subject): HTMLElement[] {
    const pair = names.includes("pixel_x") && names.includes("pixel_y");
    return names.flatMap((name) => {
      if (!pair || !name.startsWith("pixel_")) return [this.variable(name, subject)];
      if (name === "pixel_y") return [];
      const both = el("div", "dk-two", this.plain("pixel_x", subject, "X", "x"), this.plain("pixel_y", subject, "Y", "y"));
      const row = this.line("pixel_x, pixel_y", both, subject.changed.has("pixel_x") || subject.changed.has("pixel_y"));
      return [row];
    });
  }

  private variable(name: string, subject: Subject): HTMLElement {
    const { schema, changed } = subject;
    const meta = schema.get(name), isChanged = changed.has(name);
    const reset = isChanged ? deskIcon("reset", t("dk_reset"), () => this.set(subject, name, null), 13) : undefined;
    const value = this.value(name, subject);
    const text = readText(value);
    if (text !== undefined && text.length > 34 && name !== "icon_state") {
      const area = el("textarea", "");
      area.value = text;
      area.rows = Math.min(6, Math.ceil(text.length / 36));
      area.spellcheck = false;
      area.dataset.var = name;
      area.onchange = () => this.set(subject, name, dmText(area.value));
      const label = el("span", "dk-var-name", name);
      const row = el("div", "dk-long" + (isChanged ? " ch" : ""), label, reset ?? null, area);
      if (meta) label.title = `${name}, ${meta.declared_on}`;
      return row;
    }
    const row = this.line(name, this.control(name, value, subject), isChanged, meta?.declared_on);
    if (reset) row.append(reset);
    return row;
  }

  private line(name: string, control: HTMLElement, changed: boolean, from?: string): HTMLElement {
    const label = el("span", "dk-var-name dk-cut", name);
    label.title = from ? `${name}, ${from}` : name;
    return el("div", "dk-fl" + (changed ? " ch" : ""), label, control);
  }

  private control(name: string, value: string, subject: Subject): HTMLElement {
    const type = subject.schema.get(name)?.val_type;
    if (name === "dir" || type === "dir") return this.direction(name, value, subject);
    if (type === "bool" && /^(?:0|1|true|false)$/i.test(value.trim())) return this.checkbox(name, value, subject);
    if (name === "color" || type === "color") return this.color(name, value, subject);
    if (name === "icon") return this.iconFile(name, value, subject);
    if (name === "icon_state") return this.iconState(name, subject);
    if (name === "piping_layer") return this.pipeLayer(name, value, subject);
    const text = readText(value) !== undefined || (type === "text" && value.trim() === "null");
    if (text) return this.plain(name, subject, "T", "text");
    if (/^-?[\d.]+(?:e[+-]?\d+)?$/i.test(value.trim()) || type === "number") return this.plain(name, subject, "f", "num");
    if (type === "path" || /^\/\w/.test(value)) return this.plain(name, subject, "/", "path");
    if (type === "list" || /^list\(/.test(value)) return this.plain(name, subject, "[ ]", "list");
    return this.plain(name, subject, "", "");
  }

  private plain(name: string, subject: Subject, chip: string, tone: string): HTMLElement {
    const value = this.value(name, subject), text = readText(value);
    const isText = text !== undefined || tone === "text";
    const field = input(text ?? (tone === "text" ? "" : value), "text");
    field.spellcheck = false;
    field.dataset.var = name;
    field.title = value;
    if (tone === "text" && text === undefined) field.placeholder = "null";
    field.onchange = () => {
      const raw = field.value.trim();
      if (isText) this.set(subject, name, raw || text !== undefined ? dmText(field.value) : null);
      else this.set(subject, name, raw || null);
    };
    return el("label", "dk-in dk-val", chip ? el("span", `dk-chip t-${tone}`, chip) : null, field);
  }

  private direction(name: string, value: string, subject: Subject): HTMLElement {
    const current = Number(value), tray = el("div", "dk-tray full");
    for (const [dir, picture] of DIRS) {
      const button = deskIcon(picture, `${name} ${dir}`, () => this.set(subject, name, String(dir)));
      button.setAttribute("aria-pressed", String(current === dir));
      tray.append(button);
    }
    const more = deskIcon("more", t("dk_otherDirs"));
    const diagonal = DIAGONALS.find(([dir]) => dir === current);
    if (diagonal) more.replaceChildren(diagonal[1]);
    more.setAttribute("aria-pressed", String(Boolean(diagonal)));
    toggles(more, () => openMenu(more, DIAGONALS.map(([dir, label]) => ({
      label: `${label}, ${dir}`, on: dir === current, run: () => this.set(subject, name, String(dir)),
    })), { end: true, width: 120 }));
    tray.append(more);
    return tray;
  }

  private checkbox(name: string, value: string, subject: Subject): HTMLElement {
    const box = input("", "checkbox");
    box.checked = /^(?:1|true)$/i.test(value.trim());
    box.className = "dk-check";
    box.dataset.var = name;
    box.setAttribute("aria-label", name);
    box.onchange = () => this.set(subject, name, box.checked ? "1" : "0");
    return box;
  }

  private color(name: string, value: string, subject: Subject): HTMLElement {
    const swatch = input(parseHexColor(value), "color");
    swatch.className = "dk-swatch";
    swatch.setAttribute("aria-label", name);
    swatch.onchange = () => this.set(subject, name, `"${swatch.value}"`);
    const field = this.plain(name, subject, "", "text");
    field.prepend(swatch);
    return field;
  }

  private pipeLayer(name: string, value: string, subject: Subject): HTMLElement {
    const tray = el("div", "dk-tray full");
    for (const layer of ["1", "2", "3", "4", "5"]) {
      const button = el("button", "", layer);
      button.type = "button";
      button.setAttribute("aria-pressed", String(value.trim() === layer));
      button.onclick = () => this.set(subject, name, layer);
      tray.append(button);
    }
    return tray;
  }

  private iconFile(name: string, value: string, subject: Subject): HTMLElement {
    const path = /^'(.*)'$/.exec(value.trim())?.[1];
    const field = input(path ?? value, "text");
    field.spellcheck = false;
    field.dataset.var = name;
    field.title = value;
    field.onchange = () => {
      const raw = field.value.trim().replace(/^'|'$/g, "");
      this.set(subject, name, !raw ? null : raw === "null" ? raw : `'${raw}'`);
    };
    const open = deskIcon("external", t("dk_openIcon"), () => path && this.desk.onOpenIcon(path), 13);
    open.disabled = !path;
    return el("span", "dk-in dk-val", el("span", "dk-chip t-path", icon("image", 12)), field, open);
  }

  private iconState(name: string, subject: Subject): HTMLElement {
    const file = /^'(.*)'$/.exec(this.value("icon", subject).trim())?.[1] ?? this.desk.getIndex()?.types[subject.prefab.path]?.icon;
    const field = this.plain(name, subject, "", "text");
    field.prepend(this.thumb(subject.prefab, subject.index));
    const states = file ? this.atlas.getSheetStates(file) : undefined;
    const choose = deskIcon("down", t("dk_chooseState"), undefined, 12);
    choose.disabled = !file;
    toggles(choose, () => openMenu(field, (query) => {
      const wanted = query.toLowerCase();
      const all = (file && this.atlas.getSheetStates(file)) || states || [];
      return all.filter((state) => state.toLowerCase().includes(wanted)).slice(0, 80).map((state) => ({
        label: state || '""',
        icon: deskThumb(this.atlas, setPrefabVar(subject.prefab, "icon_state", dmText(state))),
        run: () => this.set(subject, name, dmText(state)),
      }));
    }, { search: t("dk_search"), width: 260, end: true, empty: t("dk_nothingFound") }));
    field.append(choose);
    return field;
  }

  private addVariable(subject: Subject): HTMLElement[] {
    const name = input("", "text"), value = input("", "text");
    name.placeholder = t("dk_variable");
    value.placeholder = t("dk_value");
    name.spellcheck = value.spellcheck = false;
    const submit = () => {
      const key = name.value.trim();
      if (!/^[A-Za-z_]\w*$/.test(key)) {
        name.focus();
        return;
      }
      this.set(subject, key, value.value.trim() || "null");
      toast(`${key} = ${value.value.trim() || "null"}`);
    };
    for (const field of [name, value]) {
      field.setAttribute("aria-label", field.placeholder);
      field.onkeydown = (e) => {
        if (e.key === "Enter") submit();
      };
    }
    return [el("label", "dk-in", name), el("label", "dk-in", value), deskIcon("plus", t("dk_addVariable"), submit)];
  }

  private value(name: string, { schema, changed }: Subject): string {
    return changed.get(name) ?? schema.get(name)?.default ?? "";
  }

  private set({ x, y, index }: Subject, name: string, value: string | null): void {
    if (this.desk.getDoc().mutateVar(x, y, index, name, value)) this.desk.onMutated();
  }
}
