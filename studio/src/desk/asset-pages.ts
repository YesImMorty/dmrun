import type { Context } from "../context";
import { action, api, el, input, run, scoped, t } from "../tools-host";
import { dmmParts, gagsParts } from "../views/inspectors";
import { deskButton } from "./buttons";
import { filesPane } from "./files";
import { pageFrame } from "./page-frame";
import { foldSection } from "./section";

type Kind = "gags" | "dmm";
interface Shown {
  center: HTMLElement;
  side: HTMLElement;
  start: () => Promise<void>;
}

const LISTS = {
  gags: { route: "atelier/gags/list", wrap: "configs", icon: "palette", label: "dk_gags" },
  dmm: { route: "atelier/dmm/list", icon: "region", label: "dk_regions" },
};
const HEX = /^#[\da-f]{6}$/i;

/** GAGS colors and map regions: files on the left, the picture, its properties on the right */
export function assetPage(ctx: Context, kind: Kind) {
  const { signal, root } = ctx, last = ctx.desk?.path;
  let page = scoped(signal), path = last;
  root.classList.add("dk-asset");
  const files = filesPane({ kinds: [{ ...LISTS[kind], open }], signal, demo: true, current: () => path, shown: () => true });
  const left = { id: "files", icon: "folder", label: "dk_files", body: files.root };
  if (last) open(last);
  else show(el("p", "dk-asset-none", t("pg_choose")));

  function open(next: string) {
    page.abort();
    page = scoped(signal);
    path = next;
    ctx.desk?.opened(next);
    files.refresh();
    const { signal: life } = page;
    show(el("p", "dk-asset-none", t("dk_opening", { name: next.split("/").at(-1)! })));
    run(async () => {
      try {
        const { center, side, start } = kind === "gags" ? await colors(next, life) : region(ctx, next, life);
        await start();
        if (!life.aborted) show(center, side);
      } catch (error) {
        if (!life.aborted) show(el("p", "dk-asset-none", (error as Error).message));
      }
    });
  }

  function show(center: HTMLElement, side?: HTMLElement) {
    const { nodes } = pageFrame(page.signal, center, { left, ...(side && { right: { id: "properties", icon: "sliders", label: "pg_properties", body: side } }) });
    root.replaceChildren(...nodes);
  }
}

async function colors(path: string, signal: AbortSignal): Promise<Shown> {
  const rows = el("tbody", ""), known = [1, 2, 4, 8, 5, 6, 9, 10];
  const { state, dir, zoom, icon, frame, colors, names, stage, message, random, render } = await gagsParts(path, signal, (layers) =>
    rows.replaceChildren(...layers.map((layer) => {
      const swatch = el("i", "dk-asset-dot");
      swatch.style.background = layer.applied_color ?? "";
      return el("tr", "", el("td", "", layer.layer_type), el("td", "mono", layer.icon_state), el("td", "", layer.blend_mode),
        el("td", "mono", HEX.test(layer.applied_color ?? "") && swatch, layer.applied_color), el("td", layer.found ? "ok" : "bad", t(layer.found ? "pg_found" : "pg_notFound")));
    })), (value) => known.includes(value) ? t("pg_dir_" + value) : String(value));
  const fields = colors.map((color, i) => {
    const text = input(color.value);
    text.spellcheck = false;
    text.setAttribute("aria-label", names[i]);
    color.className = "dk-swatch";
    color.oninput = () => text.value = color.value;
    text.onchange = () => {
      const value = text.value.trim().replace(/^#?/, "#");
      if (HEX.test(value)) {
        color.value = value;
        run(render);
      }
      text.value = color.value;
    };
    return { row: line(names[i], el("span", "dk-in dk-val", color, text)), sync: () => text.value = color.value };
  });
  const mix = action(t("pg_random"), async () => {
    const done = random();
    for (const { sync } of fields) sync();
    await done;
  }, "dk-btn");
  return {
    start: render,
    center: el("div", "dk-center dk-asset-main", stage, message, el("div", "dk-srv-table dk-asset-layers",
      el("table", "", el("thead", "", el("tr", "", ...["dk_layers", "pg_state", "pg_blend", "color", ""].map((key) => el("th", "", key && t(key))))), rows))),
    side: sections([["pg_colors", [...fields.map(({ row }) => row), mix]],
      ["pg_picture", [line("pg_state", state), line("pg_dir", dir), line("pg_frame", frame), line("zoom", zoom)]],
      ["file", [el("p", "dk-path", path), line("pg_icon", icon)]]]),
  };
}

function region(ctx: Context, path: string, signal: AbortSignal): Shown {
  const fit = el("div", "dk-asset-fit");
  const { level, zoom, info, viewport, map, detail, legend, search, count, results, crop, load, query } = dmmParts(path, signal, ({ width, height }) =>
    fit.style.setProperty("--ratio", String(width / height)));
  query.placeholder = t("mapSearch");
  query.setAttribute("aria-label", query.placeholder);
  viewport.replaceChildren(fit);
  fit.append(map);
  level.setAttribute("aria-label", t("dk_level"));
  zoom.setAttribute("aria-label", t("zoom"));
  const build = !api.demo && deskButton("map", t("pg_openRegion"), () => {
    const wanted = crop();
    if (wanted) ctx.desk!.openMap(wanted);
  }, "dk-btn primary");
  return {
    start: () => load(1),
    center: el("div", "dk-center dk-asset-main", el("div", "dk-asset-bar", el("span", "", t("dk_level")), level, el("span", "", t("zoom")), zoom, info, el("span", "dk-gap"), build), viewport),
    side: sections([["pg_tile", [detail]], ["dk_search", [search, count, results]], ["pg_legend", [legend]]]),
  };
}

function sections(list: [string, HTMLElement[]][]) {
  const desk = api.desk!;
  const state = { sections: () => desk.layout.sections, onSection: (key: string, open: boolean) => desk.saveLayout({ sections: { ...desk.layout.sections, [key]: open } }) };
  return el("div", "dk-pane dk-insp dk-asset-side", el("div", "dk-insp-scroll", ...list.map(([key, nodes]) => foldSection(state, "asset_" + key, t(key), "", () => nodes))));
}

function line(key: string, control: HTMLElement) {
  return el("label", "dk-fl", el("span", "dk-var-name dk-cut", t(key)), control);
}
