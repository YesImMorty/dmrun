import type { AtlasManager, SpriteEntry } from "./atlas";
import { makePrefab } from "./map-doc";
import type { PrefabDto } from "./project-types";
import { icon } from "../desk/icons";
import { el } from "../tools-host";

interface Box { x: number; y: number; w: number; h: number }
const boxes = new WeakMap<object, Map<string, Box | null>>();
const THUMB = 64;

// A small sprite is drawn without its empty border, or it would be a dot in a list
export function drawDeskThumb(canvas: HTMLCanvasElement, sprite: SpriteEntry | undefined): void {
  if (canvas.width !== THUMB) canvas.width = canvas.height = THUMB;
  canvas.classList.toggle("dk-blank", !sprite);
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.clearRect(0, 0, THUMB, THUMB);
  ctx.imageSmoothingEnabled = false;
  if (!sprite || sprite.sw <= 0 || sprite.sh <= 0) return;
  const box = contentBox(sprite) ?? { x: 0, y: 0, w: sprite.sw, h: sprite.sh };
  const side = Math.max(box.w, box.h, 16);
  const scale = THUMB / side;
  try {
    ctx.drawImage(
      sprite.source, sprite.sx + box.x, sprite.sy + box.y, box.w, box.h,
      (THUMB - box.w * scale) / 2, (THUMB - box.h * scale) / 2, box.w * scale, box.h * scale,
    );
  } catch {
    canvas.classList.add("dk-blank");
  }
}

function contentBox(sprite: SpriteEntry): Box | null {
  let known = boxes.get(sprite.source);
  if (!known) boxes.set(sprite.source, known = new Map());
  const key = [sprite.sx, sprite.sy, sprite.sw, sprite.sh].join();
  let box = known.get(key);
  if (box === undefined) known.set(key, box = measure(sprite));
  return box;
}

function measure({ source, sx, sy, sw, sh }: SpriteEntry): Box | null {
  const canvas = document.createElement("canvas");
  canvas.width = sw;
  canvas.height = sh;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;
  try {
    ctx.drawImage(source, sx, sy, sw, sh, 0, 0, sw, sh);
    const { data } = ctx.getImageData(0, 0, sw, sh);
    let left = sw, top = sh, right = -1, bottom = -1;
    for (let i = 3, n = 0; i < data.length; i += 4, n++) {
      if (data[i] < 16) continue;
      const x = n % sw, y = (n - x) / sw;
      left = Math.min(left, x);
      right = Math.max(right, x);
      top = Math.min(top, y);
      bottom = y;
    }
    return right < 0 ? null : { x: left, y: top, w: right - left + 1, h: bottom - top + 1 };
  } catch {
    return null;
  }
}

export function prefabSprite(atlas: AtlasManager, prefab: PrefabDto): SpriteEntry | undefined {
  const visual = atlas.resolveVisual(prefab);
  return visual ? atlas.getSprite(visual) : atlas.getTypeThumbnail(prefab.path);
}

export function deskThumb(atlas: AtlasManager, prefab: PrefabDto | string, cls = "dk-thumb"): HTMLCanvasElement {
  const canvas = el("canvas", cls);
  const item = typeof prefab === "string" ? makePrefab(prefab) : prefab;
  const draw = () => {
    const sprite = prefabSprite(atlas, item);
    drawDeskThumb(canvas, sprite);
    return Boolean(sprite);
  };
  if (!draw()) {
    const stop = atlas.watch(() => {
      if (!canvas.isConnected || draw()) stop();
    });
  }
  return canvas;
}

export function deskIcon(name: string, title: string, run?: (e: MouseEvent) => void, size = 15): HTMLButtonElement {
  const button = el("button", "dk-ib");
  button.type = "button";
  button.append(icon(name, size));
  button.title = title;
  button.setAttribute("aria-label", title);
  if (run) button.onclick = run;
  return button;
}

export function deskButton(name: string, text: string, run: () => void, cls = "dk-btn"): HTMLButtonElement {
  const button = el("button", cls, el("span", "", text));
  button.type = "button";
  if (name) button.prepend(icon(name, 14));
  button.onclick = run;
  return button;
}
