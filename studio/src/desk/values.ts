import { el, input, t } from "../tools-host";
import { parseHexColor } from "../world/inspector";
import { dmText, readText } from "../world/dm-text";
import { deskIcon } from "./buttons";
import { openMenu, toggles } from "./menu";

const DIRS: [number, string][] = [[1, "up"], [2, "arrowDown"], [4, "arrowRight"], [8, "arrowLeft"]];
const DIAGONALS: [number, string][] = [[5, "NE"], [6, "SE"], [9, "NW"], [10, "SW"]];
type Save = (value: string | null) => void;

/** One line of a list of variables */
export function valueLine(name: string, control: HTMLElement, changed: boolean, from?: string): HTMLElement {
  const label = el("span", "dk-var-name dk-cut", name);
  label.title = from ? `${name}, ${from}` : name;
  return el("div", "dk-fl" + (changed ? " ch" : ""), label, control);
}

export function longText(name: string, text: string, changed: boolean, save: Save, reset?: HTMLElement, from?: string): HTMLElement {
  const area = el("textarea", "");
  area.value = text;
  area.rows = Math.min(6, Math.ceil(text.length / 36));
  area.spellcheck = false;
  area.dataset.var = name;
  area.onchange = () => save(dmText(area.value));
  const label = el("span", "dk-var-name", name);
  if (from) label.title = `${name}, ${from}`;
  return el("div", "dk-long" + (changed ? " ch" : ""), label, reset ?? null, area);
}

export const isLongText = (text: string | undefined): text is string => text !== undefined && text.length > 34;

/** The control for a value as DM writes it, `type` when the declaration is known */
export function valueControl(name: string, value: string, type: string | undefined, save: Save): HTMLElement {
  if (name === "dir" || type === "dir") return direction(name, value, save);
  if (type === "bool" && /^(?:0|1|true|false)$/i.test(value.trim())) return checkbox(name, value, save);
  if (name === "color" || type === "color") return color(name, value, save);
  const text = readText(value) !== undefined || (type === "text" && value.trim() === "null");
  if (text) return plainValue(name, value, save, "T", "text");
  if (/^-?[\d.]+(?:e[+-]?\d+)?$/i.test(value.trim()) || type === "number") return plainValue(name, value, save, "f", "num");
  if (type === "path" || /^\/\w/.test(value)) return plainValue(name, value, save, "/", "path");
  if (type === "list" || /^list[([]/.test(value)) return plainValue(name, value, save, "[ ]", "list");
  return plainValue(name, value, save);
}

export function plainValue(name: string, value: string, save: Save, chip = "", tone = ""): HTMLElement {
  const text = readText(value), isText = text !== undefined || tone === "text";
  const field = input(text ?? (tone === "text" ? "" : value), "text");
  field.spellcheck = false;
  field.dataset.var = name;
  field.title = value;
  if (tone === "text" && text === undefined) field.placeholder = "null";
  field.onchange = () => {
    const raw = field.value.trim();
    if (isText) save(raw || text !== undefined ? dmText(field.value) : null);
    else save(raw || null);
  };
  return el("label", "dk-in dk-val", chip ? el("span", `dk-chip t-${tone}`, chip) : null, field);
}

function direction(name: string, value: string, save: Save): HTMLElement {
  const current = Number(value), tray = el("div", "dk-tray full");
  for (const [dir, picture] of DIRS) {
    const button = deskIcon(picture, `${name} ${dir}`, () => save(String(dir)));
    button.setAttribute("aria-pressed", String(current === dir));
    tray.append(button);
  }
  const more = deskIcon("more", t("dk_otherDirs"));
  const diagonal = DIAGONALS.find(([dir]) => dir === current);
  if (diagonal) more.replaceChildren(diagonal[1]);
  more.setAttribute("aria-pressed", String(Boolean(diagonal)));
  toggles(more, () => openMenu(more, DIAGONALS.map(([dir, label]) => ({
    label: `${label}, ${dir}`, on: dir === current, run: () => save(String(dir)),
  })), { end: true, width: 120 }));
  tray.append(more);
  return tray;
}

function checkbox(name: string, value: string, save: Save): HTMLElement {
  const box = input("", "checkbox");
  box.checked = /^(?:1|true)$/i.test(value.trim());
  box.className = "dk-check";
  box.dataset.var = name;
  box.setAttribute("aria-label", name);
  box.onchange = () => save(box.checked ? "1" : "0");
  return box;
}

function color(name: string, value: string, save: Save): HTMLElement {
  const swatch = input(parseHexColor(value), "color");
  swatch.className = "dk-swatch";
  swatch.setAttribute("aria-label", name);
  swatch.onchange = () => save(`"${swatch.value}"`);
  const field = plainValue(name, value, save, "", "text");
  field.prepend(swatch);
  return field;
}
