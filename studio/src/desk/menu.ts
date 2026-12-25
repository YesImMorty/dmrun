import { icon } from "./icons";

export interface MenuItem {
  label?: string;
  icon?: string | HTMLElement;
  note?: string;
  key?: string;
  run?: () => unknown;
  off?: boolean;
  on?: boolean;
  head?: boolean;
  line?: boolean;
}
type Place = HTMLElement | { x: number; y: number };
interface MenuOptions {
  search?: string;
  title?: MenuItem;
  end?: boolean;
  width?: number;
  empty?: string;
}
export interface MenuHandle {
  close(): void;
  refresh(): void;
}

export function openMenu(at: Place, items: MenuItem[] | ((query: string) => MenuItem[]), options: MenuOptions = {}): MenuHandle {
  const list = node("div", "dk-menu-list");
  list.setAttribute("role", "menu");
  const root = node("div", "dk-menu");
  if (options.width) root.style.width = `${options.width}px`;
  let query = "", active = -1;
  let rows: { item: MenuItem; row: HTMLButtonElement }[] = [];

  if (options.search) {
    const field = node("label", "dk-in"), input = document.createElement("input");
    input.type = "search";
    input.placeholder = options.search;
    input.setAttribute("aria-label", options.search);
    input.spellcheck = false;
    input.oninput = () => {
      query = input.value;
      refresh();
    };
    field.append(icon("search", 14), input);
    root.append(field);
  } else {
    root.tabIndex = -1;
  }
  root.append(list);

  root.addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "ArrowDown") mark(active + 1);
    else if (e.key === "ArrowUp") mark(active - 1);
    else if (e.key === "Enter") choose(rows[active]?.item);
    else if (e.key === "Tab") close();
    else return;
    e.preventDefault();
  });

  function refresh() {
    const wanted = query.trim().toLowerCase();
    const all = typeof items === "function" ? items(query.trim()) : items;
    const shown = wanted && typeof items !== "function"
      ? all.filter((item) => item.run && item.label?.toLowerCase().includes(wanted))
      : all;
    rows = [];
    const nodes = shown.map(draw);
    if (options.title && !wanted) nodes.unshift(draw(options.title), node("hr"));
    if (!shown.length) nodes.push(node("div", "dk-menu-empty", options.empty ?? ""));
    list.replaceChildren(...nodes);
    active = -1;
    if (options.search || wanted) mark(0);
    place();
  }

  function draw(item: MenuItem): HTMLElement {
    if (item.line) return node("hr");
    const picture = item.on ? icon("check") : typeof item.icon === "string" ? icon(item.icon) : item.icon ?? node("span");
    if (item.head || !item.run) return node("div", item.head ? "dk-menu-head" : "dk-menu-title", picture, node("span", "dk-cut", item.label ?? ""));
    const row = node("button", "dk-mi", picture, node("span", "dk-cut", item.label ?? ""));
    if (item.note) row.append(node("span", "dk-note", item.note));
    if (item.key) row.append(node("kbd", "", item.key));
    row.type = "button";
    row.setAttribute("role", item.on === undefined ? "menuitem" : "menuitemradio");
    if (item.on !== undefined) row.setAttribute("aria-checked", String(item.on));
    if (item.note) row.title = `${item.label} ${item.note}`;
    row.disabled = Boolean(item.off);
    row.onclick = () => choose(item);
    if (!item.off) {
      const index = rows.push({ item, row }) - 1;
      row.onpointermove = () => active !== index && mark(index, false);
    }
    return row;
  }

  function mark(next: number, scroll = true) {
    if (!rows.length) return;
    rows[active]?.row.classList.remove("on");
    active = (next + rows.length) % rows.length;
    rows[active].row.classList.add("on");
    if (scroll) rows[active].row.scrollIntoView?.({ block: "nearest" });
  }

  function choose(item?: MenuItem) {
    if (!item?.run || item.off) return;
    close();
    item.run();
  }

  const place = () => position(root, at, options.end);
  const close = showPopover(root, at);
  refresh();
  (root.querySelector("input") ?? root).focus({ preventScroll: true });
  return { close, refresh: () => root.isConnected && refresh() };
}

export function openPanel(at: HTMLElement, content: HTMLElement): () => void {
  const root = node("div", "dk-menu dk-panel", content);
  root.tabIndex = -1;
  const close = showPopover(root, at);
  position(root, at, true);
  root.focus({ preventScroll: true });
  return close;
}

let closeOpen: (() => void) | undefined;
export const closeMenus = () => closeOpen?.();
let lastAnchor: Place | undefined;

function showPopover(root: HTMLElement, at: Place): () => void {
  closeOpen?.();
  const back = document.activeElement;
  const life = new AbortController();
  const close = () => {
    if (life.signal.aborted) return;
    life.abort();
    const inside = root.contains(document.activeElement);
    root.remove();
    closeOpen = undefined;
    if (at instanceof HTMLElement) at.setAttribute("aria-expanded", "false");
    if (inside && back instanceof HTMLElement && back.isConnected) back.focus({ preventScroll: true });
  };
  closeOpen = close;
  if (at instanceof HTMLElement) at.setAttribute("aria-expanded", "true");
  document.body.append(root);
  const { signal } = life;
  document.addEventListener("pointerdown", (e) => {
    const target = e.target as Element;
    if (root.contains(target) || target.closest?.(".dm-cselect-menu")) return;
    lastAnchor = at instanceof HTMLElement && at.contains(target) ? at : undefined;
    close();
  }, { capture: true, signal });
  window.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopImmediatePropagation();
    close();
  }, { capture: true, signal });
  window.addEventListener("resize", close, { signal });
  window.addEventListener("blur", close, { signal });
  return close;
}

// A click on the button of an open menu closes it and must not open it again
export function toggles(button: HTMLElement, open: () => void) {
  button.setAttribute("aria-haspopup", "true");
  button.addEventListener("click", () => {
    const again = lastAnchor === button;
    lastAnchor = undefined;
    if (!again) open();
  });
}

function position(root: HTMLElement, at: Place, end = false) {
  const { width, height } = root.getBoundingClientRect();
  let x: number, y: number, flip: number;
  if (at instanceof HTMLElement) {
    const box = at.getBoundingClientRect();
    x = end ? box.right - width : box.left;
    y = box.bottom + 4;
    flip = box.top - 4 - height;
  } else {
    x = at.x;
    y = at.y;
    flip = innerHeight - height - 6;
  }
  if (y + height > innerHeight - 6) y = Math.max(6, flip);
  root.style.left = `${Math.max(6, Math.min(x, innerWidth - width - 6))}px`;
  root.style.top = `${y}px`;
}

function node<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", ...children: (Node | string)[]) {
  const item = document.createElement(tag);
  if (cls) item.className = cls;
  item.append(...children);
  return item;
}
