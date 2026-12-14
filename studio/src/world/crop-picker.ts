import { el, field, grid, muted, numeric, row, select } from "../tools-host";
import type { MapSummary } from "../types";
import { type Crop, near } from "./model";
import { tr } from "./copy";

// DMM coordinates designate the south-west corner. The preview is north-up.
// Keep the numeric controls usable even when the image has not decoded.
export function cropPicker(changeLevel: (level: number) => void, onEdit: () => void) {
  const x = numeric(1, 1), y = numeric(1, 1), z = select([]);
  const w = numeric(35, 1, 128), h = numeric(23, 1, 128);
  const meta = muted(""), hint = muted(tr("chooseRegion"));
  const img = el("img");
  img.alt = "";
  img.draggable = false;
  const frame = el("span", "wb-crop-rect");
  const map = el("button", "wb-minimap", img, frame);
  map.type = "button";
  map.setAttribute("aria-label", tr("chooseRegion"));
  const controls = el(
    "div",
    "wb-crop-fields",
    meta,
    field("Z", z),
    row(field("X", x), field("Y", y)),
    grid(field(tr("width"), w), field(tr("height"), h)),
  );
  const root = el("div", "wb-crop", el("div", "wb-crop-preview", map, hint), controls);
  root.hidden = true;
  let current: MapSummary | undefined;
  const values = (path: string): Crop => ({
    path,
    x: x.valueAsNumber,
    y: y.valueAsNumber,
    z: Number(z.value),
    width: w.valueAsNumber,
    height: h.valueAsNumber,
  });

  const update = () => {
    frame.hidden = true;
    const s = current;
    if (!s || s.z_level !== Number(z.value)) return;
    onEdit();
    const p = values("");
    x.max = String(Math.max(1, s.width + 1 - (p.width || 1)));
    y.max = String(Math.max(1, s.height + 1 - (p.height || 1)));
    if (![x, y, w, h].every((n) => n.validity.valid)) return;
    frame.style.left = (p.x - 1) / s.width * 100 + "%";
    frame.style.top = (s.height + 1 - p.y - p.height) / s.height * 100 + "%";
    frame.style.width = p.width / s.width * 100 + "%";
    frame.style.height = p.height / s.height * 100 + "%";
    frame.hidden = false;
    map.title = "X " + p.x + " · Y " + p.y + " · Z " + p.z + " · " + p.width + " × " + p.height;
  };
  const move = (left: number, bottom: number) => {
    if (!current || !Number.isFinite(left + bottom) || !w.validity.valid || !h.validity.valid) return;
    x.value = String(Math.max(1, Math.min(current.width + 1 - w.valueAsNumber, left)));
    y.value = String(Math.max(1, Math.min(current.height + 1 - h.valueAsNumber, bottom)));
    update();
  };
  const recommend = (s: MapSummary) => {
    const [cx, cy] = s.suggested_center ?? [Math.ceil(s.width / 2), Math.ceil(s.height / 2)];
    const box = near("", cx, cy, s.z_level, s.width, s.height);
    w.value = String(box.width);
    h.value = String(box.height);
    move(box.x, box.y);
  };
  for (const n of [x, y, w, h]) {
    n.required = true;
    n.oninput = update;
  }
  for (const n of [w, h]) n.onchange = () => move(x.valueAsNumber, y.valueAsNumber);
  z.onchange = () => changeLevel(Number(z.value));
  map.onclick = (e) => {
    if (!current) return;
    if (!e.detail) return recommend(current);
    const r = map.getBoundingClientRect();
    const col = Math.floor((e.clientX - r.left) / r.width * current.width) + 1;
    const line = current.height - Math.floor((e.clientY - r.top) / r.height * current.height);
    move(col - Math.floor(w.valueAsNumber / 2), line - Math.floor(h.valueAsNumber / 2));
  };
  map.onkeydown = (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const arrow = ["ArrowRight", "ArrowLeft", "ArrowUp", "ArrowDown"].indexOf(e.key);
    if (arrow < 0) return;
    e.preventDefault();
    const n = e.shiftKey ? 10 : 1;
    move(x.valueAsNumber + [n, -n, 0, 0][arrow], y.valueAsNumber + [0, 0, n, -n][arrow]);
  };
  return {
    root,
    values,
    busy(clear: boolean) {
      current = undefined;
      map.disabled = true;
      frame.hidden = true;
      map.removeAttribute("title");
      img.removeAttribute("src");
      if (clear) root.hidden = true;
    },
    show(s: MapSummary, previous?: Crop) {
      current = s;
      meta.textContent = s.width + " × " + s.height + " · Z " + s.z_levels.join(", ");
      z.replaceChildren(...s.z_levels.map((v) => new Option(String(v), String(v))));
      z.value = String(s.z_level);
      w.max = String(Math.min(128, s.width));
      h.max = String(Math.min(128, s.height));
      map.style.maxWidth = Math.max(24, Math.min(360, 244 * s.width / s.height)) + "px";
      map.style.aspectRatio = s.width + "/" + s.height;
      img.src = "data:image/png;base64," + s.minimap_png_base64;
      map.disabled = false;
      root.hidden = false;
      if (
        previous && previous.z === s.z_level &&
        previous.x + previous.width - 1 <= s.width &&
        previous.y + previous.height - 1 <= s.height
      ) {
        w.value = String(previous.width);
        h.value = String(previous.height);
        move(previous.x, previous.y);
      } else recommend(s);
    },
  };
}
