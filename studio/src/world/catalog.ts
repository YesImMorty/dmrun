import { el, field, grid, input, mono, muted, row, select, t } from "../tools-host";
import { tr } from "./copy";
import { dialog } from "./files";
import { fixture, material } from "./model";
import type { ProjectIcons } from "./project-icons";
import { paintIcon } from "./renderer";

const pageSize = 12;

// Open only on demand. Filter plain paths instead of creating one DOM node
// (and potentially decoding one DMI) per type in a complete game project.
export function catalog(
  signal: AbortSignal,
  paths: readonly string[],
  local: ReadonlySet<string>,
  recent: string[],
  icons: ProjectIcons | undefined,
  pick: (path: string) => void,
) {
  const search = input("", "search");
  search.maxLength = 140;
  search.placeholder = tr("catalogHint");
  const category = select([
    ["all", tr("allTypes")],
    ["local", tr("localTypes")],
    ["recent", tr("recent")],
    ["turf", tr("terrain")],
    ["obj", tr("fixtures")],
    ["area", tr("area")],
  ]);
  const list = el("div", "wb-catalog-list");
  const info = mono("");
  info.setAttribute("role", "status");
  const prev = el("button", "", tr("catalogPrev"));
  const next = el("button", "", tr("catalogNext"));
  prev.type = next.type = "button";
  const d = dialog(
    "catalog",
    signal,
    grid(field(t("search"), search), field(tr("catalogFilter"), category)),
    row(prev, info, next),
    list,
    muted(tr("catalogNote")),
  );
  d.classList.add("wb-catalog");
  let results: string[] = [], page = 0, timer = 0;
  const entries = new Map<string, HTMLCanvasElement>();
  const draw = () => {
    for (const [path, canvas] of entries) {
      const sprite = icons?.brush(path);
      if (!sprite) continue;
      const ctx = canvas.getContext("2d")!;
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      ctx.imageSmoothingEnabled = false;
      ctx.drawImage(sprite, 0, 0, canvas.width, canvas.height);
      canvas.dataset.preview = "dmi";
      entries.delete(path);
    }
  };
  const unwatch = icons?.watch(draw);
  d.addEventListener("close", () => {
    clearTimeout(timer);
    unwatch?.();
  }, { once: true });
  function choose(path: string) {
    if (!d.open || signal.aborted) return;
    d.close();
    const i = recent.indexOf(path);
    if (i >= 0) recent.splice(i, 1);
    recent.unshift(path);
    recent.length = Math.min(24, recent.length);
    pick(path);
  }
  function render(n: number) {
    const last = Math.max(0, Math.ceil(results.length / pageSize) - 1);
    page = Math.min(last, Math.max(0, n));
    info.textContent = (page + 1) + " / " + (last + 1) + " · " + results.length;
    prev.disabled = page === 0;
    next.disabled = page === last;
    entries.clear();
    list.replaceChildren();
    for (const path of results.slice(page * pageSize, (page + 1) * pageSize)) {
      const icon = el("canvas");
      icon.setAttribute("aria-hidden", "true");
      paintIcon(
        icon,
        path.startsWith("/turf") ? material(path) : path.startsWith("/area") ? "floor" : fixture(path),
      );
      entries.set(path, icon);
      const name = path.split("/").at(-1)!.replaceAll("_", " ");
      const label = el("span", "", el("strong", "", name), mono(path));
      const b = el("button", "wb-catalog-tile", icon, label);
      b.type = "button";
      b.title = path;
      b.dataset.path = path;
      b.onclick = () => choose(path);
      list.append(b);
    }
    if (!results.length) list.append(muted(tr("noMatchingTypes")));
    draw();
  }
  function filter() {
    clearTimeout(timer);
    if (!d.open || signal.aborted) return;
    const terms = search.value.toLowerCase().trim().split(/\s+/);
    const group = category.value;
    results = (group === "recent" ? recent : paths).filter((path) => {
      if (group === "local" && !local.has(path)) return false;
      if (
        group !== "local" && group !== "all" && group !== "recent" &&
        !(path === "/" + group || path.startsWith("/" + group + "/"))
      ) return false;
      const lower = path.toLowerCase();
      return terms.every((term) => lower.includes(term));
    });
    render(0);
  }
  prev.onclick = () => render(page - 1);
  next.onclick = () => render(page + 1);
  category.onchange = filter;
  search.oninput = () => {
    clearTimeout(timer);
    timer = window.setTimeout(filter, 120);
  };
  search.onkeydown = (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    // WebKit consumes Escape in search fields even after they are empty.
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (search.value) {
        search.value = "";
        filter();
      } else d.close();
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      filter();
      if (results.length === 1) choose(results[0]);
      else list.querySelector("button")?.focus();
    }
  };
  filter();
  search.focus();
}
