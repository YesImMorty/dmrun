import { action, api, el, field, input, mono, muted, row } from "../tools-host";
import type { Sheet } from "../types";
import { tr } from "./copy";
import { dialog } from "./files";
import type { Plan, Tile } from "./model";
import type { DisplayTile } from "./scene";
import {
  type Appearance,
  appearance,
  type Frame,
  frameRect,
  type IconIndex,
  indexBytes,
  parseIcons,
  tileAppearance,
} from "./icon-index";

// Decode a sheet just long enough to extract the requested sprites. Keeping
// whole sheets prevents dense maps from showing a newly selected brush.
const maxSheets = 128, maxLoads = 192, maxSprites = 1024;
const maxSheetPixels = 4 * 1024 * 1024, maxDecodedPixels = 96 * 1024 * 1024;
const parallel = 3;

// Only request the files that the mapper sees. Never run the project, use
// URL tokens, persist an index with a draft or forward it to a preview VM.
async function readImage(sheet: Sheet, file: string, signal: AbortSignal) {
  const response = await fetch("/api/v1/atelier/dmi/image?path=" + encodeURIComponent(file), {
    signal,
    cache: "no-store",
    redirect: "error",
    credentials: "same-origin",
    headers: {
      Accept: "image/png",
      ...(api.token && { Authorization: "Bearer " + api.token }),
      ...(api.bridgeToken && { "X-DMRun-Token": api.bridgeToken }),
    },
  });
  signal.throwIfAborted();
  if (response.status === 401) api.onUnauthorized();
  if (!response.ok || !response.headers.get("content-type")?.startsWith("image/png")) throw Error();
  const blob = await response.blob();
  if (blob.size < 24 || blob.size > indexBytes) throw Error();
  // The sheet may have been replaced between the metadata and image calls.
  const head = new DataView(await blob.slice(0, 24).arrayBuffer());
  if (
    head.getUint32(0) !== 0x89504e47 || head.getUint32(4) !== 0x0d0a1a0a ||
    head.getUint32(12) !== 0x49484452 || head.getUint32(16) !== sheet.sheet_width ||
    head.getUint32(20) !== sheet.sheet_height
  ) throw Error();
  signal.throwIfAborted();
  const image = new Image(), url = URL.createObjectURL(blob);
  try {
    image.src = url;
    await image.decode();
    signal.throwIfAborted();
    if (image.naturalWidth !== sheet.sheet_width || image.naturalHeight !== sheet.sheet_height) throw Error();
    return image;
  } finally {
    URL.revokeObjectURL(url);
  }
}

export class ProjectIcons {
  private controller = new AbortController();
  private seen = new Set<string>();
  private failed = new Set<string>();
  private loaded = new Set<string>();
  private sprites = new Map<string, HTMLCanvasElement | undefined>();
  private tiles = new WeakMap<Tile, Appearance<HTMLCanvasElement>>();
  private pending = new Map<string, Map<string, Frame>>();
  private queue: string[] = [];
  private active = 0;
  private pixels = 0;
  private loads = 0;
  private limited = false;
  private notes = new Map<string, string>();
  private watchers = new Set<() => void>();

  constructor(readonly types: IconIndex, private invalidate: () => void) {}

  watch(fn: () => void) {
    this.watchers.add(fn);
    return () => this.watchers.delete(fn);
  }

  dispose() {
    this.controller.abort();
    this.queue.length = 0;
    this.pending.clear();
    this.sprites.clear();
    this.watchers.clear();
    this.resetTiles();
  }

  info() {
    return [
      tr("iconTypes") + " " + this.types.size,
      "DMI " + this.loaded.size + "/" + this.seen.size,
      this.failed.size ? tr("missingIcons") + " " + this.failed.size : "",
      this.limited ? tr("iconLimit") : "",
    ].filter(Boolean).join(" · ");
  }

  private note(label: string, reason: string) {
    if (this.notes.size < 64) this.notes.set(label, reason);
  }

  details() {
    if (!this.notes.size && !this.limited) return;
    const panel = el("details", "wb-icon-notes", el("summary", "", tr("iconDetails")));
    if (this.limited) panel.append(muted(tr("limitHelp")));
    for (const [label, reason] of this.notes) panel.append(el("p", "", muted(tr(reason)), mono(label)));
    return panel;
  }

  private async load(file: string) {
    this.active++;
    const { signal } = this.controller;
    let image: HTMLImageElement | undefined;
    let reason = "iconReadError";
    try {
      const sheet = await api.request<Sheet>("atelier/dmi/meta", {
        query: { path: file },
        signal,
        wrap: "meta",
      });
      signal.throwIfAborted();
      const { width, height, cols, rows, sheet_width: w, sheet_height: h } = sheet;
      if (
        ![width, height, cols, rows, w, h].every((n) => Number.isSafeInteger(n) && n > 0) ||
        width !== height || width > 128 || w !== cols * width || h !== rows * height ||
        w > 8192 || h > 8192 || !Array.isArray(sheet.states)
      ) {
        reason = "iconShape";
        throw Error();
      }
      if (w * h > maxSheetPixels || this.pixels + w * h > maxDecodedPixels) {
        reason = "iconLimit";
        this.limited = true;
        throw Error();
      }
      this.pixels += w * h;
      image = await readImage(sheet, file, signal);
      signal.throwIfAborted();
      for (const [key, frame] of this.pending.get(file)!) {
        const sprite = this.extract(sheet, image, frame);
        if (!sprite) this.note(file + " · " + JSON.stringify(frame.state), "iconStateMiss");
        this.sprites.set(key, sprite);
      }
      this.loaded.add(file);
    } catch {
      this.failed.add(file);
      this.loaded.delete(file);
      this.note(file, reason);
    } finally {
      image?.removeAttribute("src");
      this.pending.delete(file);
      this.active--;
      if (!signal.aborted) {
        if (this.queue.length) void this.load(this.queue.shift()!);
        this.resetTiles();
        this.invalidate();
        for (const fn of this.watchers) fn();
      }
    }
  }

  private frame(source?: Frame) {
    if (!source || this.controller.signal.aborted) return;
    const { file } = source;
    const key = JSON.stringify([file, source.state, source.dir]);
    if (this.sprites.has(key)) return this.sprites.get(key);
    if (this.failed.has(file)) return;
    let batch = this.pending.get(file);
    if (
      this.sprites.size >= maxSprites ||
      (!batch && (this.loads >= maxLoads || (!this.seen.has(file) && this.seen.size >= maxSheets)))
    ) {
      this.limited = true;
      return;
    }
    this.sprites.set(key, undefined);
    if (batch) {
      batch.set(key, source);
      return;
    }
    batch = new Map([[key, source]]);
    this.pending.set(file, batch);
    this.seen.add(file);
    this.loads++;
    if (this.active < parallel) void this.load(file);
    else this.queue.push(file);
  }

  private extract(sheet: Sheet, image: HTMLImageElement, source: Frame) {
    const rect = frameRect(sheet, source);
    if (!rect) return;
    const { x, y, width, height } = rect;
    const sprite = el("canvas");
    sprite.width = sprite.height = 32;
    const ctx = sprite.getContext("2d", { willReadFrequently: true });
    if (!ctx) return;
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(image, x, y, width, height, 0, 0, 32, 32);
    const pixels = ctx.getImageData(0, 0, 32, 32).data;
    if (!pixels.some((n, i) => i % 4 === 3 && n)) return;
    return sprite;
  }

  resetTiles() {
    this.tiles = new WeakMap();
  }

  cell(plan: Plan, i: number, visible?: DisplayTile) {
    const tile = plan.tiles[i];
    if (!tile) return;
    const cached = this.tiles.get(tile);
    if (cached) return cached;
    const spec = tileAppearance(plan, tile, this.types);
    const icons = {
      ground: this.frame(spec.ground),
      props: spec.props.map((p, j) => visible?.overlays[j] === "hidden" ? undefined : this.frame(p)),
    };
    this.tiles.set(tile, icons);
    return icons;
  }

  brush(path: string, dir?: number) {
    return this.frame(appearance(this.types, path.trim(), [], dir));
  }
}

export function showIconIndex(
  signal: AbortSignal,
  current: ProjectIcons | undefined,
  change: (next?: IconIndex) => void,
) {
  const file = input("", "file");
  file.accept = ".json,application/json";
  const note = el("div", "wb-feedback");
  note.setAttribute("role", "alert");
  note.hidden = true;
  const buttons = row();
  const d = dialog(
    "projectIcons",
    signal,
    muted(tr("iconGuide")),
    mono("dmrun atelier-index game.dme > icons.json"),
    field(tr("indexFile"), file),
    note,
    muted(tr("iconBoundary")),
    buttons,
  );
  if (current) {
    const details = current.details();
    if (details) d.append(details);
    buttons.append(
      muted(current.info()),
      action(tr("reloadIcons"), () => {
        change(current.types);
        d.close();
      }),
      action(tr("clearIcons"), () => {
        change();
        d.close();
      }),
    );
  }
  let ticket = 0;
  file.onchange = async () => {
    const selected = file.files?.[0];
    file.value = "";
    if (!selected) return;
    const mine = ++ticket;
    try {
      if (selected.size > indexBytes) throw Error();
      const raw = await selected.text();
      if (signal.aborted || !d.open || mine !== ticket) return;
      change(parseIcons(raw));
      d.close();
    } catch {
      if (!d.open || mine !== ticket) return;
      note.textContent = tr("badIcons");
      note.hidden = false;
      file.focus();
    }
  };
}
