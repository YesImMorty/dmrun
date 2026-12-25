import { confirmModal, t, toast } from "../tools-host";
import { keyLabel, type KeyPreset } from "../desk/keys";
import type { MenuItem } from "../desk/menu";
import { deskThumb } from "./desk-look";
import type { EditorHandle } from "./desk-view";
import { isPrefabLocked, isPrefabVisible } from "./layers";
import { clonePrefab, rotatePrefabCW } from "./map-doc";
import type { PrefabDto } from "./project-types";

export function topIndex(ed: EditorHandle, x: number, y: number): number {
  const { doc, filter, index } = ed.state();
  const stack = doc.getStack(x, y) ?? [];
  const seen = (item: PrefabDto) => isPrefabVisible(item, filter, index?.types[item.path]);
  const object = stack.map((item) => item.kind !== "turf" && item.kind !== "area" && seen(item)).lastIndexOf(true);
  return object >= 0 ? object : Math.max(0, stack.findIndex((item) => item.kind === "turf"));
}

export function objectMenu(ed: EditorHandle, x: number, y: number, at: number): MenuItem[] {
  const { doc, index, clipboard, brush, filter } = ed.state();
  const stack = doc.getStack(x, y), prefab = stack?.[at];
  if (!stack || !prefab) return [];
  const meta = index?.types[prefab.path], keys = ed.desk.keys;
  const ground = prefab.kind === "turf" || prefab.kind === "area";
  const order = stack.map((_, i) => i).filter((i) => stack[i].kind !== "turf" && stack[i].kind !== "area");
  const locked = isPrefabLocked(prefab, filter, meta);
  const icon = /^'(.*)'$/.exec(prefab.vars.find((item) => item.key === "icon")?.value.trim() ?? "")?.[1] ?? meta?.icon;
  const done = (changed: boolean, selected = at) => {
    if (!changed) return;
    ed.inspector.select(selected);
    ed.act.mutated();
  };
  return [
    { label: t("dk_useAsBrush"), icon: "pick", key: keyLabel(keys, "pick"), run: () => ed.act.setBrush(prefab) },
    { label: t("dk_copyTile"), icon: "copy", key: keyLabel(keys, "copy"), run: () => ed.act.copyTile(x, y) },
    { label: t("dk_paste"), icon: "paste", off: !clipboard, run: () => ed.act.pasteAt(x, y) },
    { label: t("dk_duplicate"), icon: "duplicate", off: locked || ground, run: () => !locked && done(doc.duplicateStackItem(x, y, at), at + 1) },
    {
      label: t("dk_delete"), icon: "trash", key: "Del",
      off: locked || (ground && stack.filter((item) => item.kind === prefab.kind).length < 2),
      run: () => !locked && done(doc.deleteStackItem(x, y, at), Math.max(0, at - 1)),
    },
    { line: true },
    { label: t("dk_moveUp"), icon: "up", off: locked || ground || at === order.at(-1), run: () => !locked && done(doc.reorderStack(x, y, at, at + 1), at + 1) },
    { label: t("dk_moveDown"), icon: "arrowDown", off: locked || ground || at === order[0], run: () => !locked && done(doc.reorderStack(x, y, at, at - 1), at - 1) },
    {
      label: t("dk_rotate"), icon: "rotate", off: locked, run: () => {
        if (locked) return;
        const next = stack.map(clonePrefab);
        next[at] = rotatePrefabCW(prefab, index);
        done(doc.setTileStack(x, y, next));
      },
    },
    { label: t("dk_clean"), icon: "clean", off: locked || !prefab.vars.length, run: () => !locked && void clean(ed, x, y, [at]) },
    { line: true },
    { label: t("dk_findAll"), icon: "search", run: () => ed.act.findAll(prefab.path) },
    {
      label: t("dk_replaceAll"), icon: "replace",
      off: locked || brush.kind !== prefab.kind || Boolean(ed.state().stamp),
      run: () => !locked && void replaceAll(ed, prefab.path, brush),
    },
    { label: t("dk_showInTypes"), icon: "tree", run: () => ed.act.showInTypes(prefab.path) },
    { label: t("dk_openIcon"), icon: "image", off: !icon, run: () => icon && ed.desk.openSprite(icon) },
    { line: true },
    { label: t("dk_saveTile"), icon: "blocks", run: () => ed.act.saveTile(x, y) },
  ];
}

export function objectTitle(ed: EditorHandle, x: number, y: number, at: number): MenuItem {
  const { doc, index } = ed.state();
  const prefab = doc.getStack(x, y)?.[at];
  if (!prefab) return { label: "" };
  return { label: index?.types[prefab.path]?.name || prefab.path.split("/").at(-1), icon: deskThumb(ed.atlas, prefab) };
}

export function tileMenu(ed: EditorHandle, x: number, y: number): MenuItem[] {
  const { doc, clipboard, filter, index } = ed.state();
  const stack = doc.getStack(x, y) ?? [];
  const hasUnlocked = stack.some((item) => !isPrefabLocked(item, filter, index?.types[item.path]));
  return [
    { label: t("dk_tileAsBrush"), icon: "pick", run: () => ed.act.stampTile(x, y) },
    { label: t("dk_copyTile"), icon: "copy", key: keyLabel(ed.desk.keys, "copy"), run: () => ed.act.copyTile(x, y) },
    { label: t("dk_paste"), icon: "paste", off: !clipboard, run: () => ed.act.pasteAt(x, y) },
    { label: t("dk_saveTile"), icon: "blocks", run: () => ed.act.saveTile(x, y) },
    { line: true },
    { label: t("dk_cleanTile"), icon: "clean", off: !hasUnlocked, run: () => void clean(ed, x, y, stack.map((_, i) => i)) },
  ];
}

async function clean(ed: EditorHandle, x: number, y: number, picked: number[]): Promise<void> {
  const { doc, filter, index } = ed.state();
  const stack = doc.getStack(x, y);
  if (!stack) return;
  const unlocked = picked.filter((i) => stack[i] && !isPrefabLocked(stack[i], filter, index?.types[stack[i].path]));
  if (!unlocked.length) return;
  const defaults = await ed.inspector.defaultsFor(unlocked.map((i) => stack[i].path));
  if (ed.state().doc !== doc || doc.getStack(x, y) !== stack) return;
  let removed = 0;
  doc.beginBatch("clean");
  for (const i of unlocked) removed += doc.sanitizePrefab(x, y, i, defaults(stack[i].path) ?? {});
  doc.commitBatch();
  if (removed) ed.act.mutated();
  toast(ed.tr(removed ? "sanitizedCount" : "sanitizeNone").replace("{n}", String(removed)));
}

export const copiedNote = (keys: KeyPreset, w: number, h: number): string => t("dk_copied", {
  w, h, paste: keyLabel(keys, "paste"), rotate: keyLabel(keys, "rotate"), mirrorH: keyLabel(keys, "mirrorH"), mirrorV: keyLabel(keys, "mirrorV"),
});

async function replaceAll(ed: EditorHandle, path: string, brush: PrefabDto): Promise<void> {
  const { doc } = ed.state(), z = doc.z;
  const count = doc.countPath(path);
  const question = t("dk_replaceAllAsk", { n: count, from: shortName(path), to: shortName(brush.path) });
  if (!(await confirmModal(question, { title: t("dk_replaceAll"), confirmLabel: t("dk_replace"), signal: ed.signal }))) return;
  if (ed.state().doc !== doc || doc.z !== z) return;
  const replaced = doc.replacePath(path, brush);
  if (replaced) ed.act.mutated();
  toast(t("dk_replaced", { n: replaced }));
}

const shortName = (path: string): string => path.split("/").slice(-2).join("/");
