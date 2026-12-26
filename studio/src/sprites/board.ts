import { el } from "../tools-host";
import { kit, type SpriteEditor } from "./editor";
import { hex, paint, rgba, type Spot, spotAt } from "./paint";
import type { Pixels } from "./states";

export const MAX_ZOOM = 64;
const GRID_FROM = 4, MARGIN = 8, WHEEL_STEP = 40, KEEP = 24;

export function board(ed: SpriteEditor, options: { grid: () => boolean; zoomed: () => void }) {
  const { file, doc, signal } = ed, { view } = file, { width: w, height: h } = doc;
  const main = surface(), ghost = surface("dk-spr-ghost");
  const lines = el("div", "dk-spr-lines"), axis = el("div", "dk-spr-axis"), cursor = el("div", "dk-spr-cursor"), twin = el("div", "dk-spr-cursor");
  const cell = el("div", "dk-spr-cell", ghost, main, lines, axis, cursor, twin), root = el("div", "dk-spr-field", cell);
  let stroke: { id: number; last: Spot; work: Pixels; begun: boolean } | undefined;
  let pan: { id: number; x: number; y: number } | undefined;
  let spot: Spot | undefined, over = false, space = false, turned = 0;

  const sizes = new ResizeObserver(place);
  sizes.observe(root);
  signal.addEventListener("abort", () => sizes.disconnect(), { once: true });
  root.addEventListener("pointerdown", down);
  root.addEventListener("pointermove", move);
  root.addEventListener("pointerup", release);
  root.addEventListener("lostpointercapture", release);
  root.addEventListener("pointerenter", () => over = true);
  root.addEventListener("pointerleave", () => {
    over = false;
    point(undefined);
  });
  root.addEventListener("wheel", wheel, { passive: false });
  // The middle button scrolls the page on some systems
  root.addEventListener("mousedown", (e) => e.button === 1 && e.preventDefault());
  window.addEventListener("keyup", (e) => {
    if (e.code === "Space") hold(false);
  }, { signal });
  window.addEventListener("blur", () => hold(false), { signal });

  return {
    root, refresh, place,
    get busy() { return !!stroke; },
    get zoom() { return zoom(); },
    get spot() { return spot; },
    /** True when the key moves the view and must not press a button */
    space() {
      if (over) hold(true);
      return over;
    },
    zoomBy(steps: number) {
      zoomTo(stepped(zoom(), steps), root.clientWidth / 2, root.clientHeight / 2);
    },
    fit() {
      Object.assign(view, { zoom: 0, x: 0, y: 0 });
      place();
    },
  };

  function surface(cls = "") {
    const canvas = el("canvas", cls);
    canvas.width = w;
    canvas.height = h;
    return canvas;
  }

  function refresh() {
    const { state, at } = doc, before = kit.onion && state.frames > 1;
    draw(main, doc.cell());
    ghost.hidden = !before;
    if (before) draw(ghost, doc.cell((at.frame + state.frames - 1) % state.frames));
    axis.hidden = !kit.mirror;
    root.dataset.tool = kit.tool;
    point(spot);
    place();
  }

  function draw(canvas: HTMLCanvasElement, data: Pixels) {
    canvas.getContext("2d")!.putImageData(new ImageData(data, w, h), 0, 0);
  }

  function fitting() {
    const room = Math.min((root.clientWidth - MARGIN) / w, (root.clientHeight - MARGIN) / h);
    return Math.max(1, Math.min(MAX_ZOOM, Math.floor(room)));
  }

  function zoom() {
    return view.zoom || fitting();
  }

  function place() {
    const z = zoom(), free = { x: root.clientWidth - w * z, y: root.clientHeight - h * z };
    // Some of the picture always stays in sight
    const keep = (side: number, room: number, size: number) => Math.max(-(room / 2 + size / 2 - KEEP), Math.min(room / 2 + size / 2 - KEEP, side));
    view.x = keep(view.x, root.clientWidth, w * z);
    view.y = keep(view.y, root.clientHeight, h * z);
    cell.style.cssText = `--z:${z};width:${w * z}px;height:${h * z}px;left:${Math.round(free.x / 2 + view.x)}px;top:${Math.round(free.y / 2 + view.y)}px`;
    lines.hidden = !options.grid() || z < GRID_FROM;
    lines.classList.toggle("fine", z < 8);
    options.zoomed();
  }

  /** The pixel under this point of the field stays under it */
  function zoomTo(next: number, x: number, y: number) {
    const z = zoom(), wide = root.clientWidth / 2, high = root.clientHeight / 2;
    view.x = x - wide - (x - wide - view.x) * next / z;
    view.y = y - high - (y - high - view.y) * next / z;
    view.zoom = next;
    place();
  }

  function wheel(e: WheelEvent) {
    e.preventDefault();
    // A pinch arrives as small turns with Ctrl held
    turned += e.deltaMode ? Math.sign(e.deltaY) * WHEEL_STEP : e.deltaY * (e.ctrlKey ? 4 : 1);
    const steps = Math.trunc(turned / WHEEL_STEP);
    if (!steps) return;
    turned = 0;
    const box = root.getBoundingClientRect();
    zoomTo(stepped(zoom(), -Math.sign(steps)), e.clientX - box.left, e.clientY - box.top);
    if (over) point(within(e) ? spotAt(cell, e as unknown as PointerEvent, w, h) : undefined);
  }

  function down(e: PointerEvent) {
    if (stroke || pan) return;
    if (e.button === 1 || e.button === 0 && space) {
      pan = { id: e.pointerId, x: e.clientX, y: e.clientY };
      root.classList.add("dragged");
      root.setPointerCapture(e.pointerId);
      return;
    }
    if (e.button !== 0 || !within(e)) return;
    (document.activeElement as HTMLElement | null)?.blur();
    const at = spotAt(cell, e, w, h);
    point(at);
    if (kit.tool === "dropper") return pick(at);
    stroke = { id: e.pointerId, last: at, work: doc.cell().slice(), begun: false };
    root.setPointerCapture(e.pointerId);
    dab(at);
  }

  function move(e: PointerEvent) {
    if (pan?.id === e.pointerId) {
      view.x += e.clientX - pan.x;
      view.y += e.clientY - pan.y;
      Object.assign(pan, { x: e.clientX, y: e.clientY });
      return place();
    }
    const at = stroke || within(e) ? spotAt(cell, e, w, h) : undefined;
    if (stroke && at && kit.tool !== "fill") dab(at);
    point(at);
  }

  function release(e: PointerEvent) {
    if (pan?.id === e.pointerId) {
      pan = undefined;
      root.classList.remove("dragged");
    }
    if (stroke?.id !== e.pointerId) return;
    const { begun } = stroke;
    stroke = undefined;
    if (begun) ed.stroked(true);
  }

  function dab(at: Spot) {
    if (!stroke) return;
    const { work } = stroke, [r, g, b] = rgba(kit.color);
    paint({ width: w, height: h, data: work }, { tool: kit.tool, mirror: kit.mirror, color: [r, g, b, kit.alpha] }, stroke.last, at);
    stroke.last = at;
    if (!stroke.begun) {
      const before = doc.cell();
      if (work.every((value, i) => value === before[i])) return;
      doc.begin();
      stroke.begun = true;
    }
    doc.draw(work);
    draw(main, work);
    ed.stroked(false);
  }

  function pick({ x, y }: Spot) {
    const data = doc.cell(), at = (y * w + x) * 4;
    if (!data[at + 3]) return;
    kit.color = hex(data, at);
    kit.alpha = data[at + 3];
    ed.toolChanged();
  }

  function point(at?: Spot) {
    spot = at;
    for (const [box, x] of [[cursor, at?.x], [twin, at && w - 1 - at.x]] as const) {
      box.hidden = !at || box === twin && (!kit.mirror || kit.tool === "dropper");
      if (at) box.style.cssText = `--x:${x};--y:${at.y}`;
    }
    ed.hover(at);
  }

  function within({ clientX, clientY }: MouseEvent) {
    const { left, top, right, bottom } = cell.getBoundingClientRect();
    return clientX >= left && clientX < right && clientY >= top && clientY < bottom;
  }

  function hold(on: boolean) {
    space = on;
    root.classList.toggle("grab", on);
  }
}

/** Steps grow with the zoom, or the way from 8 to 40 would take 32 turns of the wheel */
function stepped(zoom: number, steps: number) {
  let next = zoom;
  for (let i = 0; i < Math.abs(steps); i++) next += steps > 0 ? next < 8 ? 1 : next < 16 ? 2 : 4 : next <= 8 ? -1 : next <= 16 ? -2 : -4;
  return Math.max(1, Math.min(MAX_ZOOM, next));
}
