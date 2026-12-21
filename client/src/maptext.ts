// maptext: HTML that BYOND draws on the map in a box (maptext_width x
// maptext_height, at maptext_x/y). Styles come from the map control's `style`
// in the game's skin (tg: .maptext, .center, ...), fonts from the .ttf files
// the game references (BYOND offers every font in the resource cache by its
// family name). Layout stays in game pixels; rasterization uses more texels
// per game pixel for HiDPI presentation. Rich markup can use an SVG
// <foreignObject> when the Canvas text path cannot reproduce its layout.

import { applyColorMatrices, colorMatrix, type Color } from './color.js';
import { outlineStyle } from './sanitize.js';

const XHTML = 'http://www.w3.org/1999/xhtml';

/** A font's family aliases, from the TrueType/OpenType name table. */
function sfntFamilies(data: ArrayBuffer): string[] {
  const v = new DataView(data);
  if (v.byteLength < 12) return [];
  const tables = v.getUint16(4);
  if (12 + tables * 16 > v.byteLength) return [];
  for (let i = 0; i < tables; i++) {
    const rec = 12 + i * 16;
    const tag = String.fromCharCode(v.getUint8(rec), v.getUint8(rec + 1), v.getUint8(rec + 2), v.getUint8(rec + 3));
    if (tag !== 'name') continue;
    const at = v.getUint32(rec + 8);
    const end = at + v.getUint32(rec + 12);
    return fontNameTable(v, at, end);
  }
  return [];
}

function fontNameTable(v: DataView, at: number, end: number): string[] {
  if (end > v.byteLength || at + 6 > end) return [];
  const count = v.getUint16(at + 2), strings = at + v.getUint16(at + 4);
  if (at + 6 + count * 12 > end) return [];
  const families = new Set<string>();
  let fullName = '';
  for (let j = 0; j < count; j++) {
    const r = at + 6 + j * 12;
    const platform = v.getUint16(r), nameId = v.getUint16(r + 6), length = v.getUint16(r + 8), offset = v.getUint16(r + 10);
    if (![1, 4, 16].includes(nameId) || ![0, 1, 3].includes(platform)) continue;
    if (!length || strings + offset + length > end) continue;
    let name = '';
    if (platform === 3 || platform === 0) {
      if (length % 2) continue;
      for (let k = 0; k < length; k += 2) name += String.fromCharCode(v.getUint16(strings + offset + k));
    } else {
      for (let k = 0; k < length; k++) name += String.fromCharCode(v.getUint8(strings + offset + k));
    }
    name = name.trim();
    if (!name) continue;
    if (nameId === 4) fullName ||= name;
    else families.add(name);
  }
  return families.size ? [...families] : fullName ? [fullName] : [];
}

const NAME_TAG = 0x6e616d65;

/** Extract only the part of a decompression stream containing the name table. */
async function compressedFontNames(data: ArrayBuffer, format: 'deflate' | 'brotli', start: number, size: number): Promise<string[]> {
  if (format === 'brotli' || !size || size > 1024 * 1024 || start + size > 64 * 1024 * 1024) return [];
  try {
    const stream = new Blob([data]).stream().pipeThrough(new DecompressionStream(format as CompressionFormat));
    const reader = stream.getReader(), table = new Uint8Array(size);
    let offset = 0;
    try {
      while (offset < start + size) {
        const { done, value } = await reader.read();
        if (done) return [];
        const from = Math.max(0, start - offset), to = Math.min(value.length, start + size - offset);
        if (from < to) table.set(value.subarray(from, to), offset + from - start);
        offset += value.length;
      }
      return fontNameTable(new DataView(table.buffer), 0, size);
    } finally {
      await reader.cancel();
    }
  } catch { return []; }
}

/** WOFF2 puts the transformed tables into one Brotli stream in directory order.
 * Only the outline and metric tables can be transformed. The name table needs
 * no reconstruction. See WOFF2 §4.1, https://www.w3.org/TR/WOFF2/. */
function woff2Families(data: ArrayBuffer, v: DataView): Promise<string[]> | string[] {
  if (v.byteLength < 48 || v.getUint32(4) === 0x74746366) return []; // Font collections have an additional directory.
  let cursor = 48;
  const base128 = () => {
    let result = 0;
    for (let i = 0; i < 5; i++) {
      const byte = v.getUint8(cursor++);
      result = result * 128 + (byte & 127);
      if (result > 0xffffffff) break;
      if ((byte & 128) === 0) return result;
    }
    throw new RangeError('Invalid WOFF2 table length');
  };
  let offset = 0, nameAt = 0, nameSize = 0;
  try {
    const count = v.getUint16(12);
    for (let i = 0; i < count; i++) {
      const flags = v.getUint8(cursor++), tag = flags & 63, version = flags >> 6;
      let name = tag === 5;
      if (tag === 63) {
        name = v.getUint32(cursor) === NAME_TAG;
        cursor += 4;
      }
      const original = base128();
      const transformed = (tag === 10 || tag === 11) ? version !== 3 : version !== 0;
      const length = transformed ? base128() : original;
      if (name && !transformed) { nameAt = offset; nameSize = length; }
      offset += length;
    }
    const end = cursor + v.getUint32(20);
    if (nameSize && end <= v.byteLength) return compressedFontNames(data.slice(cursor, end), 'brotli', nameAt, nameSize);
  } catch { /* malformed directory */ }
  return [];
}

async function readFontFamilies(data: ArrayBuffer): Promise<string[]> {
  const v = new DataView(data);
  if (v.byteLength < 12) return [];
  const signature = v.getUint32(0);
  if (signature === 0x774f4632) return woff2Families(data, v);
  if (signature !== 0x774f4646) return sfntFamilies(data);
  if (v.byteLength < 44) return [];
  const count = v.getUint16(12);
  if (44 + count * 20 > v.byteLength) return [];
  for (let i = 0; i < count; i++) {
    const rec = 44 + i * 20;
    if (v.getUint32(rec) !== NAME_TAG) continue;
    const at = v.getUint32(rec + 4), compressed = v.getUint32(rec + 8), size = v.getUint32(rec + 12);
    if (at + compressed > v.byteLength) return [];
    if (compressed === size) return fontNameTable(v, at, at + size);
    return compressedFontNames(data.slice(at, at + compressed), 'deflate', 0, size);
  }
  return [];
}

/** Fonts must be embedded in the SVG fallback image: it is a separate document
 * and cannot see the page's FontFaceSet. Encode data URLs lazily so initial
 * font load and Canvas-rasterized maptext never pay megabyte base64 costs. */
interface FontSource {
  family: string;
  familyLower: string;
  path: string;
  url: string;
  data: ArrayBuffer;
}
const fontSources = new Map<string, FontSource>();
let fontRevision = 0;
const pixelFamilies = new Set<string>();

function cssString(value: string): string {
  // Quote names with dimension-like words (e.g. "12px") and escape raw CSS
  // terminators so the same rule is safe to put in an iframe or SVG.
  return '"' + value.replace(/["\\<\x00-\x1f\x7f]/g, char => '\\' + char.charCodeAt(0).toString(16) + ' ') + '"';
}

/** A sandboxed browse iframe has its own FontFaceSet. HTTP URLs let it
 * reuse cached font bytes without embedding the whole font in srcdoc.
 * Pixel fonts declare `font-weight:100 900` so legacy `font: bold 12px` rules
 * in tooltip.html do not trigger blurry synthetic faux-bold on bitmap glyphs. */
export function tooltipFontFaces(origin: string): string {
  return [...fontSources.values()].map(({ family, familyLower, url }) => {
    const weight = pixelFamilies.has(familyLower) ? 'font-weight:100 900;' : '';
    return `@font-face{font-family:${cssString(family)};src:url(${cssString(new URL(url, origin).href)});${weight}}`;
  }).join('\n');
}

function base64(data: ArrayBuffer): string {
  const bytes = new Uint8Array(data);
  let out = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    out += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(out);
}

function fontDataUrl(path: string, data: ArrayBuffer): { url: string; format: string } {
  const magic = new Uint8Array(data, 0, Math.min(4, data.byteLength));
  const tag = String.fromCharCode(...magic);
  const ext = /\.(woff2?)(?:[?#]|$)/i.exec(path)?.[1]?.toLowerCase();
  const format = tag === 'OTTO' ? 'opentype'
    : tag === 'wOFF' ? 'woff'
    : tag === 'wOF2' ? 'woff2'
    : tag === 'true' || (magic[0] === 0 && magic[1] === 1) ? 'truetype'
    : ext ?? 'truetype';
  const mime = format === 'truetype' ? 'font/ttf'
    : format === 'opentype' ? 'font/otf'
    : format === 'woff2' ? 'font/woff2'
    : format === 'woff' ? 'font/woff'
    : 'application/vnd.ms-fontobject';
  return { url: `data:${mime};base64,${base64(data)}`, format };
}

const fontCssCache = new Map<FontSource, string>();
const MAX_FONT_CSS = 32 * 1024 * 1024;
let fontCssBytes = 0;

function lazyFontCss(src: FontSource): string {
  const hit = fontCssCache.get(src);
  if (hit !== undefined) {
    fontCssCache.delete(src);
    fontCssCache.set(src, hit);
    return hit;
  }
  const { url: dataUrl, format } = fontDataUrl(src.path, src.data);
  const css = `@font-face{font-family:${cssString(src.family)};src:url(${dataUrl}) format("${format}");}`;
  if (css.length <= MAX_FONT_CSS) {
    for (const [old, value] of fontCssCache) {
      if (fontCssBytes + css.length <= MAX_FONT_CSS) break;
      fontCssBytes -= value.length;
      fontCssCache.delete(old);
    }
    fontCssCache.set(src, css);
    fontCssBytes += css.length;
  }
  return css;
}

function fontFamilies(family: string): string[] {
  return (family.match(/"[^"]*"|'[^']*'|[^,]+/g) ?? []).map(value => value.trim().replace(/^(['"])(.*)\1$/, '$2'));
}

function hasText(el: Element): boolean {
  return [...el.childNodes].some(node => node.nodeType === Node.TEXT_NODE && node.textContent?.trim());
}

function hasPixelFont(css: string): boolean {
  return fontFamilies(css).some(family => pixelFamilies.has(family.toLowerCase()));
}

const pendingFonts = new Map<string, Promise<boolean>>();
const fontFiles = new Map<string, Promise<{ data: ArrayBuffer; names: string[] }>>();

function fetchFont(url: string) {
  let pending = fontFiles.get(url);
  if (!pending) {
    pending = (async () => {
      const response = await fetch(url);
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const data = await response.arrayBuffer();
      return { data, names: await readFontFamilies(data) };
    })().catch(error => { fontFiles.delete(url); throw error; });
    fontFiles.set(url, pending);
  }
  return pending;
}

async function registerFont(path: string, url: string, declared: readonly string[]): Promise<boolean> {
  try {
    const { data, names } = await fetchFont(url);
    const filename = path.split('/').at(-1)!.replace(/\.(ttf|otf|woff2?)$/i, '').replace(/_/g, ' ');
    const families = new Set([...declared, ...names]);
    if (!families.size) {
      const magic = new Uint8Array(data, 0, Math.min(4, data.byteLength));
      if (!/^(?:wOFF|wOF2)$/.test(String.fromCharCode(...magic))) {
        fontFiles.delete(url);
        throw new Error('Missing font family name');
      }
      families.add(filename);
    }
    for (const name of families) {
      const short = /^(Fusion Pixel \d+px) .+$/i.exec(name)?.[1];
      if (short) families.add(short);
    }
    const faces = await Promise.allSettled([...families].map(async family => {
      const familyLower = family.toLowerCase();
      const key = JSON.stringify([url, familyLower]);
      if (fontSources.has(key)) return null;
      // FontFace takes the literal family name. The CSS quoting used for
      // generated rules would register a different name containing quotes.
      const face = await new FontFace(family, data).load();
      return { key, face, source: { family, familyLower, path, url, data } };
    }));
    let changed = false;
    for (const result of faces) {
      if (result.status === 'rejected') {
        console.warn(`Maptext font "${path}" alias could not be loaded.`, result.reason);
        continue;
      }
      const alias = result.value;
      if (!alias || fontSources.has(alias.key)) continue;
      document.fonts.add(alias.face);
      fontSources.set(alias.key, alias.source);
      const isIconFont = /^(?:font\s*awesome|fa-)/i.test(alias.source.family)
        || /\bfa-(?:regular|solid|brands|v4)/i.test(path);
      if (!isIconFont && (/\.(ttf|otf)$/i.test(path)
        || /pixel|tinyunicode|spess font|pixellari|grand9k|vcr osd|fixedsys|small fonts|bitmap/i.test(alias.source.family))) {
        pixelFamilies.add(alias.source.familyLower);
      }
      changed = true;
    }
    if (!changed) {
      if (faces.every(result => result.status === 'rejected')) fontFiles.delete(url);
      return false;
    }
    fontRevision++;
    revision++;
    return true;
  } catch (error) {
    console.warn(`Maptext font "${path}" could not be loaded. Using a fallback font.`, error);
    return false;
  }
}

/** Resolve after every font settles. Notify as each file becomes available. */
export async function loadFonts(paths: string[], url: (p: string) => string, onReady?: () => void,
                                aliases: string | readonly string[] = []): Promise<void> {
  const declared = typeof aliases === 'string' ? [aliases] : aliases;
  await Promise.all([...new Set(paths)].map(async path => {
    let src: string;
    try { src = url(path); }
    catch (error) { console.warn(`Invalid maptext font path "${path}".`, error); return; }
    const key = JSON.stringify([src, declared]);
    let task = pendingFonts.get(key);
    if (!task) {
      task = registerFont(path, src, declared).finally(() => pendingFonts.delete(key));
      pendingFonts.set(key, task);
    }
    if (await task) onReady?.();
  }));
}

/** Scope selectors to the relevant output element and collect the classes they use. */
export function maptextStyle(css: string, scope: string, classes?: Set<string>): string {
  return css.replace(/\/\*[\s\S]*?\*\//g, '').split('}').map((rule) => {
    const [sel, body] = rule.split('{');
    if (!body || sel.trim().startsWith('@')) return '';
    for (const match of sel.matchAll(/\.([\p{L}\p{N}_-]+)/gu)) classes?.add(match[1]);
    const decls = body.replace(/-dm-text-outline\s*:\s*([^;]+);?/gi, (_, value: string) => {
      const outline = outlineStyle(value);
      return outline ? `${outline};` : '';
    });
    const scoped = sel.split(',').map((s) => `${scope} ${s.trim()}`).join(', ');
    return `${scoped} {${decls}}`;
  }).join('\n');
}

/** Font faces in a skin can name a family independently of the file metadata. */
export function skinFontFaces(css: string): Array<{ family: string; file: string }> {
  const faces = [];
  for (const [, body] of css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/@font-face\s*\{([^{}]+)\}/gi)) {
    const family = fontFamilies(/(?:^|;)\s*font-family\s*:\s*([^;]+)/i.exec(body)?.[1] ?? '')[0];
    const file = /(?:^|;)\s*src\s*:[^;]*?url\(\s*(?:"([^"]+)"|'([^']+)'|([^)'"]+?))\s*\)/i.exec(body);
    const path = file && (file[1] ?? file[2] ?? file[3]);
    if (family && path && /\.(ttf|otf|woff2?)$/i.test(path) && !/[:\\?#]/.test(path)
        && !path.startsWith('//') && !path.split('/').some(part => part === '..')) {
      faces.push({ family, file: path.replace(/^\/?(?:rsc\/)?/, '').replace(/^\.\//, '') });
    }
  }
  return faces;
}

export interface MaptextItem {
  key: string;
  html: string;
  /** Box in canvas pixels: left, top, width, height. */
  x: number; y: number; w: number; h: number;
  alpha: number;
}

/** Content the rasterizer needs; the canvas renderer passes MaptextOp fields. */
export interface MaptextRasterRequest {
  html: string;
  w: number;
  h: number;
  colors?: Color[];
}

/** A rasterized box plus its offset from the box's top-left: visible overflow
 * (text shadows, lines below maptext_height) extends the canvas. */
export interface MaptextRaster {
  canvas: HTMLCanvasElement;
  x: number;
  y: number;
  /** Logical extent including overflow and outline padding. */
  width: number;
  height: number;
  pixelated?: boolean;
}

export function maptextRasterScale(displayScale: number, pixelated = false): number {
  return pixelated
    ? Math.min(4, Math.max(1, Math.round(displayScale)))
    : Math.min(4, Math.max(2, Math.ceil(displayScale)));
}

/** A render target must retain text texels through every downstream consumer. */
export function maptextSurfaceNodes(
  nodes: ReadonlyMap<string, { sources: readonly string[] }>,
  textNodes: ReadonlySet<string>,
  blocked?: ReadonlySet<string>,
): Set<string> {
  const consumers = new Map<string, string[]>();
  for (const [id, node] of nodes) {
    for (const source of node.sources) {
      const list = consumers.get(source) ?? [];
      list.push(id);
      consumers.set(source, list);
    }
  }
  const result = new Set<string>();
  for (const id of textNodes) {
    if (!blocked?.has(id)) result.add(id);
  }
  for (const id of result) {
    for (const consumer of consumers.get(id) ?? []) {
      if (!blocked?.has(consumer)) result.add(consumer);
    }
  }
  return result;
}

/** Place the padded raster in the same y-up space as the appearance. */
export function maptextRasterPosition(
  left: number, bottom: number, box: { mx: number; my: number; h: number }, raster: MaptextRaster,
): [number, number] {
  return [left + box.mx + raster.x, bottom + box.my + box.h - raster.y - raster.height];
}

/** Convert the same box to the DOM layer's top-down coordinates. */
export function maptextDomPosition(
  left: number, bottom: number, height: number, box: { mx: number; my: number; h: number },
): [number, number] {
  return [left + box.mx, height - (bottom + box.my + box.h)];
}

/** Expand CSS `font:` shorthand inside opening HTML tags' inline `style`
 * attributes into explicit longhands (`font-style`, `font-weight`, `font-size`,
 * `line-height`, `font-family`) before sanitization so `safeStyle` preserves
 * BYOND status display LED markup like `font:12pt 'TinyUnicode'` (including
 * TGstation's missing-semicolon marquee `font:12pt 'TinyUnicode'text-align:right`). */
export function expandInlineFontShorthand(html: string): string {
  if (!/(?:^|[;"'\s])font\s*:/i.test(html)) return html;
  const expandCss = (css: string): string => {
    const out: string[] = [];
    // Quote-aware split on `;`.
    const decls: string[] = [];
    let start = 0, quote = '';
    for (let i = 0; i < css.length; i++) {
      const ch = css[i];
      if (quote) {
        if (ch === quote) quote = '';
      } else if (ch === '"' || ch === "'") {
        quote = ch;
      } else if (ch === ';') {
        decls.push(css.slice(start, i));
        start = i + 1;
      }
    }
    if (start < css.length) decls.push(css.slice(start));

    for (const rawDecl of decls) {
      const colon = rawDecl.indexOf(':');
      if (colon < 0) { if (rawDecl.trim()) out.push(rawDecl); continue; }
      const prop = rawDecl.slice(0, colon).trim().toLowerCase();
      const val = rawDecl.slice(colon + 1).trim();
      if (prop !== 'font' || !val) { out.push(rawDecl); continue; }

      let pos = 0;
      let styleVal = '', weightVal = '', sizeVal = '', lhVal = '';
      while (pos < val.length) {
        while (pos < val.length && /\s/.test(val[pos])) pos++;
        if (pos >= val.length || val[pos] === "'" || val[pos] === '"') break;
        const tokStart = pos;
        while (pos < val.length && !/\s/.test(val[pos])) pos++;
        const tok = val.slice(tokStart, pos);
        const low = tok.toLowerCase();
        if (low === 'italic' || low === 'oblique') { styleVal = low; continue; }
        if (low === 'bold' || low === 'bolder' || low === 'lighter' || /^[1-9]00$/.test(low)) { weightVal = low; continue; }
        if (low === 'normal' || low === 'small-caps') continue;
        const slash = tok.indexOf('/');
        const szPart = slash >= 0 ? tok.slice(0, slash) : tok;
        const lhPart = slash >= 0 ? tok.slice(slash + 1) : '';
        if (/^(?:\d+(?:\.\d+)?|\.\d+)(?:px|pt|em|rem|%)$/i.test(szPart)) {
          sizeVal = szPart;
          if (lhPart && /^(?:normal|(?:\d+(?:\.\d+)?|\.\d+)(?:px|pt|em|rem|%)?)$/i.test(lhPart)) {
            lhVal = lhPart;
          }
          break;
        }
        pos = tokStart;
        break;
      }

      if (!sizeVal) { out.push(rawDecl); continue; }
      if (styleVal) out.push(`font-style:${styleVal}`);
      if (weightVal) out.push(`font-weight:${weightVal}`);
      out.push(`font-size:${sizeVal}`);
      if (lhVal) out.push(`line-height:${lhVal}`);

      const rest = val.slice(pos).trim();
      if (rest) {
        // Recover a property glued after a closing quote with no semicolon (e.g. `'TinyUnicode'text-align:right`).
        const glued = /^((?:(?:"[^"]*"|'[^']*'|[^,:;]+)(?:\s*,\s*(?:"[^"]*"|'[^']*'|[^,:;]+))*?))\s*([a-z][a-z-]*\s*:\s*[^;]+)$/i.exec(rest);
        if (glued && /['"]\s*$/.test(glued[1])) {
          out.push(`font-family:${glued[1].trim()}`);
          out.push(glued[2].trim());
        } else {
          out.push(`font-family:${rest}`);
        }
      }
    }
    return out.join(';');
  };

  // Walk HTML tags safely so text content outside `<...>` is never rewritten.
  let result = '';
  let i = 0;
  while (i < html.length) {
    const lt = html.indexOf('<', i);
    if (lt < 0) { result += html.slice(i); break; }
    result += html.slice(i, lt);
    let end = lt + 1;
    let q = '';
    while (end < html.length) {
      const ch = html[end];
      if (q) { if (ch === q) q = ''; }
      else if (ch === '"' || ch === "'") q = ch;
      else if (ch === '>') break;
      end++;
    }
    if (end >= html.length) { result += html.slice(lt); break; }
    const tag = html.slice(lt, end + 1);
    if (!tag.startsWith('</') && !tag.startsWith('<!') && /\bstyle\s*=/i.test(tag)) {
      result += tag.replace(/\b(style\s*=\s*)(?:"([^"]*)"|'([^']*)')/gi, (_m, prefix: string, dq?: string, sq?: string) => {
        if (dq !== undefined) return `${prefix}"${expandCss(dq)}"`;
        return `${prefix}'${expandCss(sq ?? '')}'`;
      });
    } else {
      result += tag;
    }
    i = end + 1;
  }
  return result;
}

// BYOND uses inline alignment for the whole maptext box. Text normally
// grows upward from maptext_y, including HUD screentips and Runechat.
function readAlignment(el: HTMLElement): { align: string; vertical: string } {
  let align = '', vertical = '';
  for (const child of el.querySelectorAll('*')) {
    // Align inline images within their line without moving the maptext box.
    if (child.localName === 'img') continue;
    const style = getComputedStyle(child);
    if (!align) {
      const htmlAlign = child.getAttribute?.('align')?.toLowerCase();
      if (htmlAlign && ['center', 'right', 'end'].includes(htmlAlign)) align = htmlAlign;
      else if (child.localName === 'center' || style.textAlign === '-webkit-center') align = 'center';
      else if (['center', 'right', 'end'].includes(style.textAlign)) align = style.textAlign;
    }
    if (!vertical) {
      const valign = child.getAttribute?.('valign')?.toLowerCase();
      const v = valign || style.verticalAlign;
      if (v === 'top' || v === 'text-top') vertical = 'start';
      else if (v === 'middle' || v === 'center') vertical = 'center';
      else if (v === 'bottom' || v === 'text-bottom') vertical = 'end';
    }
    if (align && vertical) break;
  }
  return { align, vertical: vertical || 'end' };
}

export function maptextAlignment(el: HTMLElement) {
  const { align, vertical } = readAlignment(el);
  el.style.textAlign = align;
  el.style.alignContent = vertical;
  return { align, vertical };
}

// There is no direct HTML-to-canvas API. The rasterizer serializes the
// sanitized subtree into XHTML inside an SVG <foreignObject> and loads it as an
// image, which is the only browser path that keeps rich text, skin CSS and the
// game's fonts. Chromium and Firefox do not taint canvases that contain such
// images (same-origin, no external resources); WebKit still may, in which case
// color tinting warns and the unfiltered pixels are kept.

// Rasterized maptext changes what a frame looks like even when the server sent
// no new view, so render caches include this revision.
let revision = 0;
export function maptextRevision(): number {
  return revision;
}
let scopedCss = '';
let cssRevision = 0;
/** Give the rasterizer the map control's scoped maptext CSS (skin `.maptext`
 * rules and the like). */
export function setMaptextCss(css: string): void {
  if (css === scopedCss) return;
  scopedCss = css;
  cssRevision++;
  revision++;
}

interface RasterEntry {
  raster?: MaptextRaster;
  failed?: boolean;
}

interface MaptextMetrics {
  align: string;
  vertical: string;
  width: number;
  height: number;
  pad: number;
  families: Set<string>;
}

const MAX_RASTERS = 256;
const MAX_RASTER_BYTES = 32 * 1024 * 1024;
const MAX_COLORED = 128;
const MAX_COLORED_BYTES = 16 * 1024 * 1024;
const MAX_PENDING = 16;

class RasterCache<T extends RasterEntry> {
  private entries = new Map<string, T>();
  private bytes = 0;

  constructor(private limit: number, private byteLimit: number) {}

  get(key: string): T | undefined {
    const entry = this.entries.get(key);
    if (entry) {
      this.entries.delete(key);
      this.entries.set(key, entry);
    }
    return entry;
  }

  set(key: string, entry: T): void {
    this.entries.set(key, entry);
    this.bytes += this.size(entry);
    for (const [oldKey, old] of this.entries) {
      if (this.entries.size <= this.limit && this.bytes <= this.byteLimit) break;
      this.entries.delete(oldKey);
      this.bytes -= this.size(old);
    }
  }

  clear(): void {
    this.entries.clear();
    this.bytes = 0;
  }

  private size(entry: T): number {
    return entry.raster ? entry.raster.canvas.width * entry.raster.canvas.height * 4 : 0;
  }
}

/** Keep even an unusually large HTML box within the canvas and cache budgets. */
function rasterDensity(width: number, height: number, requested: number): number {
  while (requested > 1 && width * height * requested ** 2 * 4 > MAX_COLORED_BYTES) requested--;
  return requested;
}

const XML_ESCAPE: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' };

interface TextShadowSpec {
  color: string;
  dx: number;
  dy: number;
  blur: number;
}

const UNSUPPORTED_FAST_TAGS = new Set([
  'SVG', 'TABLE', 'THEAD', 'TBODY', 'TR', 'TD', 'TH',
  'UL', 'OL', 'LI', 'HR', 'CANVAS', 'VIDEO', 'INPUT', 'BUTTON', 'SELECT', 'TEXTAREA',
]);
const ALLOWED_DISPLAY = new Set(['inline', 'block', 'inline-block', 'inline-flex']);

function parseTextShadows(raw: string): TextShadowSpec[] | null {
  if (!raw || raw === 'none') return [];
  const parts = raw.split(/,(?![^(]*\))/);
  const out: TextShadowSpec[] = [];
  for (const part of parts) {
    const m = /^\s*([a-z]+\([^)]+\)|#[a-f\d]+|[a-z]+)\s+(-?[\d.]+)px\s+(-?[\d.]+)px(?:\s+([\d.]+)px)?\s*$/i.exec(part);
    if (!m) return null;
    out.push({ color: m[1], dx: parseFloat(m[2]), dy: parseFloat(m[3]), blur: m[4] ? parseFloat(m[4]) : 0 });
  }
  return out;
}

const graphemes = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter(undefined, { granularity: 'grapheme' }) : null;

function collectVisualSegments(
  node: Text,
  preserveWs: boolean,
  range: Range,
): Array<{ text: string; rect: DOMRect }> {
  const raw = node.data;
  if (!raw) return [];
  range.selectNodeContents(node);
  const allRects = range.getClientRects();
  if (allRects.length === 0) return [];
  const segs: Array<{ text: string; rect: DOMRect }> = [];
  const append = (from: number, to: number) => {
    // CSS normal whitespace collapses ASCII spaces. Ideographic space and
    // NBSP retain their own advances, including at the ends of a CJK line.
    const collapsible = /[ \t\r\n\f]/;
    if (!preserveWs) {
      while (from < to && collapsible.test(raw[from])) from++;
      while (to > from && collapsible.test(raw[to - 1])) to--;
    } else if (raw[to - 1] === '\n') to--;
    if (to <= from) return;
    range.setStart(node, from);
    range.setEnd(node, to);
    const rect = range.getClientRects()[0];
    if (!rect || rect.width <= 0 || rect.height <= 0) return;
    const text = raw.slice(from, to);
    segs.push({ rect, text: preserveWs ? text : text.replace(/[ \t\r\n\f]+/g, ' ') });
  };
  if (allRects.length === 1) {
    append(0, raw.length);
    return segs;
  }
  // Ask layout for visual line breaks at grapheme boundaries. A variation
  // selector or surrogate pair must travel with its ideograph.
  const ends = [0];
  if (graphemes) {
    for (const { index, segment } of graphemes.segment(raw)) ends.push(index + segment.length);
  } else {
    for (const char of raw) ends.push(ends[ends.length - 1] + char.length);
  }
  for (let start = 0; start < ends.length - 1;) {
    let lo = start + 1, hi = ends.length - 1;
    range.setStart(node, ends[start]);
    while (lo < hi) {
      const mid = (lo + hi + 1) >>> 1;
      range.setEnd(node, ends[mid]);
      if (range.getClientRects().length <= 1) lo = mid;
      else hi = mid - 1;
    }
    append(ends[start], ends[lo]);
    start = lo;
  }
  return segs;
}

/** The DOM and rasterizer must measure the same decoded intrinsic image size. */
export async function decodeInlineImages(root: ParentNode): Promise<void> {
  await Promise.all(Array.from(root.querySelectorAll('img'), async image => {
    try { await image.decode(); }
    catch { image.remove(); }
  }));
}

/** Keeps one element per maptext, updating only what changed, and rasterizes
 * maptext that belongs inside a filtered drawing surface. */
export class MaptextLayer {
  private items = new Map<string, {
    el: HTMLDivElement; html: string; box: string; css: number; fonts: number;
    pixelated?: boolean; painted?: MaptextRaster;
  }>();
  private warnedTaint = false;
  private displayScale = 2;
  private metrics = new Map<string, TextMetrics>();
  private styles = new Map<string, { align: string; vertical: string; pixelated?: boolean }>();
  private rasterFontRevision = fontRevision;
  private rasters = new RasterCache(MAX_RASTERS, MAX_RASTER_BYTES);
  private colored = new RasterCache(MAX_COLORED, MAX_COLORED_BYTES);
  private pending = new Set<string>();
  private everFailed = false;
  private frameBudgetActive = false;
  private frameBudgetMs = Infinity;
  private frameBudgetCount = Infinity;
  private frameBudgetStart = 0;
  private frameRasterCount = 0;
  private deferredRaster = false;

  setDisplayScale(displayScale: number): void {
    this.displayScale = displayScale;
  }

  getDisplayScale(): number {
    return this.displayScale;
  }

  beginFrame(budgeted: boolean, maxMs = 3, maxCount = 6): void {
    this.frameBudgetActive = budgeted;
    this.frameBudgetMs = budgeted ? maxMs : Infinity;
    this.frameBudgetCount = budgeted ? maxCount : Infinity;
    this.frameBudgetStart = budgeted ? performance.now() : 0;
    this.frameRasterCount = 0;
    this.deferredRaster = false;
  }

  endFrame(): boolean {
    this.frameBudgetActive = false;
    const hadDeferred = this.deferredRaster;
    this.deferredRaster = false;
    if (hadDeferred) revision++;
    return hadDeferred;
  }

  hasDomItems(): boolean {
    return this.items.size > 0;
  }

  hasFailedRasters(): boolean {
    return this.everFailed;
  }

  hasRaster(item: MaptextRasterRequest): boolean {
    if (this.rasterFontRevision !== fontRevision) return false;
    return !!this.rasters.get(this.rasterKey(item))?.raster;
  }

  constructor(private root: HTMLDivElement, private sanitize: (html: string) => DocumentFragment) {}

  update(list: MaptextItem[], rasterizePixels = false) {
    if (list.length === 0 && this.items.size === 0) return;
    const seen = new Set<string>();
    const changed: MaptextItem[] = [];
    const pixels = rasterizePixels && pixelFamilies.size > 0;
    for (const it of list) {
      seen.add(it.key);
      let entry = this.items.get(it.key);
      if (!entry) {
        const el = document.createElement('div');
        el.className = 'mt';
        this.root.append(el);
        entry = { el, html: '', box: '', css: -1, fonts: -1 };
        this.items.set(it.key, entry);
      }
      if (entry.html !== it.html || entry.css !== cssRevision || entry.fonts !== fontRevision) {
        entry.css = cssRevision;
        entry.fonts = fontRevision;
        entry.pixelated = undefined;
        entry.painted = undefined;
        entry.el.replaceChildren(this.sanitize(expandInlineFontShorthand(it.html)));
        entry.html = it.html;
        entry.el.style.textAlign = '';
        changed.push(it);
      } else if (pixels && entry.pixelated === undefined) {
        changed.push(it);
      }
      const box = `${it.x},${it.y},${it.w},${it.h},${it.alpha}`;
      if (entry.box !== box) {
        Object.assign(entry.el.style, { left: `${it.x}px`, top: `${it.y}px`, width: `${it.w}px`, height: `${it.h}px`, opacity: String(it.alpha) });
        entry.box = box;
      }
    }
    // Batch computed-style reads after all DOM writes, before painting any canvases.
    const reads = changed.map(it => {
      const entry = this.items.get(it.key)!;
      const key = [cssRevision, fontRevision, it.w, it.h, it.html].join('|');
      let style = this.styles.get(key);
      if (!style) {
        style = readAlignment(entry.el);
        if (this.styles.size >= 512) this.styles.clear();
        this.styles.set(key, style);
      }
      if (pixels) style.pixelated ??= [entry.el, ...entry.el.querySelectorAll('*')].some(el =>
        hasText(el) && hasPixelFont(getComputedStyle(el).fontFamily));
      return { entry, style };
    });
    for (const { entry, style } of reads) {
      entry.el.style.textAlign = style.align;
      entry.el.style.alignContent = style.vertical;
      entry.pixelated = style.pixelated;
    }
    for (const it of list) {
      const entry = this.items.get(it.key)!;
      if (pixels) {
        if (entry.pixelated) {
          const raster = this.raster(it);
          if (raster?.pixelated && raster !== entry.painted) {
            const canvas = document.createElement('canvas');
            canvas.width = raster.canvas.width;
            canvas.height = raster.canvas.height;
            const ctx = canvas.getContext('2d');
            if (ctx) {
              Object.assign(canvas.style, {
                position: 'absolute', left: `${raster.x}px`, top: `${raster.y}px`, width: `${raster.width}px`, height: `${raster.height}px`,
                imageRendering: 'pixelated',
              });
              ctx.drawImage(raster.canvas, 0, 0);
              entry.el.replaceChildren(canvas);
              entry.painted = raster;
            }
          }
        }
      } else if (entry.painted) {
        entry.el.replaceChildren(this.sanitize(expandInlineFontShorthand(it.html)));
        entry.painted = undefined;
      }
    }
    for (const [key, entry] of this.items) {
      if (!seen.has(key)) {
        entry.el.remove();
        this.items.delete(key);
      }
    }
  }

  /** The rasterized box, or null while its image is still decoding or when it
   * failed (the caller then falls back to the DOM layer). */
  raster(item: MaptextRasterRequest): MaptextRaster | null {
    if (this.rasterFontRevision !== fontRevision) {
      this.rasters.clear();
      this.colored.clear();
      this.everFailed = false;
      this.rasterFontRevision = fontRevision;
    }
    const key = this.rasterKey(item);
    let entry = this.rasters.get(key);
    if (!entry) {
      if (this.pending.has(key)) return null;
      if (this.frameBudgetActive && (
        this.frameRasterCount >= this.frameBudgetCount
        || (this.frameRasterCount > 0 && performance.now() - this.frameBudgetStart >= this.frameBudgetMs)
      )) {
        this.deferredRaster = true;
        return null;
      }
      if (this.frameBudgetActive) this.frameRasterCount++;
      const fast = this.rasterFast(item);
      if (fast) {
        entry = { raster: fast };
        this.rasters.set(key, entry);
      } else {
        if (this.pending.size < MAX_PENDING) {
          this.pending.add(key);
          entry = {};
          const result = entry;
          const fonts = fontRevision;
          void this.build(item, result, this.displayScale).finally(() => {
            this.pending.delete(key);
            if (fonts === fontRevision) this.rasters.set(key, result);
            revision++;
          });
        }
        return null;
      }
    }
    const base = entry.raster;
    if (!base) return null;
    if (!item.colors?.length) return base;
    const colorKey = `${key}|${JSON.stringify(item.colors)}`;
    const hit = this.colored.get(colorKey)?.raster;
    if (hit) return hit;
    const matrices = item.colors.map(colorMatrix).filter((m): m is number[] => m !== null);
    if (!matrices.length) return base;
    try {
      const canvas = document.createElement('canvas');
      canvas.width = base.canvas.width;
      canvas.height = base.canvas.height;
      const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
      ctx.drawImage(base.canvas, 0, 0);
      const data = ctx.getImageData(0, 0, canvas.width, canvas.height);
      applyColorMatrices(data.data, matrices, true);
      ctx.putImageData(data, 0, 0);
      const tinted = { ...base, canvas };
      this.colored.set(colorKey, { raster: tinted });
      return tinted;
    } catch (error) {
      this.warnTaint('color', error);
      return base;
    }
  }

  /** True when this box cannot be rasterized (the browser security model
   * blocked it); the caller keeps rendering it on the DOM layer unfiltered. */
  rasterFailed(item: MaptextRasterRequest): boolean {
    return this.rasters.get(this.rasterKey(item))?.failed === true;
  }

  private rasterKey(item: MaptextRasterRequest): string {
    const smooth = this.displayScale === 0 ? 1 : maptextRasterScale(this.displayScale);
    const pixelated = pixelFamilies.size ? maptextRasterScale(this.displayScale, true) : 0;
    return `${Math.max(1, item.w)}|${Math.max(1, item.h)}|${cssRevision}|${fontRevision}|${smooth}|${pixelated}|${item.html}`;
  }

  /** Synchronous Canvas 2D rasterization using the already-loaded FontFaceSet
   * and live Blink DOM text layout. Returns null for complex non-text markup so
   * SVG <foreignObject> remains the exact fallback. */
  private probe(html: string, w: number, h: number): HTMLDivElement {
    const probe = document.createElement('div');
    probe.className = 'mt';
    probe.style.cssText = `position:absolute;left:-100000px;top:0;width:${w}px;height:${h}px;overflow:visible;pointer-events:none;contain:layout style;`;
    probe.replaceChildren(this.sanitize(expandInlineFontShorthand(html)));
    this.root.append(probe);
    return probe;
  }

  private rasterFast(item: MaptextRasterRequest, measuredProbe?: HTMLDivElement, displayScale = this.displayScale): MaptextRaster | null {
    const w = Math.max(1, item.w), h = Math.max(1, item.h);
    const probe = measuredProbe ?? this.probe(item.html, w, h);
    try {
      let pad = 0;
      let pixelated = false;
      const styleCache = new WeakMap<Element, CSSStyleDeclaration>();
      const checkStyle = (el: Element, isRoot: boolean): CSSStyleDeclaration | null => {
        const st = getComputedStyle(el);
        styleCache.set(el, st);
        if (!pixelated && pixelFamilies.size && hasText(el)) {
          pixelated = hasPixelFont(st.fontFamily);
        }
        const bg = st.backgroundColor;
        if (bg && bg !== 'rgba(0, 0, 0, 0)' && bg !== 'transparent') return null;
        if (st.backgroundImage !== 'none') return null;
        if (st.borderTopStyle !== 'none' && st.borderTopWidth !== '0px') return null;
        if (st.borderRightStyle !== 'none' && st.borderRightWidth !== '0px') return null;
        if (st.borderBottomStyle !== 'none' && st.borderBottomWidth !== '0px') return null;
        if (st.borderLeftStyle !== 'none' && st.borderLeftWidth !== '0px') return null;
        if (st.transform !== 'none') return null;
        if (!isRoot && st.position !== 'static') return null;
        if (!isRoot && !ALLOWED_DISPLAY.has(st.display)) return null;
        if (st.textDecorationLine && st.textDecorationLine !== 'none') return null;
        if (st.textTransform === 'capitalize') return null;
        const stroke = parseFloat(st.getPropertyValue('-webkit-text-stroke-width'));
        if (Number.isFinite(stroke) && stroke > 0) pad = Math.max(pad, Math.ceil(stroke));
        const shadow = st.textShadow;
        if (shadow && shadow !== 'none') {
          if (!parseTextShadows(shadow)) return null;
          for (const part of shadow.matchAll(/[-+]?\d*\.?\d+px/g)) {
            pad = Math.max(pad, Math.ceil(Math.abs(parseFloat(part[0])) * 2));
          }
        }
        return st;
      };
      if (!checkStyle(probe, true)) return null;
      if (probe.childElementCount > 0) {
        for (const el of probe.querySelectorAll('*')) {
          if (UNSUPPORTED_FAST_TAGS.has(el.tagName)) return null;
          if (el.localName === 'img') {
            const image = el as HTMLImageElement;
            if (!image.complete || !image.naturalWidth) return null;
          }
          if (!checkStyle(el, false)) return null;
        }
      }
      maptextAlignment(probe);
      const width = Math.min(2048, Math.max(w, probe.scrollWidth));
      const height = Math.min(2048, Math.max(h, probe.scrollHeight));
      pad = Math.min(32, pad);
      const cw = width + pad * 2, ch = height + pad * 2;
      const probeRect = probe.getBoundingClientRect();
      const sx = probeRect.width > 0 ? w / probeRect.width : 1;
      const sy = probeRect.height > 0 ? h / probeRect.height : 1;

      type FastImageOp = {
        kind: 'img'; image: HTMLImageElement; opacity: number;
        x: number; y: number; w: number; h: number;
      };
      type FastShadow = NonNullable<ReturnType<typeof parseTextShadows>>[number];
      type FastTextOp = {
        kind: 'text'; font: string; letterSpacing: string; color: string; opacity: number;
        strokeW: number; strokeColor: string; paintOrder: string; fontSizePx: number;
        shadows: FastShadow[]; blurred: FastShadow | undefined; snap: boolean;
        segs: { text: string; x: number; y: number; w: number; h: number }[];
      };
      const ops: (FastImageOp | FastTextOp)[] = [];
      let inkMinX = Infinity, inkMinY = Infinity, inkMaxX = -Infinity, inkMaxY = -Infinity;
      const expandInk = (x0: number, y0: number, x1: number, y1: number) => {
        if (x0 < inkMinX) inkMinX = x0;
        if (y0 < inkMinY) inkMinY = y0;
        if (x1 > inkMaxX) inkMaxX = x1;
        if (y1 > inkMaxY) inkMaxY = y1;
      };

      const range = document.createRange();
      const walker = document.createTreeWalker(probe, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
      let node: Node | null;
      while ((node = walker.nextNode())) {
        if ('localName' in node) {
          const image = node as HTMLImageElement;
          if (image.localName !== 'img') continue;
          const style = styleCache.get(image) ?? getComputedStyle(image);
          const rect = image.getBoundingClientRect();
          if (style.visibility === 'hidden' || rect.width <= 0 || rect.height <= 0) continue;
          const ix = (rect.left - probeRect.left) * sx;
          const iy = (rect.top - probeRect.top) * sy;
          const iw = rect.width * sx;
          const ih = rect.height * sy;
          ops.push({ kind: 'img', image, opacity: Number(style.opacity), x: ix, y: iy, w: iw, h: ih });
          expandInk(ix, iy, ix + iw, iy + ih);
          continue;
        }
        const textNode = node as Text;
        const parent = textNode.parentElement;
        if (!parent) continue;
        let st = styleCache.get(parent);
        if (!st) {
          st = getComputedStyle(parent);
          styleCache.set(parent, st);
        }
        if (st.visibility === 'hidden' || st.display === 'none') continue;
        const opacity = parseFloat(st.opacity);
        if (opacity <= 0) continue;
        const preserveWs = st.whiteSpace === 'pre' || st.whiteSpace === 'pre-wrap' || st.whiteSpace === 'break-spaces';
        const segs = collectVisualSegments(textNode, preserveWs, range);
        if (!segs.length) continue;

        const shadows = parseTextShadows(st.textShadow);
        if (!shadows) return null;
        const blurredShadows = shadows.filter((s) => s.blur > 0);
        if (blurredShadows.length > 1) return null;

        const font = `${st.fontStyle} ${st.fontWeight} ${st.fontSize} ${st.fontFamily}`;
        const letterSpacing = st.letterSpacing && st.letterSpacing !== 'normal' ? st.letterSpacing : '0px';
        const strokeW = parseFloat(st.getPropertyValue('-webkit-text-stroke-width'));
        const strokeColor = st.getPropertyValue('-webkit-text-stroke-color');
        const fontSizePx = parseFloat(st.fontSize) || 12;
        const paintOrder = st.getPropertyValue('paint-order') || '';
        const snap = pixelated && hasPixelFont(st.fontFamily);
        const strokeBleed = Number.isFinite(strokeW) && strokeW > 0 ? Math.ceil(strokeW) : 0;
        let sLeft = strokeBleed, sRight = strokeBleed, sTop = strokeBleed, sBottom = strokeBleed;
        for (const s of shadows) {
          const blurPad = Math.ceil(s.blur * 2);
          sLeft = Math.max(sLeft, Math.ceil(-s.dx) + blurPad);
          sRight = Math.max(sRight, Math.ceil(s.dx) + blurPad);
          sTop = Math.max(sTop, Math.ceil(-s.dy) + blurPad);
          sBottom = Math.max(sBottom, Math.ceil(s.dy) + blurPad);
        }
        const glyphMargin = Math.max(4, Math.ceil(fontSizePx * 0.4));
        const mappedSegs: FastTextOp['segs'] = [];
        for (const seg of segs) {
          let drawText = seg.text;
          if (st.textTransform === 'uppercase') drawText = drawText.toUpperCase();
          else if (st.textTransform === 'lowercase') drawText = drawText.toLowerCase();
          const x = (seg.rect.left - probeRect.left) * sx;
          const y = (seg.rect.top - probeRect.top) * sy;
          const sw = seg.rect.width * sx;
          const sh = seg.rect.height * sy;
          mappedSegs.push({ text: drawText, x, y, w: sw, h: sh });
          expandInk(x - sLeft - glyphMargin, y - sTop - glyphMargin, x + sw + sRight + glyphMargin, y + sh + sBottom + glyphMargin);
        }
        ops.push({
          kind: 'text',
          font,
          letterSpacing,
          color: st.color,
          opacity: Number.isFinite(opacity) ? Math.min(1, opacity) : 1,
          strokeW,
          strokeColor,
          paintOrder,
          fontSizePx,
          shadows,
          blurred: blurredShadows[0],
          snap,
          segs: mappedSegs,
        });
      }

      // Large HUD/screentip boxes (e.g. 672x480 full-viewport area/hover banners)
      // often contain a single short label. Tight-crop to ink bounds to avoid
      // allocating and uploading multi-megabyte transparent canvases on every change.
      let originX = -pad, originY = -pad, outW = cw, outH = ch;
      if (ops.length === 0 && cw * ch > 64 * 64) {
        const canvas = document.createElement('canvas');
        canvas.width = 1;
        canvas.height = 1;
        return { canvas, x: 0, y: 0, width: 1, height: 1, pixelated };
      }
      if (ops.length > 0 && cw * ch > 128 * 128 && Number.isFinite(inkMinX)) {
        const cropLeft = Math.max(-pad, Math.floor(inkMinX));
        const cropTop = Math.max(-pad, Math.floor(inkMinY));
        const cropRight = Math.min(width + pad, Math.ceil(inkMaxX));
        const cropBottom = Math.min(height + pad, Math.ceil(inkMaxY));
        const cropW = Math.max(1, cropRight - cropLeft);
        const cropH = Math.max(1, cropBottom - cropTop);
        if (cropW * cropH < cw * ch * 0.6) {
          originX = cropLeft;
          originY = cropTop;
          outW = cropW;
          outH = cropH;
        }
      }

      const scale = rasterDensity(outW, outH, displayScale === 0 ? 1 : maptextRasterScale(displayScale, pixelated));
      const canvas = document.createElement('canvas');
      canvas.width = Math.ceil(outW * scale);
      canvas.height = Math.ceil(outH * scale);
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      if (!ctx) return null;
      const rasterX = pixelated ? scale : canvas.width / outW;
      const rasterY = pixelated ? scale : canvas.height / outH;
      ctx.scale(rasterX, rasterY);
      if (pixelated) ctx.imageSmoothingEnabled = false;
      ctx.textBaseline = 'alphabetic';
      ctx.lineJoin = 'round';

      for (let oi = 0; oi < ops.length; oi++) {
        const op = ops[oi];
        if (op.kind === 'img') {
          ctx.globalAlpha = op.opacity;
          ctx.drawImage(op.image, op.x - originX, op.y - originY, op.w, op.h);
          ctx.globalAlpha = 1;
          continue;
        }
        ctx.font = op.font;
        if ('letterSpacing' in ctx) ctx.letterSpacing = op.letterSpacing;
        const prevAlpha = ctx.globalAlpha;
        ctx.globalAlpha = op.opacity;
        for (let si = 0; si < op.segs.length; si++) {
          const seg = op.segs[si];
          const metricKey = [fontRevision, ctx.font, ctx.letterSpacing, ctx.direction, seg.text].join('|');
          let m = this.metrics.get(metricKey);
          if (!m) {
            if (this.metrics.size >= 2048) this.metrics.clear();
            this.metrics.set(metricKey, m = ctx.measureText(seg.text));
          }
          const asc = m.fontBoundingBoxAscent || m.actualBoundingBoxAscent || op.fontSizePx * 0.8;
          const desc = m.fontBoundingBoxDescent || m.actualBoundingBoxDescent || op.fontSizePx * 0.2;
          let bx = seg.x - originX;
          let by = seg.y - originY + (seg.h + asc - desc) / 2;
          if (op.snap) {
            bx = Math.round(bx * rasterX) / rasterX;
            by = Math.round(by * rasterY) / rasterY;
          }

          for (const s of op.shadows) {
            if (s.blur > 0) continue;
            ctx.fillStyle = s.color;
            ctx.fillText(seg.text, bx + s.dx, by + s.dy);
          }
          if (op.blurred) {
            const bs = op.blurred;
            ctx.shadowColor = bs.color;
            ctx.shadowOffsetX = bs.dx * rasterX;
            ctx.shadowOffsetY = bs.dy * rasterY;
            ctx.shadowBlur = bs.blur * Math.max(rasterX, rasterY);
          }
          if (Number.isFinite(op.strokeW) && op.strokeW > 0 && op.paintOrder.startsWith('stroke')) {
            ctx.lineWidth = op.strokeW;
            ctx.strokeStyle = op.strokeColor;
            ctx.strokeText(seg.text, bx, by);
          }
          ctx.fillStyle = op.color;
          ctx.fillText(seg.text, bx, by);
          if (op.blurred) {
            ctx.shadowColor = 'transparent';
            ctx.shadowOffsetX = 0;
            ctx.shadowOffsetY = 0;
            ctx.shadowBlur = 0;
          }
          if (Number.isFinite(op.strokeW) && op.strokeW > 0 && !op.paintOrder.startsWith('stroke')) {
            ctx.lineWidth = op.strokeW;
            ctx.strokeStyle = op.strokeColor;
            ctx.strokeText(seg.text, bx, by);
          }
        }
        ctx.globalAlpha = prevAlpha;
      }
      return { canvas, x: originX, y: originY, width: pixelated ? canvas.width / scale : outW, height: pixelated ? canvas.height / scale : outH, pixelated };
    } finally {
      if (!measuredProbe) probe.remove();
    }
  }

  private async build(item: MaptextRasterRequest, entry: RasterEntry, displayScale: number): Promise<void> {
    let blobUrl: string | null = null;
    const w = Math.max(1, item.w), h = Math.max(1, item.h);
    const probe = this.probe(item.html, w, h);
    try {
      if (probe.querySelector('img')) {
        await decodeInlineImages(probe);
        const raster = this.rasterFast(item, probe, displayScale);
        if (raster) { entry.raster = raster; return; }
      }
      const measure = this.measure(probe, w, h);
      const alignCss = measure.align ? `text-align:${measure.align};` : '';
      const pixelated = [...measure.families].some(family => pixelFamilies.has(family));
      let cw = measure.width + measure.pad * 2, ch = measure.height + measure.pad * 2;
      const scale = rasterDensity(cw, ch, displayScale === 0 ? 1 : maptextRasterScale(displayScale, pixelated));
      const pixelWidth = Math.ceil(cw * scale), pixelHeight = Math.ceil(ch * scale);
      if (pixelated) {
        cw = pixelWidth / scale;
        ch = pixelHeight / scale;
      }
      const base = this.layerStyle();
      const xml = this.xhtml(probe);
      const embeddedFonts = [...fontSources.values()]
        .filter(font => measure.families.has(font.familyLower)).map(lazyFontCss);
      const css = [
        `#maptext{${base}position:relative;width:${cw}px;height:${ch}px;overflow:hidden}`,
        '.mt{position:absolute;overflow:visible;white-space:normal;word-wrap:break-word}',
        '.dmrun-inline-icon{vertical-align:middle}',
        ...embeddedFonts,
        scopedCss,
      ].join('\n');
      const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${pixelWidth}" height="${pixelHeight}" viewBox="0 0 ${cw} ${ch}" preserveAspectRatio="none">` +
        `<foreignObject x="0" y="0" width="${cw}" height="${ch}"><div xmlns="${XHTML}" id="maptext">` +
        `<style>${css.replace(/[&<>"]/g, (c) => XML_ESCAPE[c])}</style>` +
        `<div class="mt" style="left:${measure.pad}px;top:${measure.pad}px;width:${w}px;height:${h}px;align-content:${measure.vertical};${alignCss}">${xml}</div>` +
        `</div></foreignObject></svg>`;
      const img = new Image();
      blobUrl = URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml;charset=utf-8' }));
      img.src = blobUrl;
      await img.decode();
      const canvas = document.createElement('canvas');
      canvas.width = pixelWidth;
      canvas.height = pixelHeight;
      const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
      ctx.drawImage(img, 0, 0);
      // A browser that treats inline HTML in an SVG image as cross-origin
      // (WebKit today) taints this canvas. Filters read pixels for bloom and
      // color, so such a box must stay on the DOM layer instead of silently
      // losing its filter.
      ctx.getImageData(0, 0, 1, 1);
      entry.raster = { canvas, x: -measure.pad, y: -measure.pad, width: cw, height: ch, pixelated };
    } catch (error) {
      entry.failed = true;
      this.everFailed = true;
      console.warn('maptext rasterization failed; drawing it unfiltered on the DOM layer', error);
    } finally {
      probe.remove();
      if (blobUrl) URL.revokeObjectURL(blobUrl);
    }
  }

  /** Serialize the sanitized HTML into well-formed XHTML for the SVG document. */
  private xhtml(probe: HTMLDivElement): string {
    const doc = document.implementation.createDocument(XHTML, 'div', null);
    const copy = (src: Node, dst: Node) => {
      for (const node of Array.from(src.childNodes)) {
        if (node.nodeType === Node.TEXT_NODE) {
          dst.appendChild(doc.createTextNode(node.nodeValue ?? ''));
        } else if (node.nodeType === Node.ELEMENT_NODE) {
          const el = node as Element;
          const out = doc.createElementNS(XHTML, el.localName);
          for (const attr of Array.from(el.attributes)) out.setAttribute(attr.name, attr.value);
          if (el.localName === 'img' && !out.getAttribute('src')?.startsWith('data:')) {
            // SVG image documents cannot fetch external resources. Embed the
            // decoded frame, preserving the measured layout and raster density.
            const image = el as HTMLImageElement;
            const canvas = document.createElement('canvas');
            canvas.width = Math.min(2048, image.naturalWidth);
            canvas.height = Math.min(2048, image.naturalHeight);
            canvas.getContext('2d')!.drawImage(image, 0, 0, canvas.width, canvas.height);
            out.setAttribute('src', canvas.toDataURL('image/png'));
          }
          dst.appendChild(out);
          copy(el, out);
        }
      }
    };
    copy(probe, doc.documentElement);
    const serializer = new XMLSerializer();
    return Array.from(doc.documentElement.childNodes).map(node => serializer.serializeToString(node)).join('');
  }

  /** Match the DOM layer's alignment, then measure overflow and used fonts. */
  private measure(probe: HTMLDivElement, w: number, h: number): MaptextMetrics {
    const alignment = maptextAlignment(probe);
    const families = new Set<string>();
    let pad = 0;
    const consider = (el: Element) => {
      const style = getComputedStyle(el);
      if (hasText(el)) {
        for (const family of fontFamilies(style.fontFamily)) families.add(family.toLowerCase());
      }
      const stroke = parseFloat(style.getPropertyValue('-webkit-text-stroke-width'));
      if (Number.isFinite(stroke)) pad = Math.max(pad, Math.ceil(stroke));
      const shadow = style.textShadow;
      if (shadow && shadow !== 'none') {
        for (const part of shadow.matchAll(/[-+]?\d*\.?\d+px/g)) pad = Math.max(pad, Math.ceil(Math.abs(parseFloat(part[0])) * 2));
      }
    };
    consider(probe);
    for (const child of probe.querySelectorAll('*')) consider(child);
    const width = Math.min(2048, Math.max(w, probe.scrollWidth));
    const height = Math.min(2048, Math.max(h, probe.scrollHeight));
    return { ...alignment, width, height, pad: Math.min(32, pad), families };
  }

  /** The computed text styling of the real maptext layer, so the rasterized
   * document starts from the same font, color and spacing. Custom properties
   * used by skin rules are copied too. */
  private layerStyle(): string {
    const style = getComputedStyle(this.root);
    const props = [
      'font-family', 'font-size', 'font-style', 'font-weight', 'font-stretch', 'line-height',
      'letter-spacing', 'word-spacing', 'color', 'text-shadow', 'text-transform', 'text-indent',
      'direction', 'font-feature-settings', 'font-variation-settings', '-webkit-font-smoothing',
      '-webkit-text-stroke', '-webkit-text-stroke-color', 'paint-order', 'text-rendering',
    ];
    let css = props.map((p) => {
      const value = style.getPropertyValue(p);
      return value ? `${p}:${value};` : '';
    }).join('');
    const custom = new Set<string>();
    for (const el of [document.documentElement, this.root]) {
      const computed = getComputedStyle(el);
      for (let i = 0; i < computed.length; i++) {
        const name = computed.item(i);
        if (name.startsWith('--')) custom.add(name);
      }
    }
    for (const name of custom) {
      const value = style.getPropertyValue(name) || getComputedStyle(document.documentElement).getPropertyValue(name);
      if (value) css += `${name}:${value};`;
    }
    return css;
  }

  private warnTaint(what: string, error: unknown) {
    if (this.warnedTaint) return;
    this.warnedTaint = true;
    console.warn(`Maptext ${what} could not be applied: this browser taints canvases that contain rasterized HTML`, error);
  }
}
