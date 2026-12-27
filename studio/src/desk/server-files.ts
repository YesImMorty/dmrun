import type { Context } from "../context";
import { el, input, run, t } from "../tools-host";
import { byteSize } from "../replays";
import {
  configActions, configEditor, configNames, configTree, type ConfigTree, isEmpty, linkNotice, removable,
} from "../views/config-files";
import { backupsPart } from "../views/live-ops";
import { icon } from "./icons";
import { again, bar, iconAction } from "./server-bar";
import type { ServerEdits } from "./server-settings";

interface FilesOptions {
  ctx: Context;
  path: string;
  edits: ServerEdits;
  onCount: (tree: ConfigTree) => void;
}

export function filesPane({ ctx, path, edits, onCount }: FilesOptions) {
  const { can, signal } = ctx, drafts = edits.files;
  const names = el("div", "dk-list"), editor = el("div", "dk-srv-editor"), search = input("", "search");
  const heading = el("div", "dk-srv-file"), content = el("div", "dk-srv-file-body"), tools = el("span", "dk-row");
  const backups = backupsPart(path, signal, can("edit_configs"), () => {}, () => refresh());
  const unfolded = new Set(["config"]);
  let tree: ConfigTree = { files: [], folders: [] }, open = "", act = configActions(path, signal, tree, drafts, refresh);
  let load: (file: string) => Promise<void>, form: HTMLElement;

  search.placeholder = t("srv_filter");
  search.setAttribute("aria-label", search.placeholder);
  search.oninput = redraw;
  editor.append(heading, content);
  const root = el("div", "dk-srv-pane dk-srv-files",
    el("section", "dk-srv-col",
      bar("srv_tab_files", tools),
      el("label", "dk-in dk-srv-find", icon("search", 14), search), names,
      bar("srv_backups", again(backups.refresh)), backups.list),
    editor);
  run(() => refresh());
  return { root, redraw };

  async function refresh(next?: string) {
    const fresh = await configTree(path, signal);
    if (signal.aborted) return;
    tree = fresh;
    act = configActions(path, signal, tree, drafts, async (name) => {
      await refresh(name);
      await backups.refresh();
    });
    ({ body: form, load } = configEditor(ctx, path, tree.files, signal, drafts, () => run(() => backups.refresh())));
    onCount(tree);
    const files = configNames(tree), wanted = next?.replace(/\/$/, "") || open;
    open = tree.undeclared_link !== undefined && !wanted ? "" : files.includes(wanted) || tree.folders.includes(wanted) ? wanted
      : files.find((name) => drafts.has(name)) ?? files.find((name) => name === "config/config.txt") ?? files[0];
    reveal(open);
    const edit = can("edit_configs") && tree.undeclared_link === undefined;
    tools.replaceChildren(...edit ? [
      iconAction("file", "cfg_newFile", () => act.newFile(folder())),
      iconAction("folder", "cfg_newFolder", () => act.newFolder(folder())),
      iconAction("upload", "cfg_upload", () => act.upload(folder())),
    ] : [], again(() => refresh()));
    redraw();
    await show();
  }

  function redraw() {
    const query = search.value.trim().toLowerCase();
    names.replaceChildren(...query
      ? configNames(tree).filter((name) => name.toLowerCase().includes(query)).map((name) => fileRow(name, 0, name))
      : level("", 0));
  }

  function level(parent: string, depth: number): HTMLElement[] {
    const inside = (name: string) => name.replace(/\/?[^/]*$/, "") === parent;
    const folders = parent || tree.undeclared_link !== undefined ? tree.folders.filter(inside) : ["config"];
    return [
      ...folders.flatMap((name) => [folderRow(name, depth), ...unfolded.has(name) ? level(name, depth + 1) : []]),
      ...configNames(tree).filter(inside).sort((a, b) => a.localeCompare(b)).map((name) => fileRow(name, depth)),
    ];
  }

  function folderRow(name: string, depth: number) {
    const shown = unfolded.has(name), item = line(name, depth, name, icon(shown ? "down" : "right", 12), icon(shown ? "open" : "folder", 14));
    item.setAttribute("aria-expanded", String(shown));
    item.onclick = () => {
      if (!unfolded.delete(name)) unfolded.add(name);
      choose(name);
    };
    return item;
  }

  function fileRow(name: string, depth: number, label = name) {
    const there = tree.files.some((file) => file.path === name && file.exists !== false);
    const item = line(name, depth, label, el("span", "dk-srv-nofold"), icon("file", 14));
    if (drafts.has(name)) item.append(icon("pick", 12));
    else if (!there) item.append(el("span", "dk-note", t("srv_notThere")));
    item.onclick = () => choose(name);
    return item;
  }

  function line(name: string, depth: number, label: string, ...icons: Node[]) {
    const text = label === name && !search.value.trim() ? name.split("/").pop()! : label;
    const item = el("button", "dk-li dk-file" + (name === open ? " on" : ""), ...icons, el("span", "dk-cut", text));
    item.type = "button";
    item.title = name;
    item.style.paddingLeft = 6 + depth * 14 + "px";
    item.setAttribute("aria-current", String(name === open));
    return item;
  }

  function choose(name: string) {
    open = name;
    const at = [...names.children].indexOf(document.activeElement!);
    redraw();
    if (at >= 0) names.querySelector<HTMLElement>(".on")?.focus();
    run(show);
  }

  async function show() {
    const file = tree.files.find((item) => item.path === open), isFolder = isDir(open);
    const edit = can("edit_configs") && tree.undeclared_link === undefined, empty = isFolder && isEmpty(tree, open);
    const size = file?.exists !== false && file?.size_bytes !== undefined && byteSize(file.size_bytes);
    heading.replaceChildren(el("b", "dk-cut", open), ...[
      size && el("span", "dk-note", size),
      file?.exists && iconAction("download", "cfg_download", () => act.download(open)),
      edit && removable(file, can("manage_access")) && iconAction("trash", "cfg_delete", () => act.remove(open)),
      edit && empty && open !== "config" && iconAction("trash", "cfg_delete", () => act.removeFolder(open)),
    ].filter((item) => item instanceof HTMLElement));
    const notice = linkNotice(ctx, path, tree, signal, () => refresh("config/config.txt"));
    if (!open) {
      heading.replaceChildren();
      content.replaceChildren(...notice ? [notice] : []);
      return;
    }
    content.replaceChildren(...notice ? [notice] : [], isFolder ? el("p", "dk-note", t(empty ? "cfg_folderEmpty" : "cfg_folderFull")) : form);
    if (!isFolder) await load(open);
  }

  function reveal(name: string) {
    const parts = name.split("/");
    for (let n = 1; n < parts.length; n++) unfolded.add(parts.slice(0, n).join("/"));
  }

  function isDir(name: string) {
    return name === "config" || tree.folders.includes(name);
  }

  function folder() {
    return isDir(open) ? open : open.includes("/") ? open.replace(/\/[^/]*$/, "") : "config";
  }
}
