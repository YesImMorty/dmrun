import type { Actor, Cell, Facing, Kind, Pos, Scene } from "./scene.ts";
import { enabled, makeSprite, type Sprite, unit } from "./tiles.ts";
import { walkable } from "./play";

type Context = CanvasRenderingContext2D;
type Bounds = { west: number; east: number; south: number; north: number };
type Walk = { from: Pos; to: Actor; start: number };
const stride = 115;
const clamp01 = (n: number) => Math.min(1, Math.max(0, n));
const shape = (x: number, y: number) =>
  (Math.imul(x, 73856093) ^ Math.imul(y, 19349663) ^ Math.imul(x * y, 83492791)) >>> 0;
const hull = (cell?: Cell) => cell?.ground === "wall" || cell?.ground === "window";
const bearing = (cell?: Cell) => hull(cell) || cell?.props.some((p) => p.kind === "door");
const opaque = (cell?: Cell) =>
  cell?.ground === "wall" || cell?.props.some((p) => p.kind === "door" && !p.open);

type Layout = Pick<Scene, "width" | "height" | "cells">;
function cellAt(s: Layout, x: number, y: number) {
  return x >= 1 && x <= s.width && y >= 1 && y <= s.height ? s.cells[(y - 1) * s.width + x - 1] : undefined;
}

export function variation(s: Layout, kind: Kind, x: number, y: number) {
  const v = shape(x, y) >>> 5 & 3;
  if (kind === "floor" || kind === "plate" || kind === "grate") return v;
  if (kind !== "wall" && kind !== "window" && kind !== "water") return 0;
  const water = kind === "water";
  const linked = (cell?: Cell) => water ? cell?.ground === "water" : bearing(cell);
  return (water ? v << 4 : 0) |
    (linked(cellAt(s, x, y + 1)) ? 1 : 0) | (linked(cellAt(s, x, y - 1)) ? 2 : 0) |
    (linked(cellAt(s, x + 1, y)) ? 4 : 0) | (linked(cellAt(s, x - 1, y)) ? 8 : 0);
}

function sizeCanvas(canvas: HTMLCanvasElement, fallback: number) {
  const w = canvas.clientWidth || fallback;
  const h = canvas.clientHeight || fallback;
  // Avoid allocating an unbounded backing store on multi-monitor desktops.
  const ratio = Math.min(
    canvas.ownerDocument.defaultView?.devicePixelRatio || 1,
    8192 / Math.max(w, h),
    Math.sqrt(16e6 / (w * h)),
  );
  const width = Math.max(1, Math.round(w * ratio)), height = Math.max(1, Math.round(h * ratio));
  if (canvas.width !== width) canvas.width = width;
  if (canvas.height !== height) canvas.height = height;
  return ratio;
}

export function paintIcon(canvas: HTMLCanvasElement, kind: Kind, dir: Facing = 2) {
  sizeCanvas(canvas, 40);
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.imageSmoothingEnabled = false;
  const active = kind === "console" || kind === "lamp";
  const variant = kind === "window" || kind === "wall" ? 12 : 0;
  ctx.drawImage(
    makeSprite(canvas.ownerDocument, kind, variant, dir, active),
    0,
    0,
    canvas.width,
    canvas.height,
  );
}

function haze(ctx: Context, x: number, y: number, r: number, color: string) {
  const gradient = ctx.createRadialGradient(x, y, 0, x, y, r);
  gradient.addColorStop(0, color);
  gradient.addColorStop(1, color.slice(0, 7) + "00");
  ctx.fillStyle = gradient;
  ctx.fillRect(x - r, y - r, 2 * r, 2 * r);
}

// Fixed sky behind the map. No particle timers or allocations when idle.
function sky(ctx: Context, ratio: number, light: boolean) {
  const w = ctx.canvas.width, h = ctx.canvas.height;
  ctx.fillStyle = light ? "#182d42" : "#050f1e";
  ctx.fillRect(0, 0, w, h);
  haze(ctx, w * .03, h * .12, w * .6, "#23537d94");
  haze(ctx, w * .87, h * .94, w * .41, "#483f7c70");
  haze(ctx, w * .96, h * .05, w * .28, "#2063794c");
  const pixel = Math.max(1, Math.round(ratio));
  for (let i = 0; i < w * h / (ratio * ratio * 750); i++) {
    const seed = shape(i + 42, i + 17);
    const x = Math.floor((seed & 65535) / 65536 * w), y = Math.floor((seed >>> 16) / 65536 * h);
    ctx.fillStyle = ["#aec6e694", "#a0b9d02b", "#88bad155", "#92aece49", "#eacda669"][seed % 5];
    if (seed % 67 === 0) {
      ctx.fillRect(x - pixel * 2, y, 5 * pixel, pixel);
      ctx.fillRect(x, y - pixel * 2, pixel, 5 * pixel);
      ctx.fillStyle = "#c5fcff";
    }
    ctx.fillRect(x, y, pixel, pixel);
  }
}

class View {
  readonly bounds: Bounds;
  readonly tile: number;
  readonly px: number;
  constructor(readonly scene: Scene, readonly w: number, readonly h: number, ratio: number) {
    const { camera, width, height } = scene;
    this.tile = camera.size * ratio;
    this.px = Math.max(1, Math.round(ratio));
    const dx = w / this.tile / 2, dy = h / this.tile / 2;
    // Include light sources just outside the viewport.
    this.bounds = {
      west: Math.max(1, Math.floor(camera.x - dx) - 3),
      east: Math.min(width, Math.ceil(camera.x + dx) + 3),
      south: Math.max(1, Math.floor(camera.y - dy) - 3),
      north: Math.min(height, Math.ceil(camera.y + dy) + 3),
    };
  }
  left(x: number) {
    return Math.round(this.w / 2 + (x - this.scene.camera.x - .5) * this.tile);
  }
  top(y: number) {
    return Math.round(this.h / 2 + (this.scene.camera.y - y - .5) * this.tile);
  }
  visible({ x, y }: Pos) {
    const b = this.bounds;
    return x >= b.west && x <= b.east && y >= b.south && y <= b.north;
  }
  stamp(ctx: Context, sprite: HTMLCanvasElement, x: number, y: number) {
    // Snap shared boundaries instead of separately rounding widths. Adjacent
    // tiles stay flush at fractional DPR, zoom and pan coordinates.
    const left = this.left(x), top = this.top(y);
    ctx.drawImage(sprite, left, top, this.left(x + 1) - left, this.top(y - 1) - top);
  }
  grid(ctx: Context) {
    const { west, east, south, north } = this.bounds;
    if (west > east || south > north) return;
    const x = this.left(west), y = this.top(north), w = this.left(east + 1) - x, h = this.top(south - 1) - y;
    if (this.scene.grid) {
      ctx.fillStyle = this.scene.lightTheme ? "#c2edff46" : "#acf1ff30";
      for (let i = west; i <= east + 1; i++) ctx.fillRect(this.left(i), y, 1, h);
      for (let i = south - 1; i <= north; i++) ctx.fillRect(x, this.top(i), w, 1);
    }
    ctx.strokeStyle = "#6ec7e884";
    ctx.lineWidth = this.px;
    ctx.strokeRect(
      this.left(1),
      this.top(this.scene.height),
      this.scene.width * this.tile,
      this.scene.height * this.tile,
    );
  }
}

export class WorldRenderer {
  private readonly atlas = new Map<string, HTMLCanvasElement>();
  private readonly base: HTMLCanvasElement;
  private readonly stars: HTMLCanvasElement;
  private skyKey = "";
  private view?: View;
  private walk?: Walk;
  private last?: Actor;
  private frame?: number;
  private disposed = false;

  constructor(private readonly canvas: HTMLCanvasElement) {
    this.base = canvas.ownerDocument.createElement("canvas");
    this.stars = canvas.ownerDocument.createElement("canvas");
  }

  private sprite(kind: Sprite, variant = 0, dir: Facing = 2, on = false) {
    const key = kind + ":" + variant + ":" + dir + ":" + Number(on);
    let image = this.atlas.get(key);
    if (!image) {
      image = makeSprite(this.canvas.ownerDocument, kind, variant, dir, on);
      this.atlas.set(key, image);
    }
    return image;
  }

  draw(scene: Scene) {
    if (this.disposed || !(scene.camera.size > 0)) return;
    const ratio = sizeCanvas(this.canvas, 1);
    const { width: w, height: h } = this.canvas;
    const view = new View(scene, w, h, ratio);
    const now = performance.now();
    const actor = scene.player;
    if (!actor || !this.last || scene.reducedMotion) {
      this.walk = undefined;
    } else if (actor.x !== this.last.x || actor.y !== this.last.y) {
      const from = this.position(now, this.last);
      this.walk = Math.max(Math.abs(actor.x - this.last.x), Math.abs(actor.y - this.last.y)) <= 1
        ? { from, to: { ...actor }, start: now }
        : undefined;
    }
    this.last = actor && { ...actor };
    this.view = view;
    if (this.base.width !== w) this.base.width = w;
    if (this.base.height !== h) this.base.height = h;
    const key = [w, h, ratio, scene.lightTheme].join(":");
    if (key !== this.skyKey) {
      this.stars.width = w;
      this.stars.height = h;
      sky(this.stars.getContext("2d")!, ratio, scene.lightTheme);
      this.skyKey = key;
    }
    this.terrain(view);
    this.present(now);
  }

  private terrain(view: View) {
    const ctx = this.base.getContext("2d")!;
    const { scene: s, tile: size, bounds: { west, east, north, south } } = view;
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(this.stars, 0, 0);
    const lights: Array<{ x: number; y: number; lamp: boolean }> = [];
    for (let y = north; y >= south; y--) {
      for (let x = west; x <= east; x++) {
        const cell = cellAt(s, x, y);
        if (!cell) continue;
        const { ground, props } = cell;
        const i = (y - 1) * s.width + x - 1;
        const project = s.sprites?.(i);
        const display = s.display?.at(i);
        const mode = s.display?.mode;
        if (project?.ground) {
          view.stamp(ctx, project.ground, x, y);
        } else if (ground !== "space") {
          view.stamp(ctx, this.sprite(ground, variation(s, ground, x, y)), x, y);
          if (!hull(cell)) {
            const l = view.left(x), t = view.top(y);
            if (opaque(cellAt(s, x, y + 1))) {
              ctx.fillStyle = "#03112662";
              ctx.fillRect(l, t, Math.ceil(size), Math.round(size * .23));
              ctx.fillStyle = "#07152967";
              ctx.fillRect(l, t, Math.ceil(size), Math.round(size * .09));
            }
            if (opaque(cellAt(s, x - 1, y))) {
              ctx.fillStyle = "#081b3145";
              ctx.fillRect(l, t, Math.round(size * .10), Math.ceil(size));
            }
          }
        }
        if (mode === "serviceView") {
          ctx.fillStyle = "#041020aa";
          ctx.fillRect(view.left(x), view.top(y), size, size);
        }
        let marker = false;
        for (let j = 0; j < props.length; j++) {
          const prop = props[j];
          const layer = display?.overlays[j];
          if (layer === "hidden") continue;
          const on = enabled(prop);
          // Interactive controls must show the actual temporary DM state.
          const dynamic = s.player &&
            (prop.kind === "door" || prop.kind === "lamp" || prop.kind === "console");
          const override = !dynamic && project?.props[j];
          if (override) {
            view.stamp(ctx, override, x, y);
            continue;
          }
          if (layer === "pipe" || layer === "wire") {
            // Direction is not a connectivity graph. Show presence only.
            const wire = layer === "wire";
            ctx.fillStyle = wire ? "#ffc05b" : "#55ddf5";
            ctx.fillRect(
              view.left(x) + size * (wire ? .12 : .54),
              view.top(y) + size * .32,
              size * .34,
              size * .36,
            );
            continue;
          }
          if (prop.kind === "unknown" && mode && mode !== "allView") {
            marker = true;
            continue;
          }
          if (prop.kind !== "door" && prop.kind !== "spawn" && prop.kind !== "lamp") {
            ctx.fillStyle = "#050e21a8";
            ctx.beginPath();
            ctx.ellipse(
              view.left(x) + size * .55,
              view.top(y) + size * .77,
              size * .425,
              size * .18,
              0,
              0,
              Math.PI * 2,
            );
            ctx.fill();
          }
          view.stamp(ctx, this.sprite(prop.kind, 0, prop.dir, on), x, y);
          if (on && (prop.kind === "lamp" || prop.kind === "console")) {
            lights.push({
              x: view.left(x) + size / 2,
              y: view.top(y) + size / 2,
              lamp: prop.kind === "lamp",
            });
          }
        }
        const tint = display?.tint ??
          (mode === "routeView" && display ? (walkable(cell) ? "#23d7a44f" : "#ed4e5970") : undefined);
        if (tint) {
          ctx.fillStyle = tint;
          ctx.fillRect(view.left(x), view.top(y), size, size);
        }
        if (marker && !s.player) {
          const side = Math.max(2 * view.px, Math.round(size * .14));
          const l = view.left(x) + size - side - view.px, t = view.top(y) + view.px;
          ctx.fillStyle = "#0a1b2e";
          ctx.fillRect(l - view.px, t - view.px, side + 2 * view.px, side + 2 * view.px);
          ctx.fillStyle = "#f0b765";
          ctx.fillRect(l, t, side, side);
        }
      }
    }
    ctx.save();
    ctx.globalCompositeOperation = "screen";
    for (const { x, y, lamp } of lights) {
      haze(ctx, x, y, size * (lamp ? 3.25 : 1.3), lamp ? "#ffad4d63" : "#23cddb52");
      haze(ctx, x, y, size * .6, lamp ? "#ffd98793" : "#37f7ff55");
    }
    ctx.restore();
    view.grid(ctx);
  }

  private position(now: number, fallback: Pos): Pos {
    if (!this.walk) return fallback;
    const { from, to, start } = this.walk;
    const t = clamp01((now - start) / stride);
    return { x: from.x + t * (to.x - from.x), y: from.y + t * (to.y - from.y) };
  }

  private present(now: number) {
    const view = this.view;
    if (this.disposed || !view) return;
    const { scene: s, tile: size, px } = view;
    const ctx = this.canvas.getContext("2d")!;
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(this.base, 0, 0);
    if (s.player) {
      const pos = this.position(now, s.player);
      const t = this.walk ? clamp01((now - this.walk.start) / stride) : 1;
      const step = t === 1 ? 0 : t < .5 ? -1 : 1;
      ctx.fillStyle = "#081629a8";
      ctx.beginPath();
      ctx.ellipse(
        view.left(pos.x) + size / 2,
        view.top(pos.y) + size * .86,
        size * .37,
        size * .13,
        0,
        0,
        Math.PI * 2,
      );
      ctx.fill();
      view.stamp(ctx, this.sprite("player", step, s.player.dir), pos.x, pos.y + (step ? 1 / unit : 0));
      if (t === 1) this.walk = undefined;
    }
    if (s.region) {
      const { corner, width, height, valid, entries } = s.region;
      const left = view.left(corner.x), top = view.top(corner.y);
      ctx.save();
      if (entries) {
        ctx.globalAlpha = .72;
        for (const entry of entries) {
          const x = corner.x + entry.x, y = corner.y - entry.y;
          if (!view.visible({ x, y })) continue;
          const { ground, props } = entry.cell;
          view.stamp(ctx, this.sprite(ground, variation(s, ground, x, y)), x, y);
          const prop = props.at(-1);
          if (prop) view.stamp(ctx, this.sprite(prop.kind, 0, prop.dir, enabled(prop)), x, y);
        }
      }
      ctx.globalAlpha = 1;
      ctx.fillStyle = valid ? "#5eeada33" : "#ff556655";
      ctx.fillRect(left, top, width * size, height * size);
      ctx.lineWidth = 2 * px;
      ctx.strokeStyle = valid ? "#73fff1" : "#ff9186";
      ctx.setLineDash([6 * px, 3 * px]);
      ctx.strokeRect(left, top, width * size, height * size);
      ctx.restore();
    }
    if (s.ghost) {
      const { kind, dir, points } = s.ghost;
      ctx.save();
      for (const point of points) {
        if (!view.visible(point)) continue;
        const { x, y } = point;
        const l = view.left(x), top = view.top(y);
        ctx.globalAlpha = .72;
        if (kind === "erase") {
          ctx.fillStyle = "#f1496488";
          ctx.fillRect(l, top, size, size);
          ctx.strokeStyle = "#ffc2b5";
          ctx.lineWidth = px * 2;
          ctx.beginPath();
          ctx.moveTo(l + .25 * size, top + .25 * size);
          ctx.lineTo(l + .75 * size, top + .75 * size);
          ctx.moveTo(l + .75 * size, top + .25 * size);
          ctx.lineTo(l + .25 * size, top + .75 * size);
          ctx.stroke();
        } else {
          view.stamp(
            ctx,
            s.ghost.sprite ??
              this.sprite(kind, variation(s, kind, x, y), dir, kind === "lamp" || kind === "console"),
            x,
            y,
          );
          ctx.fillStyle = "#6bfaff3c";
          ctx.fillRect(l, top, size, size);
        }
        ctx.strokeStyle = kind === "erase" ? "#ff889a" : "#65e8e4";
        ctx.lineWidth = px;
        ctx.strokeRect(l, top, size, size);
      }
      ctx.restore();
    }
    if (s.highlights) {
      ctx.save();
      ctx.fillStyle = size < 6 * px ? "#59fbe4" : "#24e3c838";
      ctx.strokeStyle = "#59fbe4";
      ctx.lineWidth = px;
      for (const p of s.highlights) {
        if (!view.visible(p)) continue;
        const x = view.left(p.x), y = view.top(p.y);
        ctx.fillRect(x, y, size, size);
        if (size >= 6 * px) ctx.strokeRect(x + px, y + px, size - 2 * px, size - 2 * px);
      }
      ctx.restore();
    }
    for (const point of [s.selected, s.cursor]) {
      if (!point || !view.visible(point)) continue;
      const x = view.left(point.x), y = view.top(point.y);
      const selected = point === s.selected;
      ctx.strokeStyle = "#061823";
      ctx.lineWidth = 3 * px;
      ctx.strokeRect(x, y, size, size);
      ctx.strokeStyle = selected ? "#ffbf6d" : "#85ffea";
      ctx.lineWidth = px;
      ctx.strokeRect(x, y, size, size);
      ctx.fillStyle = ctx.strokeStyle;
      for (const dx of [0, 1]) {
        for (const dy of [0, 1]) {
          ctx.fillRect(x + size * dx - px * 2, y + size * dy - px * 2, 4 * px, 4 * px);
        }
      }
    }
    if (this.walk && this.frame === undefined) {
      this.frame = requestAnimationFrame((time) => {
        this.frame = undefined;
        this.present(time);
      });
    }
  }

  dispose() {
    this.disposed = true;
    if (this.frame !== undefined) cancelAnimationFrame(this.frame);
    this.frame = undefined;
    this.walk = undefined;
    this.view = undefined;
    this.atlas.clear();
    this.base.width = this.stars.width = 0;
  }
}
