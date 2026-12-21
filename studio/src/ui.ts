import { t } from "./i18n.ts";
import { enhanceSelect, installCustomSelectObserver } from "./custom-select.ts";
export { enhanceSelect, installCustomSelectObserver };
export type Child = Node | string | number | null | undefined | false;
export function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", ...children: Child[]) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  for (const child of children) {
    if (child !== null && child !== undefined && child !== false) {
      node.append(child instanceof Node ? child : String(child));
    }
  }
  return node;
}
export function svg<K extends keyof SVGElementTagNameMap>(
  tag: K, attributes: Record<string, string>, ...children: SVGElement[]
) {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const key in attributes) node.setAttribute(key, attributes[key]);
  node.append(...children);
  return node;
}
export const row = (...items: Child[]) => el("div", "row", ...items);
export const stack = (...items: Child[]) => el("div", "stack", ...items);
export const mono = (value: unknown) => el("span", "mono", String(value ?? "—"));
export const muted = (text: string) => el("small", "muted", text);
export const badge = (text: string, tone = "") => el("span", "badge " + tone, text);
export const panel = (key: string, ...items: Child[]) =>
  el("section", "panel stack", key ? el("h3", "", t(key)) : false, ...items);
export function disclosure(label: string, open: boolean, ...items: Child[]) {
  const d = el("details", "disclosure", el("summary", "", label), el("div", "disclosure-body stack", ...items));
  d.open = open;
  return d;
}
export function toast(message: string, error = false) {
  const item = el("div", "toast " + (error ? "bad" : ""), message);
  item.setAttribute("role", error ? "alert" : "status");
  document.getElementById("toasts")?.append(item);
  setTimeout(() => item.remove(), 5500);
}
export function report(error: unknown) {
  if (error instanceof DOMException && error.name === "AbortError") return;
  toast(error instanceof Error ? error.message : String(error), true);
}
type Action = () => unknown;
export function run(action: Action) {
  Promise.resolve().then(action).catch(report);
}
export function action(label: string, callback: Action, cls = "") {
  const b = el("button", cls, label);
  b.type = "button";
  b.onclick = async () => {
    if (b.disabled) return;
    b.disabled = true;
    try {
      await callback();
    } catch (error) {
      report(error);
    } finally {
      b.disabled = false;
    }
  };
  return b;
}
export const btn = (key: string, callback: Action, cls = "") => action(t(key), callback, cls);
export function input(value = "", type = "text") {
  const n = el("input");
  n.type = type;
  n.value = value;
  return n;
}
export function numeric(value: number | string, min = 0, max?: number) {
  const n = input(String(value), "number");
  n.min = String(min);
  if (max !== undefined) n.max = String(max);
  return n;
}
export function area(value: string) {
  const n = el("textarea", "mono");
  n.value = value;
  n.spellcheck = false;
  return n;
}
export function select(items: readonly (string | readonly [string, string])[], value?: string) {
  const n = el("select");
  for (const opt of items) {
    const [v, label] = typeof opt === "string" ? [opt, t(opt)] : opt;
    n.add(new Option(label, v));
  }
  if (value !== undefined) n.value = value;
  enhanceSelect(n);
  return n;
}
export function field(key: string, control: HTMLElement) {
  return el("label", "field", el("span", "", t(key)), control);
}
export function toggle(key: string, value: boolean, onChange?: (checked: boolean) => void) {
  const n = input("", "checkbox");
  n.checked = value;
  n.onchange = () => onChange?.(n.checked);
  return el("label", "check", n, t(key));
}
export function modal(key: string, ...children: Child[]) {
  const d = el("dialog", "dialog");
  const title = el("h2", "", t(key));
  title.id = "dialog-" + (++dialogId);
  d.setAttribute("aria-labelledby", title.id);
  d.append(
    el("div", "dialog-head", title, iconButton("×", "close", () => d.close())),
    ...children.filter((x): x is Node | string => x instanceof Node || typeof x === "string"),
  );
  d.onclose = () => d.remove();
  document.body.append(d);
  d.showModal();
  return d;
}
let dialogId = 0;
export function iconButton(symbol: string, key: string, callback: Action) {
  const b = action(symbol, callback, "icon");
  b.title = t(key);
  b.setAttribute("aria-label", t(key));
  return b;
}
export async function copy(value: string, scope?: HTMLElement) {
  if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(value);
  else {
    const area = el("textarea");
    area.value = value;
    // A modal makes controls attached to the rest of the document inert.
    // Some browsers return true for copy even with no selection at all.
    const previous = document.activeElement;
    area.readOnly = true;
    area.style.cssText = "position:fixed;inset:0;opacity:0;pointer-events:none";
    (scope ?? previous?.closest("dialog[open]") ?? document.body).append(area);
    try {
      area.focus({ preventScroll: true });
      area.select();
      if (document.activeElement !== area || area.selectionStart !== 0 ||
        area.selectionEnd !== area.value.length || !document.execCommand("copy")) {
        throw Error(t("error"));
      }
    } finally {
      area.remove();
      if (previous instanceof HTMLElement) previous.focus({ preventScroll: true });
    }
  }
  toast(t("copied"));
}
export function form(key: string, controls: Child[], submit: () => Promise<void> | void) {
  const b = el("button", "primary", t(key));
  b.type = "submit";
  const f = el("form", "stack", ...controls, el("div", "actions", b));
  f.onsubmit = async (e) => {
    e.preventDefault();
    if (b.disabled) return;
    b.disabled = true;
    try {
      await submit();
    } catch (error) {
      report(error);
    } finally {
      b.disabled = false;
    }
  };
  return f;
}
export function segment(items: string[], current: string, change: (key: string) => void) {
  return el(
    "div",
    "segments",
    ...items.map((key) => {
      const b = btn(key, () => change(key), current === key ? "selected" : "");
      b.setAttribute("aria-pressed", String(key === current));
      return b;
    }),
  );
}
export const grid = (...items: Child[]) => el("div", "form-grid", ...items);
export function poll(signal: AbortSignal, ms: number, task: () => Promise<unknown>) {
  if (signal.aborted) return;
  let busy = false;
  const id = setInterval(async () => {
    if (busy || document.hidden) return;
    busy = true;
    try {
      await task();
    } catch (e) {
      report(e);
    } finally {
      busy = false;
    }
  }, ms);
  signal.addEventListener("abort", () => clearInterval(id), { once: true });
}
export function scoped(parent: AbortSignal) {
  const child = new AbortController();
  const abort = () => child.abort();
  if (parent.aborted) abort();
  else parent.addEventListener("abort", abort, { once: true, signal: child.signal });
  return child;
}
