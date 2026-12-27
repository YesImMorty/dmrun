import { demoImage } from "../demo-atelier";
import { studioPath } from "../paths.ts";
import { api, buildApiUrl, confirmModal, HttpError, t, toast } from "../tools-host";
import type { Sheet } from "../types";
import type { Cell } from "../sheet";
import { SpriteDoc } from "./doc";
import { dmiText } from "./dmi-text";
import { canPack, readPng, toBase64, writePng } from "./png";

export interface SpriteFile {
  path: string;
  doc: SpriteDoc;
  /** Tells the file on disk apart from the one that was opened or saved last */
  stamp: string;
  saving?: Promise<boolean>;
  view: { /** 0 fits the canvas */ zoom: number; x: number; y: number; query: string; grid?: boolean };
}
export interface Target {
  id: string;
  name: string;
}

interface SpriteEntry {
  scope: string;
  session: number;
  file: SpriteFile;
}

/** Open files with their edits. Lives in one bundle and is handed to the others, a style switch must find the same edits */
export class SpriteFiles {
  private files = new Map<string, SpriteEntry>();

  clear() {
    this.files.clear();
  }

  get(path: string) {
    return this.files.get(fileKey(path))?.file;
  }

  keep(file: SpriteFile) {
    this.files.set(fileKey(file.path), { scope: authScope(), session: api.session, file });
  }

  drop(path: string) {
    this.files.delete(fileKey(path));
  }

  isUnsaved(path: string) {
    return !!this.get(path)?.doc.dirty;
  }

  get unsaved(): string[] {
    return this.current().filter(({ doc }) => doc.dirty).map(({ path }) => path);
  }

  get anyUnsaved(): boolean {
    return this.current().some(({ doc, saving }) => doc.dirty || !!saving);
  }

  async open(path: string, signal: AbortSignal): Promise<SpriteFile> {
    const scope = authScope(), session = api.session;
    const known = this.get(path);
    // Without edits a file follows the disk, but its history and place stay as long as nothing changed there
    if (known) {
      if (known.doc.dirty || known.saving) return known;
      const stamp = await readStamp(path, signal);
      if (authScope() !== scope || api.session !== session) throw new DOMException("Stale session", "AbortError");
      if (stamp === known.stamp) return known;
    }
    const file = await loadSprite(path, signal);
    if (authScope() !== scope || api.session !== session) throw new DOMException("Stale session", "AbortError");
    const latest = this.get(path);
    if (latest) {
      if (latest.doc.dirty || latest.saving) return latest;
      file.view = latest.view;
      file.doc.select(latest.doc.at);
    }
    this.keep(file);
    return file;
  }

  private current(): SpriteFile[] {
    const scope = authScope(), session = api.session;
    const list: SpriteFile[] = [];
    for (const entry of this.files.values()) {
      if (entry.scope === scope && entry.session === session) list.push(entry.file);
    }
    return list;
  }

  /** False when the file was not written, the edits stay either way */
  async save(file: SpriteFile, target?: Target): Promise<boolean> {
    if (file.saving) return file.saving;
    file.saving = this.write(file, target);
    try {
      return await file.saving;
    } finally {
      file.saving = undefined;
      api.desk?.changed();
    }
  }

  download({ path, doc }: SpriteFile) {
    const sent = doc.states, { sheet, pixels } = doc.pack();
    return writePng(pixels, dmiText(sheet)).then((bytes) => {
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
      link.download = path.split("/").at(-1)!;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
      if (doc.states === sent) toast(t("dk_downloaded", { name: link.download }));
    });
  }

  private async write(file: SpriteFile, target?: Target) {
    const { path, doc } = file, name = path.split("/").at(-1)!;
    const scope = authScope(), session = api.session;
    // The save request replaces the file whatever is in it by now
    if (await readStamp(path) !== file.stamp) {
      if (!await confirmModal(t("dk_diskChanged", { name }), { danger: true, confirmLabel: t("dk_overwrite") })) return false;
    }
    if (authScope() !== scope || api.session !== session) throw new DOMException("Stale session", "AbortError");
    const result = await saveSprite(path, doc, target?.id).catch((error) => {
      throw error instanceof HttpError && error.status === 413 ? Error(t("dk_tooLarge", { name })) : error;
    });
    toast(t("saved") + " · " + path);
    file.stamp = await readStamp(path).catch(() => file.stamp);
    if (target) await pushSprite(path, result, target);
    return true;
  }
}

export async function loadSprite(path: string, signal: AbortSignal): Promise<SpriteFile> {
  const [sheet, bytes] = await Promise.all([
    api.request<Sheet>("atelier/dmi/meta", { query: { path }, signal, wrap: "meta" }), readBytes(path, signal),
  ]);
  const doc = new SpriteDoc(sheet, await decode(bytes));
  signal.throwIfAborted();
  return { path, doc, stamp: stampOf(bytes), view: { zoom: 0, x: 0, y: 0, query: "" } };
}

/** What is edited while the request is on its way stays unsaved */
export async function saveSprite(path: string, doc: SpriteDoc, live_push_target?: string, signal?: AbortSignal) {
  const sent = doc.states, { sheet, pixels } = doc.pack();
  const body = {
    path,
    width: doc.width,
    height: doc.height,
    states: sheet.states,
    png_base64: await encode(pixels),
    ...(live_push_target !== undefined && { live_push_target }),
  };
  const result = await api.request<{ live_push?: unknown }>("atelier/dmi/save", { method: "POST", body, signal, wrap: "result" });
  doc.saved = sent;
  return result;
}

export async function pushSprite(path: string, { live_push }: { live_push?: unknown }, { id, name }: Target, signal?: AbortSignal) {
  try {
    if (!live_push) await api.request("dev/hot-reload", { method: "POST", body: { instance_id: id, paths: [path] }, signal });
    toast(t("pushSent", { name }));
  } catch (error) {
    throw Error(t("partialPush", { error: String(error) }));
  }
}

const authScope = () => api.demo ? "demo" : "live:" + (api.token ?? "");
const fileKey = (path: string) => JSON.stringify([authScope(), api.session, path]);

async function readBytes(path: string, signal?: AbortSignal): Promise<Uint8Array> {
  if (api.demo) return Uint8Array.from(atob(demoImage(path).split(",")[1]), (letter) => letter.charCodeAt(0));
  const session = api.session;
  signal?.throwIfAborted();
  const response = await fetch(buildApiUrl("atelier/dmi/image", { path: studioPath(path) }), {
    signal,
    cache: "no-store",
    credentials: "same-origin",
    headers: {
      ...(api.token && { Authorization: "Bearer " + api.token }),
      ...(api.bridgeToken && { "X-DMRun-Token": api.bridgeToken }),
    },
  });
  signal?.throwIfAborted();
  if (session !== api.session) throw new DOMException("Stale session", "AbortError");
  if (response.status === 401) api.onUnauthorized();
  if (!response.ok) {
    const err = (await response.json().catch(() => ({}))).error;
    if (session !== api.session) throw new DOMException("Stale session", "AbortError");
    throw new HttpError(response.status, err ?? "HTTP " + response.status);
  }
  const bytes = new Uint8Array(await response.arrayBuffer());
  signal?.throwIfAborted();
  if (session !== api.session) throw new DOMException("Stale session", "AbortError");
  return bytes;
}

/** Empty when the file is gone */
async function readStamp(path: string, signal?: AbortSignal) {
  try {
    return stampOf(await readBytes(path, signal));
  } catch (error) {
    if (error instanceof HttpError && error.status === 404) return "";
    throw error;
  }
}

function stampOf(bytes: Uint8Array) {
  let a = 0x9e3779b9, b = 0x85ebca6b;
  for (const byte of bytes) {
    a = Math.imul(a ^ byte, 0x01000193);
    b = Math.imul(b ^ byte, 0x5bd1e995) ^ b >>> 13;
  }
  return [bytes.length, a >>> 0, b >>> 0].join();
}

async function decode(bytes: Uint8Array): Promise<Cell> {
  if (canPack()) {
    try {
      return await readPng(bytes);
    } catch (error) {
      console.warn(error);
    }
  }
  const picture = await createImageBitmap(new Blob([bytes as BlobPart]));
  const ctx = surface(picture.width, picture.height);
  ctx.drawImage(picture, 0, 0);
  return ctx.getImageData(0, 0, picture.width, picture.height);
}

async function encode(pixels: Cell): Promise<string> {
  if (canPack()) return toBase64(await writePng(pixels));
  const ctx = surface(pixels.width, pixels.height);
  ctx.putImageData(new ImageData(pixels.data as Uint8ClampedArray<ArrayBuffer>, pixels.width, pixels.height), 0, 0);
  return ctx.canvas.toDataURL("image/png").split(",")[1];
}

function surface(width: number, height: number) {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  return canvas.getContext("2d")!;
}
