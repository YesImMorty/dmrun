import { deskIcon } from "../desk/buttons";
import { icon } from "../desk/icons";
import { type MenuItem, openMenu } from "../desk/menu";
import { el, input, t } from "../tools-host";
import type { SpriteEditor } from "./editor";
import { arrange, dot, scaleFor, shape, stateName } from "./look";
import { nameTaken, type SpriteState } from "./states";

interface Row {
  root: HTMLElement;
  picture: HTMLCanvasElement;
  text: HTMLElement;
  drawn: string;
}

const LIST_BOX = 32, TILE = { min: 64, max: 192, side: 46, below: 50, narrow: 120 };

/** The same states twice, as rows of the left panel and as a sheet of pictures over the canvas */
export function stateList(ed: SpriteEditor, setGrid: (on: boolean) => void) {
  const { file, doc, player, signal } = ed;
  const lists = [listOf("rows"), listOf("tiles")] as const;
  let inGrid = false;

  const sizes = new ResizeObserver(() => inGrid && draw());
  sizes.observe(lists[1].body);
  signal.addEventListener("abort", () => sizes.disconnect(), { once: true });

  return {
    pane: el("div", "dk-pane", lists[0].head, lists[0].count, lists[0].body),
    grid: el("div", "dk-spr-grid", lists[1].head, lists[1].body),
    refresh: draw,
    show(grid: boolean) {
      inGrid = grid;
      draw();
      reveal("center");
    },
    step(by: number) {
      const found = matches(), at = found.findIndex(([, index]) => index === doc.at.state);
      const next = found[Math.max(0, Math.min(found.length - 1, at + by))];
      if (!next || next[1] === doc.at.state) return;
      ed.go({ state: next[1], dir: 0, frame: 0 });
      reveal("nearest");
    },
    reveal: () => reveal("nearest"),
    columns: () => getComputedStyle(lists[1].body).gridTemplateColumns.split(" ").length,
  };

  function listOf(kind: "rows" | "tiles") {
    const search = input("", "search"), count = el("div", "dk-spr-count"), body = el("div", "dk-spr-" + kind), rows = new Map<number, Row>();
    search.spellcheck = false;
    search.oninput = () => {
      file.view.query = search.value;
      draw();
      body.scrollTop = 0;
    };
    const find = el("label", "dk-in", icon("search", 14), search);
    const head = kind === "rows"
      ? el("div", "dk-pane-head", find, deskIcon("tiles", t("spr_asGrid"), () => setGrid(true)), addButton("dk-ib"))
      : el("div", "dk-spr-bar", find, count, el("span", "dk-gap"), backButton(), addButton("dk-btn"));
    return { kind, search, count, body, head, rows };
  }

  function addButton(cls: "dk-ib" | "dk-btn") {
    const button = deskIcon("plus", t("spr_new"), ed.addState, cls === "dk-ib" ? 15 : 14);
    button.className = cls;
    if (cls === "dk-btn") button.append(el("span", "", t("spr_new")));
    return button;
  }

  function backButton() {
    const button = deskIcon("close", t("spr_toCanvas"), () => setGrid(false), 14);
    button.className = "dk-btn";
    button.append(el("span", "", t("spr_toCanvas")));
    return button;
  }

  function matches() {
    const wanted = file.view.query.trim().toLowerCase();
    return doc.states.map((state, index) => [state, index] as const).filter(([state]) => !wanted || stateName(state).toLowerCase().includes(wanted));
  }

  function draw() {
    const list = lists[inGrid ? 1 : 0], { rows, body, search, count, kind } = list, found = matches(), { query } = file.view;
    if (search.value !== query) search.value = query;
    search.placeholder = t("spr_search", { n: doc.states.length });
    search.setAttribute("aria-label", search.placeholder);
    count.textContent = query.trim() ? t("spr_found", { n: found.length, all: doc.states.length }) : "";
    const scale = kind === "rows" ? scaleFor(LIST_BOX, doc.width, doc.height) : tileScale(body, found.length);
    if (kind === "tiles") body.style.gridTemplateColumns = `repeat(auto-fill, minmax(${tileWidth(scale) - 2}px, 1fr))`;
    const ids = new Set(doc.states.map(({ id }) => id));
    for (const [id, row] of rows) {
      if (ids.has(id)) continue;
      player.forget(row.root);
      rows.delete(id);
    }
    arrange(body, found.length ? found.map(([state, index]) => {
      const row = rows.get(state.id) ?? newRow(state.id, rows);
      const on = index === doc.at.state;
      row.root.classList.toggle("on", on);
      row.root.setAttribute("aria-current", String(on));
      write(row, state, query.trim(), kind === "tiles");
      player.show(row.picture, state, 0, "list", scale);
      return row.root;
    }) : [el("p", "dk-empty", t("dk_nothingFound"))]);
  }

  function newRow(id: number, rows: Map<number, Row>): Row {
    const picture = el("canvas"), text = el("span", "dk-spr-text"), root = el("button", "dk-spr-item", el("span", "dk-spr-pic", picture), text);
    const at = () => doc.states.findIndex((state) => state.id === id);
    root.type = "button";
    root.onclick = () => ed.openState(at());
    root.oncontextmenu = (e) => {
      e.preventDefault();
      ed.go({ state: at(), dir: 0, frame: 0 });
      openMenu({ x: e.clientX, y: e.clientY }, menuOf(at()));
    };
    const row = { root, picture, text, drawn: "" };
    rows.set(id, row);
    return row;
  }

  function menuOf(index: number): MenuItem[] {
    return [
      { label: t("spr_copyState"), icon: "copy", run: () => ed.copyState(index) },
      { label: t("spr_deleteState"), icon: "trash", off: doc.states.length < 2, run: () => ed.deleteState(index) },
    ];
  }

  function write(row: Row, state: SpriteState, query: string, tile: boolean) {
    const name = stateName(state), size = shape(state), changed = doc.isChanged(state), moving = state.movement;
    const next = JSON.stringify([name, state.name, size, changed, moving, query]);
    if (row.drawn === next) return;
    row.drawn = next;
    const steps = el("span", "dk-spr-steps", icon("steps", 13));
    steps.title = t("spr_onlyMoving");
    row.text.replaceChildren(
      el("span", "dk-spr-name", el("span", "dk-cut" + (state.name ? "" : " dk-count"), ...marked(name, query)), moving && steps, changed && dot()),
      size || tile ? el("span", "dk-spr-size dk-cut", size) : "",
    );
    row.root.title = nameTaken(doc.states, state.name, !moving) && moving ? `${name}, ${t("spr_onlyMoving")}` : name;
  }

  function tileWidth(scale: number) {
    return Math.max(TILE.narrow, Math.ceil(scale * doc.width) + TILE.side);
  }

  function tileScale(body: HTMLElement, count: number) {
    const { width: w, height: h } = doc, room = { w: body.clientWidth - 12, h: body.clientHeight - 12 };
    let scale = scaleFor(TILE.min, w, h);
    if (scale < 1) return Math.min(1, scaleFor(TILE.max / 2, w, h));
    const fits = (next: number) => Math.ceil(count / Math.max(1, Math.floor(room.w / tileWidth(next)))) * (h * next + TILE.below) <= room.h;
    while (count && scale < scaleFor(TILE.max, w, h) && fits(scale + 1)) scale++;
    return scale;
  }

  function reveal(block: ScrollLogicalPosition) {
    lists[inGrid ? 1 : 0].body.querySelector(".on")?.scrollIntoView({ block });
  }
}

function marked(name: string, query: string): (Node | string)[] {
  const at = query ? name.toLowerCase().indexOf(query.toLowerCase()) : -1;
  if (at < 0) return [name];
  return [name.slice(0, at), el("mark", "", name.slice(at, at + query.length)), name.slice(at + query.length)];
}
