import { api, el, input, t } from "../tools-host";
import { icon } from "../desk/icons";
import type { EditorHandle } from "./desk-view";

const LIMIT = 500;
type Kind = "maps" | "sprites";
const ROUTES: Record<Kind, string> = { maps: "atelier/dmm/list", sprites: "atelier/dmi/tree" };

export function filesPane(ed: EditorHandle): { root: HTMLElement; refresh: () => void } {
  const field = input("", "search"), tray = el("div", "dk-tray full"), list = el("div", "dk-files-list");
  const root = el("div", "dk-pane dk-files", el("div", "dk-pane-head", el("label", "dk-in", icon("search", 14), field)), el("div", "dk-pane-head", tray), list);
  let kind: Kind = "maps", timer = 0, asked = 0;

  field.spellcheck = false;
  field.oninput = () => {
    clearTimeout(timer);
    timer = window.setTimeout(load, 160);
  };
  ed.signal.addEventListener("abort", () => clearTimeout(timer), { once: true });
  refresh();
  return { root, refresh };

  function refresh() {
    field.placeholder = t("dk_findFile");
    field.setAttribute("aria-label", field.placeholder);
    tray.replaceChildren(...(["maps", "sprites"] as const).map((name) => {
      const button = el("button", "", t("dk_" + name));
      button.type = "button";
      button.setAttribute("aria-pressed", String(kind === name));
      button.onclick = () => {
        kind = name;
        refresh();
      };
      return button;
    }));
    if (ed.desk.layout.leftTab === "files") void load();
  }

  async function load() {
    const turn = ++asked;
    if (api.demo) {
      list.replaceChildren(el("p", "dk-empty", t("dk_noFiles")));
      return;
    }
    try {
      const files = await api.request<{ path: string }[]>(ROUTES[kind], {
        query: { q: field.value.trim(), limit: LIMIT }, wrap: "files", signal: ed.signal,
      });
      if (turn === asked) list.replaceChildren(...rows(files.map((file) => file.path)));
    } catch (error) {
      if (turn === asked && !ed.signal.aborted) list.replaceChildren(el("p", "dk-empty", (error as Error).message));
    }
  }

  function rows(paths: string[]): HTMLElement[] {
    if (!paths.length) return [el("p", "dk-empty", t("dk_noFiles"))];
    let folder = "";
    const nodes = paths.sort((a, b) => a.localeCompare(b)).flatMap((path) => {
      const at = path.lastIndexOf("/"), parent = path.slice(0, Math.max(0, at));
      const head = parent !== folder ? [el("div", "dk-folder dk-cut", parent || "/")] : [];
      folder = parent;
      const row = el("button", "dk-li dk-li-name", icon(kind === "maps" ? "map" : "image", 14), el("span", "dk-cut", path.slice(at + 1)));
      row.type = "button";
      row.title = path;
      row.onclick = () => kind === "maps" ? ed.act.openMap(path) : ed.desk.openSprite(path);
      if (head[0]) head[0].title = parent;
      return [...head, row];
    });
    if (paths.length >= LIMIT) nodes.push(el("p", "dk-empty", t("dk_filesLimit", { n: LIMIT })));
    return nodes;
  }
}
