import { api, el, input, t } from "../tools-host";
import { icon } from "./icons";

const LIMIT = 500;

export interface FileKind {
  route: string;
  /** The field of the answer that holds the files */
  wrap?: string;
  icon: string;
  label: string;
  open: (path: string) => void;
}
interface Options {
  kinds: FileKind[];
  signal: AbortSignal;
  shown: () => boolean;
  /** The demo has no maps on disk, its sprites are listed like files */
  demo?: boolean;
  current?: () => string | undefined;
  extra?: HTMLElement;
}

export function filesPane({ kinds, signal, shown, demo, current, extra }: Options): { root: HTMLElement; refresh: () => void } {
  const field = input("", "search"), tray = el("div", "dk-tray full"), list = el("div", "dk-files-list");
  const root = el(
    "div", "dk-pane dk-files", el("div", "dk-pane-head", el("label", "dk-in", icon("search", 14), field), extra),
    kinds.length > 1 && el("div", "dk-pane-head", tray), list,
  );
  let kind = kinds[0], timer = 0, asked = 0;

  field.spellcheck = false;
  field.oninput = () => {
    clearTimeout(timer);
    timer = window.setTimeout(load, 160);
  };
  signal.addEventListener("abort", () => clearTimeout(timer), { once: true });
  refresh();
  return { root, refresh };

  function refresh() {
    field.placeholder = t("dk_findFile");
    field.setAttribute("aria-label", field.placeholder);
    tray.replaceChildren(...kinds.map((item) => {
      const button = el("button", "", t(item.label));
      button.type = "button";
      button.setAttribute("aria-pressed", String(kind === item));
      button.onclick = () => {
        kind = item;
        refresh();
      };
      return button;
    }));
    if (shown()) void load();
  }

  async function load() {
    const turn = ++asked;
    if (api.demo && !demo) {
      list.replaceChildren(el("p", "dk-empty", t("dk_noFiles")));
      return;
    }
    try {
      const files = await api.request<{ path: string }[]>(kind.route, {
        query: { q: field.value.trim(), limit: LIMIT }, wrap: kind.wrap ?? "files", signal,
      });
      if (turn === asked) list.replaceChildren(...rows(files.map((file) => file.path)));
      list.querySelector(".on")?.scrollIntoView({ block: "nearest" });
    } catch (error) {
      if (turn === asked && !signal.aborted) list.replaceChildren(el("p", "dk-empty", (error as Error).message));
    }
  }

  function rows(paths: string[]): HTMLElement[] {
    if (!paths.length) return [el("p", "dk-empty", t("dk_noFiles"))];
    let folder = "";
    const nodes = paths.sort((a, b) => a.localeCompare(b)).flatMap((path) => {
      const at = path.lastIndexOf("/"), parent = path.slice(0, Math.max(0, at));
      const head = parent !== folder ? [el("div", "dk-folder dk-cut", parent || "/")] : [];
      folder = parent;
      const { open } = kind;
      const row = el("button", "dk-li dk-li-name" + (path === current?.() ? " on" : ""), icon(kind.icon, 14), el("span", "dk-cut", path.slice(at + 1)));
      row.type = "button";
      row.title = path;
      row.onclick = () => open(path);
      if (head[0]) head[0].title = parent;
      return [...head, row];
    });
    if (paths.length >= LIMIT) nodes.push(el("p", "dk-empty", t("dk_filesLimit", { n: LIMIT })));
    return nodes;
  }
}
