import {
  action,
  api,
  badge,
  btn,
  el,
  field,
  form,
  grid,
  input,
  mono,
  muted,
  numeric,
  panel,
  row,
  run,
  select,
  stack,
  t,
} from "../tools-host";
import type { Context } from "../context";
import type { Gags, Hit, MapSummary, Render, Tile } from "../types";
import { dirOrderForCount, dmmPixelToTile, dmmTileToPercent } from "../pixel-core";

export async function gags(_ctx: Context, root: HTMLElement, path: string, signal: AbortSignal) {
  const layers = stack();
  const { state, dir, zoom, icon, frame, colors, names, stage, message, random, render } = await gagsParts(path, signal, (list) =>
    layers.replaceChildren(
      ...list.map((l) =>
        row(
          badge(t(l.found ? "detected" : "missing"), l.found ? "ok" : "bad"),
          mono(l.layer_type),
          mono(l.icon_state),
          mono(l.blend_mode),
          mono(l.applied_color),
        )
      ),
    ));
  root.append(
    mono(path),
    el(
      "div",
      "inspector-grid",
      panel(
        "palette",
        field("path", icon),
        grid(
          field("states", state),
          field("dirs", dir),
          field("frames", frame),
          field("zoom", zoom),
        ),
        row(...colors.map((c, i) => field(names[i], c))),
        btn("random", random),
      ),
      panel("preview", stage, message),
    ),
    panel("layers", layers),
  );
  await render();
}

export async function gagsParts(
  path: string, signal: AbortSignal, drawLayers: (layers: Render["layers"]) => void, dirName = (dir: number) => String(dir),
) {
  const config = await api.request<Gags>("atelier/gags/config", {
    query: { path },
    wrap: "config",
    signal,
  });
  const state = select(config.states.map((s) => [s, s || t("blankState")])),
    dir = select(dirOrderForCount(8).map((d) => [String(d), dirName(d)] as const)),
    zoom = select(["4", "8", "12"].map((v) => [v, v + "×"]), "8");
  const icon = input(config.inferred_icon_path ?? ""),
    frame = numeric(0),
    img = el("img", "pixel-image"),
    message = muted("");
  img.alt = t("preview");
  const stage = el("div", "gags-stage", img);
  let w = 32, version = 0;
  function resize() {
    img.style.width = w * Number(zoom.value) + "px";
  }
  const colors = Array.from(
    { length: config.color_slots },
    (_, i) => input(["#d19345", "#f5d6a0", "#65e6d3", "#7099ba"][i % 4], "color"),
  );
  async function render() {
    const n = ++version;
    const r = await api.request<Render>("atelier/gags/render", {
      method: "POST",
      signal,
      wrap: "result",
      body: {
        config_path: path,
        icon_state: state.value,
        dir: Number(dir.value),
        frame: frame.valueAsNumber || 0,
        icon_path: icon.value || undefined,
        colors: colors.map((c) => c.value),
      },
    });
    if (n !== version || signal.aborted) return;
    w = r.width;
    img.src = "data:image/png;base64," + r.png_base64;
    resize();
    message.textContent = r.missing_icon ?? "";
    drawLayers(r.layers);
  }
  for (const c of [state, dir, icon, frame, ...colors]) c.onchange = () => run(render);
  zoom.onchange = resize;
  async function random() {
    for (const c of colors) {
      c.value = "#" + Math.floor(Math.random() * 0x1000000).toString(16).padStart(6, "0");
    }
    await render();
  }
  const names = colors.map((_, i) => t("color") + " " + (config.color_ids[i] ?? i + 1));
  return { state, dir, zoom, icon, frame, colors, names, stage, message, random, render };
}
import { near, type Crop } from "../world/model";
export async function dmm(_ctx: Context, root: HTMLElement, path: string, signal: AbortSignal, build:(r:Crop)=>void) {
  const { level, zoom, info, viewport, detail, legend, search, count, results, crop, load } = dmmParts(path, signal);
  root.append(
    mono(path),
    panel("dmm", row(field("level", level), field("zoom", zoom), info, !api.demo && btn("editRegion",()=>{
      const region = crop();
      if (region) build(region);
    },"primary")), viewport),
    grid(panel("tile", detail), panel("legend", legend)),
    panel("mapSearch", search, count, results),
  );
  await load(1);
}

export function dmmParts(path: string, signal: AbortSignal, loaded?: (summary: MapSummary) => void) {
  const level = select(["1"]),
    zoom = select(["1", "2", "4", "8"].map((v) => [v, v + "×"])),
    legend = stack(),
    info = mono(""),
    detail = stack(muted(t("tileHint"))),
    results = el("div", "hit-list"),
    query = input("", "search");
  const img = el("img", "map-image"),
    pins = el("div", "map-pins"),
    map = el("div", "map-sheet", img, pins),
    viewport = el("div", "map-viewport", map);
  img.draggable = false;
  img.alt = t("dmm");
  viewport.tabIndex = 0;
  let summary: MapSummary,
    selected: { x: number; y: number; z: number } | undefined,
    hits: Hit[] = [],
    mapVersion = 0,
    tileVersion = 0;
  function mark(x: number, y: number, name: string, current: boolean) {
    const pos = dmmTileToPercent(x, y, summary.width, summary.height);
    const b = action("", () => inspect(x, y), "pin" + (current ? " focus" : ""));
    b.style.left = pos.left + "%";
    b.style.top = pos.top + "%";
    b.title = name;
    b.setAttribute("aria-label", name);
    return b;
  }
  function markers() {
    if (!summary) return;
    const z = Number(level.value);
    pins.replaceChildren(
      ...hits.filter((h) => h.z === z).map((h) =>
        mark(h.x, h.y, h.path + " (" + [h.x, h.y, h.z].join(",") + ")", false)
      ),
    );
    if (selected?.z === z) {
      pins.append(
        mark(selected.x, selected.y, t("tile") + " " + [selected.x, selected.y, z].join(","), true),
      );
    }
  }
  async function inspect(x: number, y: number, z = Number(level.value)) {
    const n = ++tileVersion;
    if (z !== Number(level.value)) {
      level.value = String(z);
      await load(z);
    }
    if (n !== tileVersion || signal.aborted) return;
    selected = { x, y, z };
    markers();
    const tile = await api.request<Tile>("atelier/dmm/tile", {
      query: { path, x, y, z },
      signal,
      wrap: "tile",
    });
    if (n !== tileVersion || signal.aborted) return;
    detail.replaceChildren(
      mono("(" + [x, y, z].join(", ") + ") · " + (tile.key ?? "—")),
      ...tile.prefabs.map((p) =>
        el(
          "div",
          "record",
          row(badge(t(p.kind)), mono(p.path)),
          ...(p.vars ?? []).map((v) => mono(v.key + " = " + v.value)),
        )
      ),
    );
  }
  async function load(z: number) {
    const n = ++mapVersion;
    const next = await api.request<MapSummary>("atelier/dmm/summary", {
      query: { path, z },
      wrap: "summary",
      signal,
    });
    if (n !== mapVersion || signal.aborted) return;
    summary = next;
    level.replaceChildren(...summary.z_levels.map((v) => new Option(String(v), String(v))));
    level.value = String(summary.z_level);
    img.src = "data:image/png;base64," + summary.minimap_png_base64;
    info.textContent = summary.width + " × " + summary.height + " · Z " + summary.z_level;
    legend.replaceChildren(...summary.legend.map((l) => {
      const swatch = el("i", "legend-color");
      swatch.style.backgroundColor = l.color;
      return row(swatch, mono(l.label), badge(String(l.count)));
    }));
    markers();
    loaded?.(summary);
  }
  level.onchange = () => {
    tileVersion++;
    selected = undefined;
    detail.replaceChildren(muted(t("tileHint")));
    run(() => load(Number(level.value)));
  };
  zoom.onchange = () => {
    map.style.width = (Number(zoom.value) * 100) + "%";
  };
  let drag: { x: number; y: number; left: number; top: number; moved: boolean } | undefined;
  map.onpointerdown = (e) => {
    if (e.button !== 0 || (e.target as Element).closest("button") || !summary) return;
    map.setPointerCapture(e.pointerId);
    drag = {
      x: e.clientX,
      y: e.clientY,
      left: viewport.scrollLeft,
      top: viewport.scrollTop,
      moved: false,
    };
  };
  map.onpointermove = (e) => {
    if (!drag) return;
    const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
    if (Math.hypot(dx, dy) > 4) drag.moved = true;
    if (drag.moved) {
      viewport.scrollLeft = drag.left - dx;
      viewport.scrollTop = drag.top - dy;
    }
  };
  map.onpointerup = (e) => {
    if (!drag) return;
    const moved = drag.moved;
    drag = undefined;
    if (!moved) {
      const r = map.getBoundingClientRect(),
        p = dmmPixelToTile(
          (e.clientX - r.left) / r.width,
          (e.clientY - r.top) / r.height,
          summary.width,
          summary.height,
        );
      run(() => inspect(p.x, p.y));
    }
  };
  map.onpointercancel = () => {
    drag = undefined;
  };
  viewport.onkeydown = (e) => {
    if (!summary || !["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Enter"].includes(e.key)) {
      return;
    }
    e.preventDefault();
    const x = (selected?.x ?? 1) + Number(e.key === "ArrowRight") - Number(e.key === "ArrowLeft"),
      y = (selected?.y ?? 1) + Number(e.key === "ArrowUp") - Number(e.key === "ArrowDown");
    run(() =>
      inspect(Math.max(1, Math.min(summary.width, x)), Math.max(1, Math.min(summary.height, y)))
    );
  };
  const count = muted("");
  const search = form("search", [field("mapSearch", query)], async () => {
    if (!query.value.trim()) {
      hits = [];
      results.replaceChildren();
      count.textContent = "";
      markers();
      return;
    }
    const r = await api.request<{ matches: Hit[]; total_matches: number; truncated: boolean }>(
      "atelier/dmm/search",
      { query: { path, q: query.value, limit: 200 }, signal, wrap: "result" },
    );
    hits = r.matches;
    count.textContent = t("hits", { n: r.total_matches }) +
      (r.truncated ? " · " + hits.length : "");
    markers();
    results.replaceChildren(
      ...hits.map((h) =>
        action("(" + [h.x, h.y, h.z].join(", ") + ") " + h.path, async () => {
          await inspect(h.x, h.y, h.z);
          pins.querySelector(".focus")?.scrollIntoView({ block: "nearest", inline: "nearest" });
        }, "file-choice")
      ),
    );
  });
  const crop = () =>
    summary && near(path,selected?.x ?? Math.ceil(summary.width/2),selected?.y ?? Math.ceil(summary.height/2),
      summary.z_level,summary.width,summary.height);
  return { level, zoom, info, viewport, map, detail, legend, search, query, count, results, crop, load };
}
