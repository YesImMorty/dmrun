import type { AtomKind, FullMapResponse, PrefabDto, VarEntry } from "./project-types";

function inferAtomKind(path: string): AtomKind {
  if (path === "/area" || path.startsWith("/area/")) return "area";
  if (path === "/turf" || path.startsWith("/turf/")) return "turf";
  if (path === "/obj" || path.startsWith("/obj/")) return "obj";
  if (path === "/mob" || path.startsWith("/mob/")) return "mob";
  return "unknown";
}

interface CoordBlock {
  x0: number;
  y0: number;
  z0: number;
  rows: string[];
}

const CHAR_TAB = 9;
const CHAR_LF = 10;
const CHAR_CR = 13;
const CHAR_SPACE = 32;
const CHAR_DQUOTE = 34;
const CHAR_SQUOTE = 39;
const CHAR_LPAREN = 40;
const CHAR_RPAREN = 41;
const CHAR_STAR = 42;
const CHAR_COMMA = 44;
const CHAR_SLASH = 47;
const CHAR_SEMI = 59;
const CHAR_EQ = 61;
const CHAR_BSLASH = 92;
const CHAR_LBRACE = 123;
const CHAR_RBRACE = 125;

function isWs(c: number): boolean {
  return c === CHAR_SPACE || c === CHAR_TAB || c === CHAR_LF || c === CHAR_CR || c === 12 || c === 11;
}

function skipWsAndComments(src: string, pos: number): number {
  const len = src.length;
  while (pos < len) {
    const c = src.charCodeAt(pos);
    if (isWs(c)) {
      pos++;
      continue;
    }
    if (c === CHAR_SLASH && pos + 1 < len) {
      const next = src.charCodeAt(pos + 1);
      if (next === CHAR_SLASH) {
        pos += 2;
        while (pos < len && src.charCodeAt(pos) !== CHAR_LF) pos++;
        continue;
      }
      if (next === CHAR_STAR) {
        pos += 2;
        while (pos + 1 < len && !(src.charCodeAt(pos) === CHAR_STAR && src.charCodeAt(pos + 1) === CHAR_SLASH)) {
          pos++;
        }
        pos = Math.min(len, pos + 2);
        continue;
      }
    }
    break;
  }
  return pos;
}

function readQuotedRaw(src: string, start: number, quoteCode: number): number {
  const len = src.length;
  let pos = start + 1;
  while (pos < len) {
    const c = src.charCodeAt(pos);
    if (c === CHAR_BSLASH) {
      pos += 2;
      continue;
    }
    if (c === quoteCode) {
      return pos + 1;
    }
    pos++;
  }
  return len;
}

function parseVarBlock(src: string, startAfterBrace: number): { vars: VarEntry[]; end: number } {
  const len = src.length;
  const rawEntries: string[] = [];
  let pos = startAfterBrace;
  let segStart = pos;
  let parenDepth = 0;
  let braceDepth = 0;

  while (pos < len) {
    const c = src.charCodeAt(pos);

    // BYOND multi-line string literal {"..."}
    if (c === CHAR_LBRACE && pos + 1 < len && src.charCodeAt(pos + 1) === CHAR_DQUOTE) {
      pos += 2;
      while (pos + 1 < len && !(src.charCodeAt(pos) === CHAR_DQUOTE && src.charCodeAt(pos + 1) === CHAR_RBRACE)) {
        pos++;
      }
      pos = Math.min(len, pos + 2);
      continue;
    }

    if (c === CHAR_DQUOTE || c === CHAR_SQUOTE) {
      pos = readQuotedRaw(src, pos, c);
      continue;
    }

    if (c === CHAR_SLASH && pos + 1 < len) {
      const next = src.charCodeAt(pos + 1);
      if (next === CHAR_SLASH) {
        pos += 2;
        while (pos < len && src.charCodeAt(pos) !== CHAR_LF) pos++;
        continue;
      }
      if (next === CHAR_STAR) {
        pos += 2;
        while (pos + 1 < len && !(src.charCodeAt(pos) === CHAR_STAR && src.charCodeAt(pos + 1) === CHAR_SLASH)) {
          pos++;
        }
        pos = Math.min(len, pos + 2);
        continue;
      }
    }

    if (c === CHAR_LPAREN) {
      parenDepth++;
      pos++;
      continue;
    }
    if (c === CHAR_RPAREN) {
      if (parenDepth > 0) parenDepth--;
      pos++;
      continue;
    }
    if (c === CHAR_LBRACE) {
      braceDepth++;
      pos++;
      continue;
    }
    if (c === CHAR_RBRACE) {
      if (braceDepth === 0 && parenDepth === 0) {
        rawEntries.push(src.slice(segStart, pos));
        pos++; // consume closing '}'
        break;
      }
      if (braceDepth > 0) braceDepth--;
      pos++;
      continue;
    }
    if (c === CHAR_SEMI && parenDepth === 0 && braceDepth === 0) {
      rawEntries.push(src.slice(segStart, pos));
      pos++;
      segStart = pos;
      continue;
    }
    pos++;
  }

  const vars: VarEntry[] = [];
  for (const raw of rawEntries) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const eq = trimmed.indexOf("=");
    if (eq < 0) continue;
    const key = trimmed.slice(0, eq).trim();
    const value = trimmed.slice(eq + 1).trim();
    if (key) {
      vars.push({ key, value });
    }
  }

  return { vars, end: pos };
}

function parsePrefabStack(src: string, startAfterParen: number): { stack: PrefabDto[]; end: number } {
  const len = src.length;
  const stack: PrefabDto[] = [];
  let pos = startAfterParen;

  while (pos < len) {
    pos = skipWsAndComments(src, pos);
    while (pos < len && src.charCodeAt(pos) === CHAR_COMMA) {
      pos++;
      pos = skipWsAndComments(src, pos);
    }
    if (pos >= len) break;
    if (src.charCodeAt(pos) === CHAR_RPAREN) {
      pos++;
      break;
    }

    const pathStart = pos;
    while (pos < len) {
      const c = src.charCodeAt(pos);
      if (isWs(c) || c === CHAR_LBRACE || c === CHAR_COMMA || c === CHAR_RPAREN) break;
      if (c === CHAR_SLASH && pos + 1 < len) {
        const next = src.charCodeAt(pos + 1);
        if (next === CHAR_SLASH || next === CHAR_STAR) break;
      }
      pos++;
    }
    const path = src.slice(pathStart, pos).trim();
    let vars: VarEntry[] = [];

    pos = skipWsAndComments(src, pos);
    if (pos < len && src.charCodeAt(pos) === CHAR_LBRACE) {
      const parsed = parseVarBlock(src, pos + 1);
      vars = parsed.vars;
      pos = parsed.end;
    }

    if (path) {
      stack.push({
        kind: inferAtomKind(path),
        path,
        vars,
      });
    } else if (pos === pathStart) {
      // Safeguard against malformed tokens causing an infinite loop
      pos++;
    }
  }

  return { stack, end: pos };
}

interface ParsedDmmCore {
  dict: Map<string, PrefabDto[]>;
  blocks: CoordBlock[];
  zLevels: number[];
  keyLen: number;
  tgm: boolean;
}

function parseDmmCore(text: string): ParsedDmmCore {
  const len = text.length;
  let pos = text.charCodeAt(0) === 0xfeff ? 1 : 0;

  const dict = new Map<string, PrefabDto[]>();
  const blocks: CoordBlock[] = [];
  const zSet = new Set<number>();
  let keyLen = 0;
  let tgm = false;

  while (pos < len) {
    pos = skipWsAndComments(text, pos);
    if (pos >= len) break;

    const c = text.charCodeAt(pos);

    if (c === CHAR_DQUOTE) {
      const keyEndQuote = readQuotedRaw(text, pos, CHAR_DQUOTE);
      const key = text.slice(pos + 1, Math.max(pos + 1, keyEndQuote - 1));
      if (key.length > 0 && keyLen === 0) {
        keyLen = key.length;
      }
      pos = skipWsAndComments(text, keyEndQuote);
      if (pos < len && text.charCodeAt(pos) === CHAR_EQ) {
        pos = skipWsAndComments(text, pos + 1);
      }
      if (pos < len && text.charCodeAt(pos) === CHAR_LPAREN) {
        const defStart = pos;
        const parsed = parsePrefabStack(text, pos + 1);
        pos = parsed.end;
        if (!tgm && text.slice(defStart, pos).includes("\n")) {
          tgm = true;
        }
        if (key.length > 0) {
          dict.set(key, parsed.stack);
        }
      }
      continue;
    }

    if (c === CHAR_LPAREN) {
      const coordStart = pos + 1;
      const coordEnd = text.indexOf(")", coordStart);
      if (coordEnd < 0) break;
      const coordParts = text.slice(coordStart, coordEnd).split(",");
      const x0 = Number.parseInt(coordParts[0]?.trim() ?? "", 10);
      const y0 = Number.parseInt(coordParts[1]?.trim() ?? "", 10);
      const z0 = Number.parseInt(coordParts[2]?.trim() ?? "", 10);
      pos = skipWsAndComments(text, coordEnd + 1);
      if (pos < len && text.charCodeAt(pos) === CHAR_EQ) {
        pos = skipWsAndComments(text, pos + 1);
      }
      if (pos < len && text.charCodeAt(pos) === CHAR_LBRACE) {
        pos = skipWsAndComments(text, pos + 1);
      }
      if (pos >= len || text.charCodeAt(pos) !== CHAR_DQUOTE) {
        pos++;
        continue;
      }
      const bodyStart = pos + 1;
      let bodyEnd = bodyStart;
      while (bodyEnd < len) {
        if (
          text.charCodeAt(bodyEnd) === CHAR_DQUOTE &&
          (bodyEnd + 1 >= len || text.charCodeAt(bodyEnd + 1) === CHAR_RBRACE)
        ) {
          break;
        }
        bodyEnd++;
      }
      const body = text.slice(bodyStart, bodyEnd);
      pos = Math.min(len, bodyEnd + 2);

      if (Number.isFinite(x0) && Number.isFinite(y0) && Number.isFinite(z0) && x0 >= 1 && y0 >= 1 && z0 >= 1) {
        const rows: string[] = [];
        for (const rawLine of body.split(/\r?\n/)) {
          const trimmed = rawLine.trim();
          if (trimmed.length > 0) rows.push(trimmed);
        }
        if (rows.length > 0) {
          blocks.push({ x0, y0, z0, rows });
          zSet.add(z0);
        }
      }
      continue;
    }

    pos++;
  }

  if (dict.size === 0 || blocks.length === 0 || keyLen === 0) {
    throw new Error("Invalid or empty .dmm file");
  }

  const zLevels = Array.from(zSet).sort((a, b) => a - b);
  return { dict, blocks, zLevels, keyLen, tgm };
}

// Limit aggregate dense tile slots, including padding between different maps.
export const MAX_MAP_TILES = 4096 * 4096;
export function checkMapSize(width: number, height: number, count: number): void {
  if (![width, height, count].every(n => Number.isSafeInteger(n) && n > 0) ||
      width > 4096 || height > 4096 || width * height * count > MAX_MAP_TILES) {
    throw new Error(`DMM dimensions ${width}x${height}x${count} exceed browser limit`);
  }
}

function buildFullMapLayer(core: ParsedDmmCore, filename: string, activeZ: number, budget = MAX_MAP_TILES): FullMapResponse {
  const { dict, blocks, zLevels, keyLen, tgm } = core;

  let maxX = 1;
  let maxY = 1;
  for (const b of blocks) {
    if (b.z0 !== activeZ) continue;
    maxY = Math.max(maxY, b.y0 + b.rows.length - 1);
    for (const r of b.rows) {
      const cols = Math.floor(r.length / keyLen);
      if (cols > 0) {
        maxX = Math.max(maxX, b.x0 + cols - 1);
      }
    }
  }

  checkMapSize(maxX, maxY, 1);
  if (maxX * maxY > budget) throw new Error("DMM exceeds browser tile budget");

  const keys: (string | null)[] = new Array(maxX * maxY).fill(null);
  const dictionary: Record<string, PrefabDto[]> = Object.create(null);

  for (const b of blocks) {
    if (b.z0 !== activeZ) continue;
    const n = b.rows.length;
    for (let r = 0; r < n; r++) {
      const rowStr = b.rows[r];
      const y = b.y0 + (n - 1 - r);
      if (y < 1 || y > maxY) continue;
      const cols = Math.floor(rowStr.length / keyLen);
      const rowBase = (y - 1) * maxX;
      for (let c = 0; c < cols; c++) {
        const x = b.x0 + c;
        if (x < 1 || x > maxX) continue;
        const k = rowStr.slice(c * keyLen, (c + 1) * keyLen);
        const stack = dict.get(k);
        if (stack) {
          keys[rowBase + (x - 1)] = k;
          if (!(k in dictionary)) {
            dictionary[k] = stack;
          }
        }
      }
    }
  }

  return {
    path: filename,
    sha256: "",
    tgm,
    width: maxX,
    height: maxY,
    z: activeZ,
    z_levels: zLevels,
    x: 1,
    y: 1,
    keys,
    dictionary,
  };
}

/**
 * Lightweight client-side BYOND / TGM `.dmm` parser producing a `FullMapResponse`
 * compatible with `MapDocument.fromFullMap(...)`.
 *
 * Enables opening local `.dmm` files directly via `<input type="file" accept=".dmm">`
 * even in offline demo mode or when the native OS file picker is unavailable.
 */
export function parseDmmText(text: string, filename: string, targetZ?: number): FullMapResponse {
  const core = parseDmmCore(text);
  const activeZ =
    targetZ !== undefined && core.zLevels.includes(targetZ)
      ? targetZ
      : core.zLevels.includes(1)
      ? 1
      : core.zLevels[0];
  return buildFullMapLayer(core, filename, activeZ);
}

/**
 * Parse every Z-level inside a single `.dmm` text in a single pass, sorted ascending by Z.
 */
export function parseAllDmmZLevels(text: string, filename: string, budget = MAX_MAP_TILES): FullMapResponse[] {
  const core = parseDmmCore(text);
  const byZ = new Map<number, ParsedDmmCore["blocks"]>();
  for (const block of core.blocks) {
    const blocks = byZ.get(block.z0);
    if (blocks) blocks.push(block);
    else byZ.set(block.z0, [block]);
  }
  return core.zLevels.map((zl) => {
    const layer = buildFullMapLayer({ ...core, blocks: byZ.get(zl)! }, filename, zl, budget);
    budget -= layer.keys.length;
    return layer;
  });
}
