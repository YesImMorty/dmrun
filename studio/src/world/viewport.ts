import { type Block, fits } from "./blocks";
import { WorldRenderer } from "./renderer";
import type { Camera, Facing, Kind, Pos, Scene } from "./scene";
import { index, type Layer, type Plan, pos, stroke } from "./model";
import type { Playtest } from "./play";

export const tools = ["brush", "line", "rect", "fill", "erase", "inspect", "pan", "capture"] as const;
export type Tool = typeof tools[number] | "pilot" | "place" | "paste";

// Match the inspector when there is no explicit pointer or keyboard cursor.
// An actor also carries a direction, which must not leak into place/use commands.
export function currentTile(plan: Plan, selected?: Pos, player?: Pos): Pos {
  if (selected) return selected;
  if (player) return { x: player.x, y: player.y };
  return { x: Math.ceil(plan.width / 2), y: Math.ceil(plan.height / 2) };
}

export function toolHint(tool: Tool, playing: boolean) {
  switch (tool) {
    case "capture": return "blockHint";
    case "paste": return "pasteHint";
    case "pilot": return "pilotHint";
    case "place": return "placeHint";
    case "inspect":
    case "pan": return tool;
    case "erase": return "eraserHint";
    default: return playing ? "liveEditHint" : "paintHint";
  }
}

interface Options {
  plan: () => Plan;
  display: () => Scene["display"];
  sprites: () => Scene["sprites"];
  brushIcon: () => HTMLCanvasElement | undefined;
  play: () => Playtest | undefined;
  tool: () => Tool;
  preview: () => { kind: Kind; dir: Facing; layer: Layer | "tile" };
  block: () => Block | undefined;
  capture: (a: Pos, b: Pos) => void;
  paste: (at: Pos) => void;
  edit: (indices: number[]) => void;
  inspect: (p: Pos) => void;
  pick: (p: Pos) => void;
  position: (p: Pos | undefined, size: number) => void;
  setTool: (tool: Tool) => void;
  rotate: () => void;
  history: (redo: boolean) => void;
  move: (d: Facing) => void;
  use: (p?: Pos) => void;
  place: (p: Pos) => void;
  escape: () => void;
}
type Drag = {
  id: number;
  start: Pos;
  last: Pos;
  clientX: number;
  clientY: number;
  camera: Camera;
  bounds: DOMRect;
  tool: Tool;
  indices: Set<number>;
  follow?: Pos;
};
const bound = (n: number, a: number, b: number) => Math.max(a, Math.min(b, n));
const keys: Record<string, Facing> = {
  KeyW: 1,
  KeyA: 8,
  KeyS: 2,
  KeyD: 4,
  ArrowUp: 1,
  ArrowDown: 2,
  ArrowRight: 4,
  ArrowLeft: 8,
};
const same = (a?: Pos, b?: Pos) => a?.x === b?.x && a?.y === b?.y;

export class Viewport {
  private renderer: WorldRenderer;
  private camera: Camera = { x: 1, y: 1, size: 32 };
  private cursor?: Pos;
  private selected?: Pos;
  private drag?: Drag;
  private touches = new Map<number, PointerEvent>();
  private pinch?: { anchor: Pos; distance: number; size: number };
  private auto = true;
  private frame = 0;
  private keys = new Map<string, Facing>();
  private timer = 0;
  private slow = false;
  private reduced = matchMedia("(prefers-reduced-motion: reduce)");
  grid = false;
  constructor(readonly canvas: HTMLCanvasElement, private o: Options, signal: AbortSignal) {
    this.renderer = new WorldRenderer(canvas);
    const resize = new ResizeObserver(() => this.auto ? this.fit() : this.draw());
    resize.observe(canvas);
    const theme = new MutationObserver(() => this.draw());
    theme.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    this.reduced.addEventListener("change", () => this.draw(), { signal });
    signal.addEventListener("abort", () => {
      this.cancel();
      resize.disconnect();
      theme.disconnect();
      cancelAnimationFrame(this.frame);
      this.renderer.dispose();
    }, { once: true });
    canvas.addEventListener("contextmenu", (e) => e.preventDefault(), { signal });
    canvas.addEventListener("pointerdown", (e) => this.down(e), { signal });
    canvas.addEventListener("pointermove", (e) => this.motion(e), { signal });
    canvas.addEventListener("pointerleave", () => {
      if (!this.drag) {
        this.cursor = undefined;
        this.draw();
      }
    }, { signal });
    canvas.addEventListener("pointerup", (e) => this.up(e), { signal });
    canvas.addEventListener("lostpointercapture", (e) => {
      if (this.drag?.id === e.pointerId) this.cancel();
      else this.forgetTouch(e);
    }, { signal });
    canvas.addEventListener("pointercancel", () => this.cancel(), { signal });
    canvas.addEventListener("wheel", (e) => {
      if (e.ctrlKey || e.metaKey || !e.deltaY) return;
      e.preventDefault();
      this.zoom(e.deltaY < 0 ? 1.2 : 1 / 1.2, this.pickPoint(e));
    }, { passive: false, signal });
    canvas.addEventListener("keydown", (e) => this.keyboard(e), { signal });
    canvas.addEventListener("keyup", (e) => {
      this.slow = e.altKey;
      this.keys.delete(e.code);
      if (!this.keys.size) clearTimeout(this.timer);
    }, { signal });
    for (const t of [window, canvas]) t.addEventListener("blur", () => this.cancel(), { signal });
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) this.cancel();
    }, { signal });
  }
  cancel() {
    this.touches.clear();
    this.pinch = undefined;
    this.drag = undefined;
    this.keys.clear();
    this.slow = false;
    clearTimeout(this.timer);
    this.draw();
  }
  select(p?: Pos) {
    this.selected = p;
    this.draw();
  }
  reset() {
    this.cancel();
    this.selected = this.cursor = undefined;
    this.fit();
  }
  fit() {
    this.auto = true;
    const { width, height } = this.o.plan();
    this.camera = {
      x: (width + 1) / 2,
      y: (height + 1) / 2,
      size: bound(
        Math.floor(
          Math.min((this.canvas.clientWidth - 12) / width, (this.canvas.clientHeight - 12) / height),
        ),
        2,
        64,
      ),
    };
    this.draw();
  }
  center(p: Pos, force = true) {
    // A movement reply can land between pointerdown and pointerup. Do not
    // turn a stationary brush into a line by moving the map underneath it.
    if (!force && (this.drag || this.touches.size)) {
      if (this.drag && this.drag.tool !== "pan") this.drag.follow = p;
      return;
    }
    const { size, x, y } = this.camera;
    if (
      force || Math.abs(x - p.x) + 1 > this.canvas.clientWidth / (2 * size) ||
      Math.abs(y - p.y) + 1 > this.canvas.clientHeight / (2 * size)
    ) {
      if (!same(this.cursor, p)) this.cursor = undefined;
      this.camera = { x: p.x, y: p.y, size: force ? Math.max(24, size) : size };
      this.auto = false;
    }
    this.draw();
  }
  zoom(scale: number, p: Pos = this.camera) {
    const cam = this.camera, size = bound(cam.size * scale, 2, 112);
    this.pan(p.x + (cam.x - p.x) * cam.size / size, p.y + (cam.y - p.y) * cam.size / size, size);
  }
  private pan(x: number, y: number, size = this.camera.size) {
    const plan = this.o.plan();
    this.auto = false;
    this.camera = { x: bound(x, 1, plan.width), y: bound(y, 1, plan.height), size };
    this.draw();
  }
  draw() {
    if (!this.frame) {
      this.frame = requestAnimationFrame(() => {
        this.frame = 0;
        if (!this.canvas.isConnected) return;
        const { o, drag, cursor, camera } = this, plan = o.plan(), play = o.play();
        const tool = drag?.tool ?? o.tool();
        const block = o.block();
        const anchor = cursor ?? this.selected;
        let region: Scene["region"];
        if (tool === "capture" && drag) {
          const { start: a, last: b } = drag;
          region = {
            corner: { x: Math.min(a.x, b.x), y: Math.max(a.y, b.y) },
            width: Math.abs(a.x - b.x) + 1,
            height: Math.abs(a.y - b.y) + 1,
            valid: true,
          };
        } else if (tool === "paste" && block && anchor) {
          region = {
            corner: anchor,
            width: block.width,
            height: block.height,
            valid: fits(block, anchor),
            entries: block.entries,
          };
        }
        const ghost: Scene["ghost"] =
          cursor && !["pan", "inspect", "pilot", "place", "capture", "paste"].includes(tool)
            ? {
              points: drag ? Array.from(drag.indices, (i) => pos(i, plan.width)) : [cursor],
              kind: tool === "erase" ? "erase" : o.preview().kind,
              dir: o.preview().dir,
              sprite: tool === "erase" ? undefined : o.brushIcon(),
            }
            : undefined;
        this.renderer.draw({
          width: plan.width,
          height: plan.height,
          camera,
          cells: play?.cells ?? plan.cells,
          display: o.display(),
          sprites: o.sprites(),
          player: play?.player,
          selected: this.selected,
          cursor,
          ghost,
          region,
          grid: this.grid,
          reducedMotion: this.reduced.matches,
          lightTheme: document.documentElement.dataset.theme === "light",
        });
        o.position(cursor ?? this.selected, camera.size);
      });
    }
  }
  private pickPoint(e: Pick<MouseEvent, "clientX" | "clientY">, rect = this.canvas.getBoundingClientRect()) {
    const { x, y, size } = this.camera;
    return {
      x: x + (e.clientX - rect.left - rect.width / 2) / size,
      y: y - (e.clientY - rect.top - rect.height / 2) / size,
    };
  }
  private tile(e: MouseEvent, bounds: DOMRect) {
    // A captured pointer can move over the controls while its projected
    // coordinates still fall inside a zoomed-in map.
    const x = e.clientX - bounds.left, y = e.clientY - bounds.top;
    if (x < 0 || y < 0 || x >= bounds.width || y >= bounds.height) return;
    const c = this.pickPoint(e, bounds), p = { x: Math.round(c.x), y: Math.round(c.y) };
    return this.o.plan().contains(p) ? p : undefined;
  }
  private twoFingers() {
    const [a, b] = this.touches.values();
    return {
      clientX: (a.clientX + b.clientX) / 2,
      clientY: (a.clientY + b.clientY) / 2,
      distance: Math.max(1, Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY)),
    };
  }
  private forgetTouch(e: PointerEvent) {
    if (this.touches.delete(e.pointerId)) this.pinch = undefined;
  }
  private down(e: PointerEvent) {
    if (e.pointerType === "touch") {
      // Capture even on the margin. A second contact turns the uncommitted
      // stroke into a camera gesture until both fingers lift.
      e.preventDefault();
      if (this.touches.size === 2) return;
      this.canvas.setPointerCapture(e.pointerId);
      this.touches.set(e.pointerId, e);
      if (this.touches.size > 1) {
        this.drag = this.cursor = undefined;
        const mid = this.twoFingers();
        this.pinch = { anchor: this.pickPoint(mid), distance: mid.distance, size: this.camera.size };
        this.draw();
        return;
      }
    } else if (this.touches.size) return;
    if (this.drag || e.button > 2) return;
    e.preventDefault();
    this.canvas.focus({ preventScroll: true });
    const bounds = this.canvas.getBoundingClientRect();
    const p = this.tile(e, bounds);
    let tool = this.o.tool();
    if (e.button === 1 || e.button === 2) tool = "pan";
    else if (!p && tool !== "pan") return;
    else if (tool === "brush") tool = e.ctrlKey || e.metaKey ? "rect" : e.shiftKey ? "line" : "brush";
    const start = p ?? { x: 1, y: 1 };
    this.drag = {
      id: e.pointerId,
      start,
      last: start,
      clientX: e.clientX,
      clientY: e.clientY,
      camera: this.camera,
      bounds,
      tool,
      indices: new Set([index(start, this.o.plan().width)]),
    };
    if (e.pointerType !== "touch") this.canvas.setPointerCapture(e.pointerId);
    this.cursor = p;
    this.draw();
  }
  private motion(e: PointerEvent) {
    if (e.pointerType === "touch") {
      if (!this.touches.has(e.pointerId)) return;
      this.touches.set(e.pointerId, e);
      if (!this.pinch && !this.drag) return;
    } else if (this.touches.size) return;
    if (this.pinch) {
      const { anchor, distance, size } = this.pinch;
      const mid = this.twoFingers();
      const next = bound(size * mid.distance / distance, 2, 112);
      const rect = this.canvas.getBoundingClientRect();
      this.pan(
        anchor.x - (mid.clientX - rect.left - rect.width / 2) / next,
        anchor.y + (mid.clientY - rect.top - rect.height / 2) / next,
        next,
      );
      return;
    }
    const d = this.drag;
    if (d && d.id !== e.pointerId) return;
    if (d?.tool === "pan") {
      const { x, y, size } = d.camera;
      this.cursor = undefined;
      this.pan(x + (d.clientX - e.clientX) / size, y + (e.clientY - d.clientY) / size);
      return;
    }
    const bounds = this.canvas.getBoundingClientRect();
    // Reflow, fit or zoom can move tiles under a stationary pointer. Discard
    // the pending operation rather than interpolating across two transforms.
    if (d && (d.camera !== this.camera || d.bounds.left !== bounds.left || d.bounds.top !== bounds.top ||
      d.bounds.width !== bounds.width || d.bounds.height !== bounds.height)) {
      this.cursor = undefined;
      this.cancel();
      return;
    }
    const p = this.tile(e, bounds);
    if (same(this.cursor, p)) return;
    const previous = this.cursor;
    this.cursor = p;
    if (p && d) {
      const width = this.o.plan().width;
      if (d.tool === "line" || d.tool === "rect") {
        d.indices = new Set(stroke(d.start, p, width, d.tool === "rect"));
      } else if (d.tool === "brush" || d.tool === "erase") {
        // Resume where the pointer re-entered, without joining across a gap.
        for (const i of stroke(previous ? d.last : p, p, width)) d.indices.add(i);
      }
      d.last = p;
    }
    this.draw();
  }
  private up(e: PointerEvent) {
    const d = this.drag;
    if (!d || d.id !== e.pointerId) return this.forgetTouch(e);
    this.motion(e);
    if (this.drag !== d) return;
    this.forgetTouch(e);
    this.drag = undefined;
    if (d.tool === "capture" && this.cursor) this.o.capture(d.start, d.last);
    else if (d.tool !== "pan" && (this.cursor || ["brush", "erase", "line", "rect"].includes(d.tool))) {
      this.apply(d.last, d.tool, d.indices);
    }
    if (e.pointerType !== "mouse") this.cursor = undefined;
    if (d.follow) this.center(d.follow, false);
    this.draw();
  }
  private apply(p: Pos, tool: Tool, indices: Set<number>) {
    const o = this.o;
    if (tool === "pilot") o.use(p);
    else if (tool === "place") o.place(p);
    else if (tool === "capture") o.capture(p, p);
    else if (tool === "paste") o.paste(p);
    else if (tool !== "pan") {
      if (tool !== "inspect") o.edit(tool === "fill" ? o.plan().fill(p, o.preview().layer) : [...indices]);
      o.inspect(p);
    }
  }
  private repeat(first = false) {
    const dir = [...this.keys.values()].at(-1), play = this.o.play();
    if (!dir || !play?.player) return;
    if (!play.busy || (first && play.acceptsTap)) this.o.move(dir);
    this.timer = window.setTimeout(() => this.repeat(), this.slow ? 300 : 145);
  }
  private keyboard(e: KeyboardEvent) {
    if (e.isComposing || e.defaultPrevented || e.getModifierState("AltGraph")) return;
    const o = this.o, plan = o.plan(), play = o.play();
    const dir = keys[e.code];
    const at = this.cursor ?? currentTile(plan, this.selected, play?.player);
    const prevent = () => e.preventDefault();
    if (e.ctrlKey || e.metaKey) {
      if (e.code === "KeyZ" || e.code === "KeyY") {
        prevent();
        if (!e.repeat) o.history(e.shiftKey || e.code === "KeyY");
      }
      return;
    }
    this.slow = e.altKey;
    if (dir && play?.player) {
      prevent();
      if (!e.repeat && !this.keys.has(e.code)) {
        this.keys.set(e.code, dir);
        clearTimeout(this.timer);
        this.repeat(true);
      }
      return;
    }
    if (e.altKey) return;
    if (dir && e.code.startsWith("Arrow")) {
      prevent();
      const p = {
        x: bound(at.x + Number(dir === 4) - Number(dir === 8), 1, plan.width),
        y: bound(at.y + Number(dir === 1) - Number(dir === 2), 1, plan.height),
      };
      this.cursor = p;
      o.inspect(p);
      this.center(p, false);
      return;
    }
    if (e.repeat) return;
    if (e.code === "Escape") {
      const dragging = !!this.drag;
      this.cancel();
      if (!dragging) o.escape();
    } else if (e.code === "KeyB") o.setTool("capture");
    else if (e.code === "KeyV" && o.block()) o.setTool("paste");
    else if (e.code === "KeyE" && play) o.use();
    else if (e.code === "KeyP") o.pick(at);
    else if (e.code === "KeyR") o.rotate();
    else if (e.code === "KeyG") {
      this.grid = !this.grid;
      this.draw();
    } else if (e.code === "Digit0") this.fit();
    else if (/^Digit[1-8]$/.test(e.code)) o.setTool(tools[Number(e.code.slice(-1)) - 1]);
    else if (e.code === "Space" || e.code === "Enter") {
      this.apply(at, o.tool(), new Set([index(at, plan.width)]));
    } else return;
    prevent();
  }
}
