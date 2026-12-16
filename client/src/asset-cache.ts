import { serverPath } from './server-path.js';

const CACHE_NAME = 'dmrun-sprites-v1';
const META_PREFIX = '/__dmrun_cache__/meta/';
const RSC_PREFIX = '/__dmrun_cache__/rsc/';
const TILE_ATLAS_MIME = 'application/vnd.dmrun.tile-atlas';
const MAX_CACHE_ENTRIES = 3200;
const PRUNE_TARGET = 2600;
const STATIC_TTL_MS = 7 * 24 * 60 * 60 * 1000;
const CACHED_AT_HEADER = 'X-DMRun-Cached-At';

export type CachedAtlasEntry =
  | { kind: 'tile-atlas'; bytes: Uint8Array<ArrayBuffer> }
  | { kind: 'blob'; blob: Blob };

interface CacheState {
  cache: Cache;
  keys: Set<string>;
}

let statePromise: Promise<CacheState | null> | null = null;
let resolvedState: CacheState | null | undefined;
let prunePending = false;

function hasCacheApi(): boolean {
  return typeof globalThis.caches !== 'undefined'
    && typeof globalThis.caches?.open === 'function'
    && typeof Response !== 'undefined';
}

function cacheUrl(prefix: string, enc: string): string {
  const path = serverPath(`${prefix}${enc}`);
  const origin = typeof location !== 'undefined' && location?.origin && location.origin !== 'null'
    ? location.origin
    : 'http://localhost';
  try {
    return new URL(path, origin).href;
  } catch {
    return path;
  }
}

function isGeneratedImmutablePath(path: string): boolean {
  return /(?:^|\/)__gen\//i.test(path) || /[0-9a-f]{32,64}\.(?:dmi|png|webp)$/i.test(path);
}

function shouldPersist(path: string): boolean {
  if (!path || path.startsWith('data:') || path.startsWith('blob:')) return false;
  if (path.startsWith('/cache/') || path.startsWith('cache/')) return false;
  return true;
}

export function isPersistentCacheReady(): boolean {
  return resolvedState !== undefined;
}

export function ensurePersistentCache(): Promise<CacheState | null> | null {
  if (!hasCacheApi()) {
    resolvedState = null;
    return null;
  }
  if (resolvedState !== undefined) return null;
  if (!statePromise) {
    statePromise = globalThis.caches.open(CACHE_NAME).then(async cache => {
      const reqs = await cache.keys();
      const keys = new Set<string>();
      for (const req of reqs) {
        keys.add(typeof req === 'string' ? req : req.url);
      }
      resolvedState = { cache, keys };
      return resolvedState;
    }).catch(() => {
      resolvedState = null;
      return null;
    });
  }
  return statePromise;
}

/** Reset module state (for unit tests with mocked `caches`). */
export function resetPersistentCacheForTest(): void {
  statePromise = null;
  resolvedState = undefined;
  prunePending = false;
}

function isFresh(response: Response, path: string): boolean {
  if (isGeneratedImmutablePath(path)) return true;
  const raw = response.headers.get(CACHED_AT_HEADER);
  if (!raw) return true;
  const ts = Number(raw);
  return Number.isFinite(ts) && Date.now() - ts <= STATIC_TTL_MS;
}

function schedulePrune(state: CacheState): void {
  if (prunePending || state.keys.size <= MAX_CACHE_ENTRIES) return;
  prunePending = true;
  queueMicrotask(() => {
    void (async () => {
      try {
        const overflow = state.keys.size - PRUNE_TARGET;
        if (overflow <= 0) return;
        let removed = 0;
        for (const key of state.keys) {
          if (removed >= overflow) break;
          state.keys.delete(key);
          removed++;
          await state.cache.delete(key).catch(() => {});
        }
      } finally {
        prunePending = false;
      }
    })();
  });
}

export function hasCachedMeta(path: string, enc: string): boolean {
  if (!shouldPersist(path) || !resolvedState) return false;
  return resolvedState.keys.has(cacheUrl(META_PREFIX, enc));
}

export async function readCachedMeta<T>(path: string, enc: string): Promise<T | undefined> {
  if (!shouldPersist(path) || !resolvedState) return undefined;
  const key = cacheUrl(META_PREFIX, enc);
  if (!resolvedState.keys.has(key)) return undefined;
  try {
    const res = await resolvedState.cache.match(key);
    if (!res) {
      resolvedState.keys.delete(key);
      return undefined;
    }
    if (!isFresh(res, path)) {
      resolvedState.keys.delete(key);
      void resolvedState.cache.delete(key).catch(() => {});
      return undefined;
    }
    return await res.json() as T;
  } catch {
    resolvedState.keys.delete(key);
    return undefined;
  }
}

export function writeCachedMeta(path: string, enc: string, meta: unknown): void {
  if (!shouldPersist(path)) return;
  const put = (state: CacheState | null) => {
    if (!state) return;
    const key = cacheUrl(META_PREFIX, enc);
    const body = JSON.stringify(meta);
    const response = new Response(body, {
      headers: {
        'Content-Type': 'application/json',
        [CACHED_AT_HEADER]: String(Date.now()),
      },
    });
    state.keys.add(key);
    schedulePrune(state);
    void state.cache.put(key, response).catch(() => {
      state.keys.delete(key);
    });
  };
  if (resolvedState !== undefined) {
    put(resolvedState);
  } else {
    const p = ensurePersistentCache();
    if (p) void p.then(put);
  }
}

export function hasCachedAtlas(path: string, enc: string): boolean {
  if (!shouldPersist(path) || !resolvedState) return false;
  return resolvedState.keys.has(cacheUrl(RSC_PREFIX, enc));
}

export async function readCachedAtlas(path: string, enc: string): Promise<CachedAtlasEntry | undefined> {
  if (!shouldPersist(path) || !resolvedState) return undefined;
  const key = cacheUrl(RSC_PREFIX, enc);
  if (!resolvedState.keys.has(key)) return undefined;
  try {
    const res = await resolvedState.cache.match(key);
    if (!res) {
      resolvedState.keys.delete(key);
      return undefined;
    }
    if (!isFresh(res, path)) {
      resolvedState.keys.delete(key);
      void resolvedState.cache.delete(key).catch(() => {});
      return undefined;
    }
    const contentType = (res.headers.get('Content-Type') ?? '').toLowerCase();
    if (contentType.startsWith(TILE_ATLAS_MIME)) {
      const buf = await res.arrayBuffer();
      return { kind: 'tile-atlas', bytes: new Uint8Array(buf) };
    }
    const blob = await res.blob();
    if (!blob.size) {
      resolvedState.keys.delete(key);
      return undefined;
    }
    return { kind: 'blob', blob };
  } catch {
    resolvedState.keys.delete(key);
    return undefined;
  }
}

export function writeCachedAtlas(path: string, enc: string, entry: CachedAtlasEntry): void {
  if (!shouldPersist(path)) return;
  const put = (state: CacheState | null) => {
    if (!state) return;
    const key = cacheUrl(RSC_PREFIX, enc);
    const headers: Record<string, string> = {
      [CACHED_AT_HEADER]: String(Date.now()),
    };
    let response: Response;
    if (entry.kind === 'tile-atlas') {
      headers['Content-Type'] = TILE_ATLAS_MIME;
      response = new Response(entry.bytes, { headers });
    } else {
      if (!entry.blob.size) return;
      headers['Content-Type'] = entry.blob.type || 'image/png';
      response = new Response(entry.blob, { headers });
    }
    state.keys.add(key);
    schedulePrune(state);
    void state.cache.put(key, response).catch(() => {
      state.keys.delete(key);
    });
  };
  if (resolvedState !== undefined) {
    put(resolvedState);
  } else {
    const p = ensurePersistentCache();
    if (p) void p.then(put);
  }
}

export function evictCachedAssets(encodedPaths: readonly string[]): void {
  if (!encodedPaths.length) return;
  const evict = (state: CacheState | null) => {
    if (!state) return;
    for (const enc of encodedPaths) {
      const metaPrefix = cacheUrl(META_PREFIX, enc);
      const rscPrefix = cacheUrl(RSC_PREFIX, enc);
      for (const key of [...state.keys]) {
        if (key === metaPrefix || key.startsWith(`${metaPrefix}?`) ||
            key === rscPrefix || key.startsWith(`${rscPrefix}?`)) {
          state.keys.delete(key);
          void state.cache.delete(key).catch(() => {});
        }
      }
    }
  };
  if (resolvedState !== undefined) {
    evict(resolvedState);
  } else {
    const p = ensurePersistentCache();
    if (p) void p.then(evict);
  }
}
