// Original 32px industrial tiles. Rasterize once per visible combination of
// neighbours, material and state. Coordinates are integer pixels on the sprite.
import type { Facing, Kind, PropView } from "./scene.ts";

export const unit = 32;
const voidInk = "#071320";
const seam = "#182c40";
const edge = "#2b485e";
const steel = "#66839a";
const lip = "#abc3cc";
const pearl = "#e2f3ed";
const brass = "#f0a652";
const sky = "#70eced";

class Pixel {
  constructor(readonly ctx: CanvasRenderingContext2D) {}
  box(x: number, y: number, w: number, h: number, color: string) {
    this.ctx.fillStyle = color;
    this.ctx.fillRect(x, y, w, h);
  }
  // Clipped corners, bright upper edge and a recessed lower flange.
  plate(x: number, y: number, w: number, h: number, base: string, top: string, bottom: string) {
    this.box(x + 2, y, w - 4, h, base);
    this.box(x, y + 2, w, h - 4, base);
    this.box(x + 1, y + 1, w - 2, h - 2, base);
    this.box(x + 2, y, w - 4, 1, top);
    this.box(x, y + 2, 1, h - 4, top);
    this.box(x + w - 1, y + 2, 1, h - 4, bottom);
    this.box(x + 2, y + h - 1, w - 4, 1, bottom);
  }
  slash(x: number, y: number, length: number, color: string, slope = -1) {
    for (let i = 0; i < length; i++) this.box(x + i, y + i * slope, 1, 1, color);
  }
  bolts(x: number, y: number, dx: number, dy: number) {
    for (const left of [x, x + dx]) for (const top of [y, y + dy]) {
      this.box(left, top, 2, 2, "#ffffff38");
      this.box(left, top, 2, 1, "#05142991");
    }
  }
  hazard(x: number, y: number, w: number) {
    this.box(x, y, w, 3, "#273244");
    for (let i = 0; i <= w - 4; i += 6) {
      this.slash(x + i, y + 2, 3, brass);
      this.slash(x + i + 1, y + 2, 3, "#cc7739");
    }
  }
  turn(turns: number) {
    this.ctx.translate(16, 16);
    this.ctx.rotate(turns * Math.PI / 2);
    this.ctx.translate(-16, -16);
  }
}

function flooring(p: Pixel, kind: Kind, v: number) {
  const base = ["#51697d", "#4f667a", "#526a7d", "#506579"][v];
  p.box(0, 0, 32, 32, "#263e53");
  p.box(1, 1, 31, 31, base);
  p.box(1, 1, 30, 1, "#70889a");
  p.box(1, 2, 1, 29, "#627d90");
  p.box(1, 31, 31, 1, "#3b5368");
  p.box(31, 1, 1, 30, "#41596c");
  if (kind === "grate") {
    p.plate(3, 3, 26, 26, voidInk, seam, steel);
    for (let i = 5; i < 28; i += 4) {
      p.box(i, 5, 2, 22, "#2c5368");
      p.box(5, i, 22, 2, "#486780");
      p.box(5, i, 22, 1, "#64879b");
    }
    p.box(14, 3, 4, 25, edge);
    p.box(15, 3, 1, 26, steel);
    p.bolts(2, 2, 26, 26);
  } else if (kind === "plate") {
    p.plate(2, 2, 29, 29, "#6a7984", "#afc0be", "#3a485a");
    p.plate(4, 4, 25, 25, "#626c76", "#3d515c", "#9ba9aa");
    for (let i = 0; i < 4; i++) {
      p.box(6, 7, 2, 8, "#414f5f");
      p.box(8, 8, 1, 6, "#8b999a");
      p.box(7, 17, 1, 5, "#ca8a46");
      p.turn(1);
    }
    p.bolts(3, 3, 24, 24);
  } else {
    for (let i = 0; i < 4; i++) {
      p.slash(1, 6, 6, "#3a5066");
      p.slash(2, 6, 5, "#70899a");
      p.box(3, 3, 1, 1, "#293e54");
      p.turn(1);
    }
    if (v === 0) {
      p.box(12, 28, 8, 1, "#385267");
      p.box(14, 29, 4, 1, "#6a899b");
    }
    for (let i = 1; i < 15; i++) {
      const x = 4 + (i * 13 + v * 7) % 23, y = 4 + (i * i + v * 5) % 23;
      p.box(x, y, i % 3 + 1, 1, i % 2 ? "#d4efef0a" : "#10192f0e");
    }
  }
}

function water(p: Pixel, mask: number, v: number) {
  p.box(0, 0, 32, 32, ["#176682", "#156882", "#136583", "#136783"][v]);
  for (let i = 0; i < 9; i++) {
    const x = (i * 13 + v * 7) % 24, y = (i * 7 + v * 5) % 29;
    p.box(x, y, 6, 1, i % 2 ? "#3fbbce" : "#105675");
    p.box(x + 5, y + 1, 3, 1, i % 2 ? "#2997b4" : "#105675");
    if (i === 1 || i === 5) p.box(x + 1, y, 3, 1, "#9ceadc");
  }
  for (const bit of [1, 8, 2, 4]) {
    if (!(mask & bit)) {
      p.box(0, 0, 32, 3, "#052c48b0");
      p.box(1, 3, 30, 1, "#55c8c7");
      p.box(7, 4, 9, 1, "#aee6df");
    }
    p.turn(1);
  }
}

// Each arm joins the neighbouring tile exactly at its bearing. Unconnected
// edges show the hull's outer shell, with more depth on the southern face.
function bulkhead(p: Pixel, mask: number, window: boolean) {
  p.box(0, 0, 32, 32, voidInk);
  p.box(1, 1, 30, 30, "#203347");
  for (const bit of [1, 8, 2, 4]) {
    if (mask & bit) {
      p.box(1, 0, 30, 13, "#2f485d");
      p.box(3, 0, 26, 12, "#627e94");
      p.box(5, 0, 22, 12, "#8198a7");
      p.box(7, 0, 18, 12, "#6b8193");
      p.box(2, 1, 3, 2, seam);
      p.box(27, 1, 3, 2, seam);
    } else {
      p.box(0, 0, 32, 2, "#0b192b");
      p.box(1, 2, 30, 4, "#2e4559");
      p.box(1, 2, 30, 1, bit === 1 ? "#acc6cf" : "#567086");
      p.box(5, 4, 22, 1, "#172939");
      p.box(8, 4, 16, 1, "#537389");
      p.box(3, 6, 26, 2, "#94afbc");
    }
    p.turn(1);
  }
  if (!(mask & 2)) {
    p.box(1, 23, 30, 7, "#273b51");
    p.box(1, 23, 30, 2, "#14283a");
    p.box(2, 25, 28, 1, "#465f73");
    p.box(5, 26, 22, 3, "#0e2033");
    for (let i = 6; i < 27; i += 3) p.box(i, 26, 1, 3, "#374f64");
    p.box(3, 29, 26, 1, "#587186");
  }
  const vertical = !(mask & 12) && !!(mask & 3);
  if (vertical) p.turn(1);
  if (window) {
    p.plate(2, 5, 28, 19, voidInk, lip, seam);
    p.box(4, 7, 24, 14, "#184463");
    p.box(4, 7, 24, 4, "#215879");
    p.box(4, 9, 24, 1, "#32748f");
    p.box(4, 19, 24, 2, "#328692");
    for (const x of [5, 6, 9, 16]) p.slash(x, 18, 11, "#a2fcff52");
    p.box(5, 7, 22, 1, sky);
    p.box(4, 21, 24, 1, "#96c8ce");
    p.box(14, 6, 3, 16, "#112c3c");
    p.box(15, 6, 1, 16, steel);
  } else {
    p.plate(4, 6, 24, 17, "#5b768a", lip, "#31495f");
    p.plate(7, 8, 18, 12, "#8b9fa9", "#ccdbd7", "#3d596b");
    p.box(8, 17, 16, 2, "#768d9c");
    p.box(12, 10, 8, 1, "#b4c7c6");
    p.box(11, 15, 10, 2, "#526d7e");
    p.box(13, 16, 6, 1, "#364d61");
    p.bolts(5, 8, 20, 10);
  }
}

function airlock(p: Pixel, open: boolean) {
  p.plate(0, 4, 32, 24, voidInk, steel, voidInk);
  p.box(3, 6, 26, 20, "#3c4651");
  p.hazard(3, 5, 26);
  p.hazard(3, 24, 26);
  if (open) {
    p.box(6, 8, 20, 16, "#63717b");
    for (let y = 9; y < 23; y += 3) p.box(7, y, 18, 1, "#4b5764");
  }
  for (const x of [0, 26]) {
    p.plate(x, 4, 6, 24, edge, lip, seam);
    p.box(x + 1, 8, 4, 7, voidInk);
    p.box(x + 2, 9, 2, 5, open ? sky : "#ff745d");
    p.box(x + 1, 20, 4, 4, "#718998");
  }
  if (!open) {
    for (const x of [5, 16]) {
      p.plate(x, 7, 11, 17, "#bd6541", "#f5b66b", "#713d38");
      p.box(x + 1, 9, 8, 6, "#302b38");
      p.box(x + 2, 10, 6, 4, "#43697a");
      p.box(x + 2, 10, 6, 1, "#7fd6d8");
      p.box(x + 1, 18, 7, 2, "#e28043");
      p.box(x + 2, 21, 6, 1, "#663943");
    }
    p.box(15, 7, 2, 17, voidInk);
    p.box(13, 16, 6, 4, "#3d303d");
    p.box(14, 17, 4, 1, brass);
  }
}

function cargo(p: Pixel) {
  p.plate(3, 4, 26, 25, voidInk, voidInk, voidInk);
  p.plate(4, 7, 24, 21, "#8b513d", brass, "#593842");
  p.box(6, 20, 20, 1, "#3c3340");
  p.box(6, 21, 20, 1, "#cf7647");
  p.plate(4, 4, 24, 16, "#d98a4e", "#ffcd79", "#572f34");
  p.plate(8, 6, 16, 12, "#b26a42", "#76433c", "#efae65");
  for (const x of [6, 23]) {
    p.box(x, 4, 3, 23, "#273f51");
    p.box(x + 1, 4, 1, 15, "#6891a1");
    p.box(x, 20, 3, 3, "#a2b5b4");
  }
  p.box(11, 8, 10, 2, "#844937");
  p.box(13, 12, 7, 4, "#f1dbb9");
  for (const x of [14, 16, 17]) p.box(x, 13, 1, 2, "#624a48");
  p.box(13, 23, 6, 2, "#392a35");
}

function terminal(p: Pixel, on: boolean) {
  p.plate(3, 6, 26, 23, voidInk, seam, voidInk);
  p.plate(4, 8, 24, 19, edge, lip, voidInk);
  p.plate(4, 3, 24, 15, seam, "#b4ced6", voidInk);
  p.box(6, 5, 20, 11, on ? "#105572" : "#101e31");
  if (on) {
    p.box(7, 6, 18, 1, "#9efbe2");
    for (let i = 0; i < 4; i++) p.box(8 + i * 2, 13 - i, 1, 1 + i, "#4bddd3");
    p.box(17, 9, 7, 1, sky);
    p.box(17, 11, 4, 1, "#43b5cf");
    p.box(17, 13, 6, 1, "#fff4c5");
  }
  p.box(4, 18, 24, 5, "#839cad");
  p.box(6, 19, 14, 3, seam);
  for (let x = 7; x < 20; x += 2) p.box(x, 20, 1, 1, "#a0bdc0");
  p.box(22, 19, 4, 2, on ? "#ffce79" : "#a25d43");
  p.box(7, 24, 18, 1, "#071728");
  p.box(10, 25, 12, 1, "#547389");
}

function plant(p: Pixel) {
  p.plate(9, 18, 14, 12, "#b35842", "#df8558", "#5a3540");
  p.plate(7, 16, 18, 7, "#e0945e", "#f8c67f", "#723e36");
  p.box(9, 17, 14, 3, "#48323b");
  p.box(15, 6, 2, 15, "#88af57");
  for (const [x, y, color, top] of [
    [12, 1, "#43965a", "#b3e47c"], [4, 5, "#377754", "#91d56d"], [18, 4, "#39935c", "#b7dc6e"],
    [2, 12, "#1e7454", "#62ba73"], [20, 11, "#287d57", "#78db6e"], [10, 9, "#50a95c", "#b4e96f"],
  ] as const) {
    p.plate(x, y, 10, 8, "#153f3b", "#245341", "#123641");
    p.plate(x + 1, y, 8, 6, color, top, "#1c5841");
    p.box(x + 3, y + 2, 4, 1, top);
    p.box(x + 6, y + 3, 2, 1, "#275438");
  }
}

function furnishing(p: Pixel, kind: Kind, on: boolean) {
  switch (kind) {
    case "crate": return cargo(p);
    case "plant": return plant(p);
    case "console": return terminal(p, on);
    case "chair":
      p.plate(7, 10, 18, 17, voidInk, steel, voidInk);
      p.box(12, 26, 8, 2, "#172e44");
      p.plate(9, 10, 14, 14, "#2a7883", "#61adad", "#1d4359");
      p.plate(7, 5, 18, 9, "#2b697a", "#94cacc", "#102f42");
      p.box(9, 8, 14, 2, "#3e8d99");
      for (const x of [6, 23]) p.box(x, 14, 3, 7, "#8da4b6");
      break;
    case "table":
      p.plate(1, 6, 30, 22, "#2d4558", "#64869c", voidInk);
      p.box(4, 25, 4, 4, "#1c3347");
      p.box(24, 25, 4, 4, "#1c3347");
      p.plate(1, 4, 30, 20, "#859fa9", "#ccded5", "#466276");
      p.plate(4, 6, 24, 15, "#97adb1", "#78939c", "#acc0bc");
      p.box(8, 19, 16, 1, "#6b8894");
      p.bolts(2, 6, 26, 13);
      break;
    case "lamp":
      p.plate(5, 9, 22, 15, voidInk, lip, voidInk);
      p.plate(6, 10, 20, 12, steel, lip, seam);
      p.plate(8, 11, 16, 9, on ? "#f7a447" : "#27384a", "#432e2c", "#bfc3b0");
      p.box(9, 13, 14, 5, on ? "#ffe993" : "#515467");
      p.box(10, 14, 12, 3, on ? "#fffde6" : "#777a83");
      break;
    case "spawn":
      p.plate(3, 3, 26, 26, "#083947c0", sky, "#215669");
      for (let i = 0; i < 4; i++) {
        p.box(6, 6, 7, 2, sky);
        p.box(6, 8, 2, 4, sky);
        p.turn(1);
      }
      p.box(14, 11, 4, 10, pearl);
      p.box(11, 14, 10, 4, pearl);
      break;
    case "unknown":
      p.plate(6, 5, 20, 22, "#412d50", "#ffd084", seam);
      p.box(11, 9, 10, 2, brass);
      p.box(11, 10, 2, 3, brass);
      p.box(19, 11, 2, 5, brass);
      p.box(15, 15, 6, 2, brass);
      p.box(15, 16, 2, 3, brass);
      p.box(15, 21, 2, 2, brass);
      break;
  }
}

// Survey suit. Keep the helmet, visor, backpack and boots individually readable
// at one tile, including the turn and the two halves of a stride.
function suit(p: Pixel, dir: Facing, step: number) {
  if (dir === 8) {
    p.ctx.translate(32, 0);
    p.ctx.scale(-1, 1);
  }
  const side = dir === 4 || dir === 8;
  if (side) p.plate(4, 13, 8, 12, "#dd7f40", brass, seam);
  for (const sign of [-1, 1]) {
    const x = sign < 0 ? 10 : 17;
    const y = 23 + step * sign;
    p.plate(x - 1, y, 7, 7, voidInk, seam, voidInk);
    p.box(x, y, 5, 4, "#7b919f");
    p.box(x, y, 4, 2, "#c4d4d4");
    p.box(x, y + 4, 5, 2, "#2a4055");
  }
  p.plate(7, 12, 18, 13, voidInk, voidInk, voidInk);
  p.plate(8, 13, 16, 10, lip, pearl, steel);
  p.box(9, 21, 14, 3, "#283b50");
  p.box(14, 22, 4, 1, brass);
  if (dir === 1) {
    p.plate(10, 14, 12, 10, "#c9683a", brass, seam);
    p.box(13, 17, 6, 2, voidInk);
    p.box(14, 17, 4, 1, sky);
  } else {
    p.box(12, 15, 8, 6, "#c85d34");
    p.box(13, 17, 6, 3, seam);
    p.box(14, 18, 2, 1, sky);
    p.box(17, 18, 1, 1, brass);
  }
  for (const x of side ? [11] : [5, 21]) {
    const y = 13 + (x === 5 ? 1 : -1) * step;
    p.plate(x, y, 6, 11, "#46607a", voidInk, voidInk);
    p.box(x + 1, y + 1, 4, 5, pearl);
    p.box(x + 1, y + 5, 4, 2, brass);
    p.box(x + 1, y + 8, 4, 2, "#15253a");
  }
  p.plate(6, 1, 20, 15, voidInk, voidInk, voidInk);
  p.plate(7, 2, 18, 13, lip, pearl, "#577489");
  p.box(10, 2, 12, 2, pearl);
  p.box(13, 3, 6, 1, brass);
  if (dir === 1) {
    p.plate(10, 6, 12, 7, "#8196a2", "#acbdc6", "#476074");
    p.box(12, 8, 8, 2, seam);
    p.box(14, 8, 4, 1, brass);
  } else {
    const left = side ? 15 : 9, w = side ? 11 : 14;
    p.plate(left, 5, w, 9, "#0b3246", seam, "#eef3e2");
    p.box(left + 1, 7, w - 2, 4, "#107291");
    p.box(left + 2, 7, w - 4, 2, "#39b4c5");
    p.box(left + 2, 7, 4, 1, "#b1fcff");
    p.slash(left + 2, 10, 3, sky);
    p.box(left + w - 4, 10, 2, 1, "#6cefe0");
  }
  p.plate(5, 6, 5, 7, "#eb8542", "#ffc86c", "#502d35");
  p.box(6, 8, 3, 2, "#733a37");
  if (!side) p.plate(22, 6, 5, 7, "#ed8640", brass, "#562d32");
}

export type Sprite = Kind | "player";
export function makeSprite(
  doc: Document, kind: Sprite, variant: number, dir: Facing = 2, state = false,
): HTMLCanvasElement {
  const canvas = doc.createElement("canvas");
  canvas.width = canvas.height = unit;
  const ctx = canvas.getContext("2d")!;
  const p = new Pixel(ctx);
  switch (kind) {
    case "space":
      p.box(0, 0, 32, 32, "#091627");
      for (let n = 0; n < 16; n++) {
        p.box((n * 7) % 31, (n * n + 3) % 31, 1, 1, "#67839f");
      }
      if (!variant) {
        p.box(15, 12, 1, 9, steel);
        p.box(12, 16, 7, 1, lip);
        p.box(15, 16, 1, 1, pearl);
      }
      break;
    case "floor": case "grate": case "plate": flooring(p, kind, variant); break;
    case "water": water(p, variant & 15, variant >> 4); break;
    case "wall": case "window": bulkhead(p, variant, kind === "window"); break;
    case "player": suit(p, dir, variant); break;
    default:
      if (kind !== "plant" && kind !== "unknown") p.turn(dir === 2 ? 0 : dir === 4 ? -1 : dir === 8 ? 1 : 2);
      if (kind === "door") airlock(p, state);
      else furnishing(p, kind, state);
  }
  return canvas;
}

export function enabled(prop: PropView): boolean {
  return prop.kind === "door" ? !!prop.open :
    (prop.kind === "console" || prop.kind === "lamp") && prop.lit !== false;
}
