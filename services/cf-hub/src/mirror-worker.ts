// DMRun Community Edge Mirror Worker (`dmrun-edge-mirror`).
// Example deployment:
//   - https://mirror.example.org (Web Launcher, cached Hub directory & Release CDN proxy)
//
// Features:
// - Strips optional `/hub` prefix (`/hub/api/v1/*` -> `/api/v1/*`) so BOTH
//   `/api/v1/servers` and `/hub/api/v1/servers` work seamlessly.
// - Edge-caches read-only Hub endpoints (`/api/v1/servers`, `/servers.json`,
//   `/api/v1/pubkey`, `/.well-known/jwks.json`, `/api/v1/mirrors`, `/api/v1/releases`)
//   with `stale-while-revalidate`.
// - Rewrites `/api/v1/releases` default mirror to the configured regional mirror origin.
// - Transparently streams uncached write/auth calls (`POST /api/v1/servers/heartbeat`,
//   `/api/v1/auth/*`, `/api/v1/mirrors/*`) to `UPSTREAM_HUB_ORIGIN`.
// - Streams `/releases/*` and `/dl/*` binaries without buffering in memory.
// - Serves Web Launcher static assets on `/` and `/assets/*` with regional `/launcher-presets.json`.

import { readBoundedJson, RELEASE_JSON_LIMIT } from "./bounded.ts";
import type {
  AssetsFetcherLike,
  R2BucketLike,
  WorkerExecutionContextLike,
} from "./crypto.ts";
import {
  handleListReleases,
  handleReleaseDownload,
  normalizeReleaseManifest,
} from "./releases.ts";

export interface MirrorWorkerEnv {
  ASSETS?: AssetsFetcherLike;
  RELEASES_BUCKET?: R2BucketLike;
  UPSTREAM_HUB_ORIGIN?: string;
  UPSTREAM_DL_ORIGIN?: string;
  GITHUB_RELEASES_REPO?: string;
  GITHUB_RELEASE_TAG?: string;
  GITHUB_TOKEN?: string;
  RELEASE_VERSION?: string;
  GLOBAL_DL_ORIGIN?: string;
  CN_DL_ORIGIN?: string;
  DEFAULT_DOWNLOAD_MIRROR?: string;
  RELEASES_MANIFEST_JSON?: string;
  MIRROR_REGION?: string;
  MIRROR_BRAND_NAME?: string;
  MIRROR_PORTAL_URL?: string;
  MIRROR_FORWARD_SECRET?: string;
  // Test-only hooks (never set in production).
  fetchUpstream?: typeof fetch;
  fetchReleaseUpstream?: typeof fetch;
}

const DEFAULT_UPSTREAM_HUB_ORIGIN = "https://dmrun.org";
const DEFAULT_GLOBAL_DL_ORIGIN = "https://dmrun.org";
const DEFAULT_CN_DL_ORIGIN = "https://dmrun.org";

const READONLY_CACHE_TTLS: Readonly<Record<string, { maxAge: number; swr: number }>> = {
  "/api/v1/servers": { maxAge: 15, swr: 60 },
  "/servers.json": { maxAge: 15, swr: 60 },
  "/api/v1/pubkey": { maxAge: 60, swr: 300 },
  "/.well-known/jwks.json": { maxAge: 60, swr: 300 },
  "/api/v1/mirrors": { maxAge: 60, swr: 300 },
};

interface CloudflareCacheStorage {
  default?: Cache;
}

function getEdgeCache(): Cache | null {
  const g = globalThis as unknown as { caches?: CloudflareCacheStorage };
  return g.caches?.default ?? null;
}

function cleanOrigin(raw: string | undefined, fallback: string): string {
  const trimmed = raw?.trim().replace(/\/+$/, "");
  if (!trimmed) return fallback;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === "https:" || parsed.protocol === "http:") {
      return `${parsed.origin}${parsed.pathname.replace(/\/+$/, "")}`;
    }
  } catch {
    // Use default fallback.
  }
  return fallback;
}

/**
 * Strip optional `/hub` mount prefix so both `/hub/api/v1/*` and `/api/v1/*` map identically.
 */
export function normalizeMirrorPath(pathname: string): string {
  if (pathname === "/hub" || pathname === "/hub/") {
    return "/";
  }
  if (pathname.startsWith("/hub/")) {
    return pathname.slice("/hub".length);
  }
  return pathname;
}

function corsPreflightResponse(): Response {
  return new Response(null, {
    status: 204,
    headers: {
      "Access-Control-Allow-Origin": "*",
      "Access-Control-Allow-Methods": "GET, POST, DELETE, OPTIONS, HEAD",
      "Access-Control-Allow-Headers": "Content-Type, Authorization, Range",
      "Access-Control-Max-Age": "86400",
    },
  });
}

function jsonResponse(body: unknown, status: number, cacheControl: string): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": cacheControl,
      "Access-Control-Allow-Origin": "*",
      "X-DMRun-Mirror": "cn",
    },
  });
}

function renderMirrorFallbackHtml(env: MirrorWorkerEnv): string {
  const brand = env.MIRROR_BRAND_NAME?.trim() || "DMRun 中国镜像站";
  return `<!doctype html>
<html lang="zh-Hans">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>${brand} · Web Launcher & Mirror</title>
<style>
  :root { color-scheme: dark; --bg: #0e0c16; --panel: #1b1728; --line: #2f2942; --accent: #b9a6ff; --text: #ece7ff; --muted: #a69cc8; }
  body { margin: 0; font: 15px/1.6 system-ui, -apple-system, sans-serif; background: var(--bg); color: var(--text); display: grid; place-items: center; min-height: 100vh; padding: 24px; }
  main { max-width: 640px; width: 100%; background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 28px; }
  h1 { margin: 0 0 8px; font-size: 24px; color: var(--accent); }
  p { margin: 0 0 16px; color: var(--muted); }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 8px; }
  a { color: var(--accent); text-decoration: none; font-family: ui-monospace, SFMono-Regular, monospace; }
  a:hover { text-decoration: underline; }
</style>
</head>
<body>
<main>
  <h1>${brand}</h1>
  <p>DMRun China Mirror Edge Worker is online (supports both <code>/api/v1/*</code> and <code>/hub/api/v1/*</code>).</p>
  <ul>
    <li><a href="/api/v1/servers">/api/v1/servers</a> — 社区服务器列表（边缘缓存）</li>
    <li><a href="/api/v1/releases">/api/v1/releases</a> — 客户端安装包清单（中国镜像优先）</li>
    <li><a href="/api/v1/pubkey">/api/v1/pubkey</a> — Ed25519 通行证公钥</li>
    <li><a href="/launcher-presets.json">/launcher-presets.json</a> — 中国镜像启动器预设</li>
  </ul>
</main>
</body>
</html>`;
}

function handleMirrorPresets(request: Request, env: MirrorWorkerEnv): Response {
  const reqOrigin = cleanOrigin(new URL(request.url).origin, DEFAULT_CN_DL_ORIGIN);
  const globalDl = cleanOrigin(env.GLOBAL_DL_ORIGIN, DEFAULT_GLOBAL_DL_ORIGIN);
  const cnDl = cleanOrigin(env.CN_DL_ORIGIN, reqOrigin);
  const portalUrl = cleanOrigin(env.MIRROR_PORTAL_URL, cnDl);
  const upstreamOrigin = cleanOrigin(env.UPSTREAM_HUB_ORIGIN, DEFAULT_UPSTREAM_HUB_ORIGIN);
  const directoryMirrors =
    portalUrl === upstreamOrigin
      ? [`${upstreamOrigin}/api/v1/servers`]
      : [`${portalUrl}/api/v1/servers`, `${upstreamOrigin}/api/v1/servers`];
  return jsonResponse(
    {
      schema_version: 1,
      preset_id: "dmrun-cn-mirror",
      brand: {
        name: env.MIRROR_BRAND_NAME?.trim() || "DMRun 中国镜像站",
        portal_url: portalUrl,
      },
      directoryMirrors,
      directory_mirrors: directoryMirrors,
      download_mirror: "cn",
      downloadMirrors: {
        cn: cnDl,
        global: globalDl,
      },
      download_origins: {
        cn: cnDl,
        global: globalDl,
      },
      releases_url: "/api/v1/releases",
      ssoProviders: [],
      sso_providers: [],
    },
    200,
    "public, max-age=300, stale-while-revalidate=600",
  );
}

function allowsSharedCache(response: Response): boolean {
  return response.status === 200 && !response.headers.has("Set-Cookie") &&
    !/\b(private|no-store|no-cache)\b/i.test(response.headers.get("Cache-Control") ?? "");
}

async function proxyReadonlyHubEndpoint(
  request: Request,
  env: MirrorWorkerEnv,
  ctx: WorkerExecutionContextLike,
  normalizedPath: string,
  search: string,
): Promise<Response> {
  const ttl = READONLY_CACHE_TTLS[normalizedPath] ?? { maxAge: 15, swr: 60 };
  const upstreamOrigin = cleanOrigin(env.UPSTREAM_HUB_ORIGIN, DEFAULT_UPSTREAM_HUB_ORIGIN);
  const upstreamUrl = `${upstreamOrigin}${normalizedPath}${search}`;

  const edgeCache = getEdgeCache();
  const cacheKey = new Request(upstreamUrl, { method: "GET" });
  if (edgeCache && request.method === "GET") {
    const cached = await edgeCache.match(cacheKey);
    if (cached) {
      return cached;
    }
  }

  const fetchFn = env.fetchUpstream ?? fetch;
  const init: RequestInit = {
    method: "GET",
    headers: {
      Accept: "application/json",
      "User-Agent": "DMRun-CN-Mirror/1.0",
    },
    redirect: "error",
  };

  let upstreamResp: Response;
  try {
    upstreamResp = await fetchFn(upstreamUrl, init);
  } catch (error) {
    console.error(
      JSON.stringify({
        message: "mirror_upstream_readonly_failed",
        path: normalizedPath,
        error: error instanceof Error ? error.message : String(error),
      }),
    );
    return jsonResponse({ error: "upstream_unavailable" }, 502, "no-store");
  }

  const cacheable = allowsSharedCache(upstreamResp);
  const headers = new Headers();
  headers.set(
    "Content-Type",
    upstreamResp.headers.get("Content-Type") || "application/json; charset=utf-8",
  );
  headers.set("Access-Control-Allow-Origin", "*");
  headers.set("X-DMRun-Mirror", env.MIRROR_REGION?.trim().toLowerCase() || "cn");
  headers.set(
    "Cache-Control",
    cacheable
      ? `public, max-age=${ttl.maxAge}, stale-while-revalidate=${ttl.swr}`
      : "no-store",
  );

  const response = new Response(upstreamResp.body, {
    status: upstreamResp.status,
    headers,
  });

  if (edgeCache && request.method === "GET" && cacheable) {
    ctx.waitUntil(edgeCache.put(cacheKey, response.clone()));
  }
  return response;
}

async function handleMirrorReleasesManifest(
  request: Request,
  env: MirrorWorkerEnv,
  ctx: WorkerExecutionContextLike,
  search: string,
): Promise<Response> {
  const url = new URL(request.url);
  const queryPref = url.searchParams.get("prefer")?.trim().toLowerCase();
  const preferredMirror = queryPref === "global" ? "global" : "cn";
  const upstreamOrigin = cleanOrigin(env.UPSTREAM_HUB_ORIGIN, DEFAULT_UPSTREAM_HUB_ORIGIN);
  const reqOrigin = cleanOrigin(url.origin, DEFAULT_CN_DL_ORIGIN);
  const globalOrigin = cleanOrigin(env.GLOBAL_DL_ORIGIN, DEFAULT_GLOBAL_DL_ORIGIN);
  const cnOrigin = cleanOrigin(env.CN_DL_ORIGIN, reqOrigin);
  const mirrorRegion = env.MIRROR_REGION?.trim().toLowerCase() || "cn";
  const upstreamUrl = `${upstreamOrigin}/api/v1/releases${search}`;

  const edgeCache = getEdgeCache();
  const cacheKey = new Request(
    `${upstreamOrigin}/api/v1/releases?mirror=${preferredMirror}&cn=${encodeURIComponent(cnOrigin)}`,
    { method: "GET" },
  );
  if (edgeCache && request.method === "GET") {
    const cached = await edgeCache.match(cacheKey);
    if (cached) return cached;
  }

  const mirrorReleaseEnv = {
    ...env,
    DEFAULT_DOWNLOAD_MIRROR: preferredMirror,
    GLOBAL_DL_ORIGIN: globalOrigin,
    CN_DL_ORIGIN: cnOrigin,
  };

  let rawUpstream: unknown = null;
  let cacheable = false;
  const fetchFn = env.fetchUpstream ?? fetch;
  try {
    const resp = await fetchFn(upstreamUrl, {
      method: "GET",
      headers: { Accept: "application/json", "User-Agent": "DMRun-CN-Mirror/1.0" },
    });
    if (resp.status === 200) {
      cacheable = allowsSharedCache(resp);
      rawUpstream = await readBoundedJson(resp, RELEASE_JSON_LIMIT);
    } else {
      await resp.body?.cancel().catch(() => {});
    }
  } catch {
    // Graceful fallback to local release manifest generator.
  }

  let response: Response;
  if (rawUpstream) {
    // Preserves upstream dmrun.org Ed25519 `signature` unchanged while rewriting mirror URLs.
    const normalized = normalizeReleaseManifest(rawUpstream, mirrorReleaseEnv, preferredMirror);
    response = new Response(JSON.stringify(normalized), {
      status: 200,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": cacheable ? "public, max-age=300, stale-while-revalidate=600" : "no-store",
        "Access-Control-Allow-Origin": "*",
        "X-DMRun-Mirror": mirrorRegion,
      },
    });
  } else {
    const fallbackResp = await handleListReleases(request, mirrorReleaseEnv, ctx);
    const headers = new Headers(fallbackResp.headers);
    headers.set("X-DMRun-Mirror", mirrorRegion);
    response = new Response(fallbackResp.body, {
      status: fallbackResp.status,
      headers,
    });
  }

  if (edgeCache && request.method === "GET" && allowsSharedCache(response)) {
    ctx.waitUntil(edgeCache.put(cacheKey, response.clone()));
  }
  return response;
}

async function proxyUncachedWriteEndpoint(
  request: Request,
  env: MirrorWorkerEnv,
  normalizedPath: string,
  search: string,
): Promise<Response> {
  const upstreamOrigin = cleanOrigin(env.UPSTREAM_HUB_ORIGIN, DEFAULT_UPSTREAM_HUB_ORIGIN);
  const upstreamUrl = `${upstreamOrigin}${normalizedPath}${search}`;
  const fwdHeaders = new Headers();
  for (const h of [
    "Authorization",
    "Content-Type",
    "Accept",
  ]) {
    const val = request.headers.get(h);
    if (val) fwdHeaders.set(h, val);
  }
  const mirrorForwardSecret = env.MIRROR_FORWARD_SECRET?.trim();
  if (mirrorForwardSecret) {
    // Only attest the edge-supplied IP, never caller forwarding headers.
    const clientIp = request.headers.get("CF-Connecting-IP")?.trim();
    fwdHeaders.set("X-DMRun-Mirror-Secret", mirrorForwardSecret);
    if (clientIp) {
      fwdHeaders.set("X-DMRun-Client-IP", clientIp);
    }
    try {
      const reqUrl = new URL(request.url);
      fwdHeaders.set("X-Forwarded-Host", reqUrl.host);
      fwdHeaders.set("X-Forwarded-Proto", reqUrl.protocol.replace(/:$/, ""));
    } catch {
      /* ignore invalid request URL */
    }
  }
  fwdHeaders.set("User-Agent", "DMRun-CN-Mirror/1.0");
  fwdHeaders.set("X-DMRun-Mirror", (env.MIRROR_REGION || "cn").trim().toLowerCase());

  const allowRedirect = normalizedPath.startsWith("/api/v1/auth/external/");
  const fetchFn = env.fetchUpstream ?? fetch;
  let upstreamResp: Response;
  try {
    const init: RequestInit & { duplex?: "half" } = {
      method: request.method,
      headers: fwdHeaders,
      redirect: allowRedirect ? "manual" : "error",
    };
    if (request.method !== "GET" && request.method !== "HEAD" && request.body) {
      init.body = request.body;
      init.duplex = "half";
    }
    upstreamResp = await fetchFn(upstreamUrl, init);
  } catch (error) {
    console.error(
      JSON.stringify({
        message: "mirror_upstream_write_failed",
        method: request.method,
        path: normalizedPath,
        error: error instanceof Error ? error.message : String(error),
      }),
    );
    return jsonResponse({ error: "upstream_unavailable" }, 502, "no-store");
  }

  const outHeaders = new Headers();
  const upstreamCt = upstreamResp.headers.get("Content-Type");
  if (upstreamCt || !allowRedirect || upstreamResp.status < 300 || upstreamResp.status >= 400) {
    outHeaders.set("Content-Type", upstreamCt || "application/json; charset=utf-8");
  }
  outHeaders.set("Cache-Control", "no-store");
  outHeaders.set("Access-Control-Allow-Origin", "*");
  outHeaders.set("X-DMRun-Mirror", "cn");
  const retryAfter = upstreamResp.headers.get("Retry-After");
  if (retryAfter) outHeaders.set("Retry-After", retryAfter);
  if (allowRedirect) {
    const location = upstreamResp.headers.get("Location");
    if (location) outHeaders.set("Location", location);
    const referrerPolicy = upstreamResp.headers.get("Referrer-Policy");
    if (referrerPolicy) outHeaders.set("Referrer-Policy", referrerPolicy);
  }

  return new Response(upstreamResp.body, {
    status: upstreamResp.status,
    headers: outHeaders,
  });
}

async function serveMirrorWebAssets(
  request: Request,
  env: MirrorWorkerEnv,
  normalizedPath: string,
): Promise<Response | null> {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return null;
  }
  if (env.ASSETS) {
    const assetUrl = new URL(request.url);
    assetUrl.pathname = normalizedPath;
    const assetReq = new Request(assetUrl.toString(), request);
    const resp = await env.ASSETS.fetch(assetReq);
    if (resp.status !== 404) {
      return resp;
    }
    const lastSeg = normalizedPath.split("/").pop() || "";
    if (!lastSeg.includes(".") && !normalizedPath.startsWith("/api/")) {
      const rootUrl = new URL("/", request.url);
      const spaResp = await env.ASSETS.fetch(new Request(rootUrl.toString(), request));
      if (spaResp.status !== 404) {
        return spaResp;
      }
    }
  }
  if (normalizedPath === "/" || normalizedPath === "/index.html") {
    return new Response(renderMirrorFallbackHtml(env), {
      status: 200,
      headers: {
        "Content-Type": "text/html; charset=utf-8",
        "Cache-Control": "public, max-age=60",
        "Access-Control-Allow-Origin": "*",
        "X-DMRun-Mirror": "cn",
      },
    });
  }
  return null;
}

async function routeMirrorRequest(
  request: Request,
  env: MirrorWorkerEnv,
  ctx: WorkerExecutionContextLike,
): Promise<Response> {
  if (request.method === "OPTIONS") {
    return corsPreflightResponse();
  }

  const url = new URL(request.url);
  const path = normalizeMirrorPath(url.pathname);
  const method = request.method;

  if (path === "/healthz") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return jsonResponse(
      {
        status: "ok",
        service: "dmrun-cn-mirror",
        upstream: cleanOrigin(env.UPSTREAM_HUB_ORIGIN, DEFAULT_UPSTREAM_HUB_ORIGIN),
      },
      200,
      "no-store",
    );
  }

  // 1. Read-only cached Hub endpoints
  if (path in READONLY_CACHE_TTLS) {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return proxyReadonlyHubEndpoint(request, env, ctx, path, url.search);
  }

  // 2. Releases manifest & history (rewritten to prefer China Mirror)
  if (path === "/api/v1/releases" || path === "/releases/latest.json") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleMirrorReleasesManifest(request, env, ctx, url.search);
  }

  if (path === "/api/v1/releases/history") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    const manifestResp = await handleMirrorReleasesManifest(request, env, ctx, url.search);
    if (!manifestResp.ok || method === "HEAD") return manifestResp;
    const manifest = (await manifestResp.json()) as {
      version: string;
      tag?: string;
      published_at: string;
      release_notes?: string;
      default_mirror: string;
      mirrors: unknown;
      artifacts: unknown[];
      history?: unknown[];
    };
    const releases =
      Array.isArray(manifest.history) && manifest.history.length > 0
        ? manifest.history
        : [
            {
              version: manifest.version,
              tag: manifest.tag || `v${manifest.version}`,
              published_at: manifest.published_at,
              ...(manifest.release_notes ? { release_notes: manifest.release_notes } : {}),
              is_latest: true,
              mirrors: manifest.mirrors,
              artifacts: manifest.artifacts,
            },
          ];
    return new Response(
      JSON.stringify({
        schema_version: 1,
        limit: 5,
        latest_version: manifest.version,
        default_mirror: manifest.default_mirror,
        releases,
      }),
      {
        status: 200,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "public, max-age=300, stale-while-revalidate=600",
          "Access-Control-Allow-Origin": "*",
        },
      },
    );
  }

  // 3. Streaming release binary downloads (/releases/<file>, /releases/<tag>/<file> & /dl/*)
  if (path.startsWith("/releases/") || path.startsWith("/dl/")) {
    const rawRelPath = path.startsWith("/releases/")
      ? path.slice("/releases/".length)
      : path.slice("/dl/".length);
    const segments = rawRelPath.split("/");
    const dlEnv = {
      ...env,
      DEFAULT_DOWNLOAD_MIRROR: "cn",
      UPSTREAM_DL_ORIGIN:
        env.UPSTREAM_DL_ORIGIN?.trim() ||
        cleanOrigin(env.GLOBAL_DL_ORIGIN, DEFAULT_GLOBAL_DL_ORIGIN),
      fetchReleaseUpstream: env.fetchReleaseUpstream ?? env.fetchUpstream,
    };
    if (segments.length === 1 && segments[0]!.length > 0) {
      return handleReleaseDownload(request, dlEnv, ctx, segments[0]!);
    }
    if (segments.length === 2 && segments[0]!.length > 0 && segments[1]!.length > 0) {
      return handleReleaseDownload(request, dlEnv, ctx, segments[1]!, segments[0]!);
    }
    return jsonResponse({ error: "invalid_filename" }, 400, "no-store");
  }

  // 4. Uncached write / auth / mirror-management passthrough to upstream Hub
  if (
    path === "/api/v1/servers/heartbeat" ||
    path === "/api/v1/servers/claim" ||
    path.startsWith("/api/v1/auth/") ||
    path.startsWith("/api/v1/mirrors/")
  ) {
    return proxyUncachedWriteEndpoint(request, env, path, url.search);
  }

  // 5. China Mirror launcher presets
  if (path === "/launcher-presets.json") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleMirrorPresets(request, env);
  }

  // 6. Web Launcher static assets on `/` and `/assets/*`
  if (!path.startsWith("/api/")) {
    const assetResp = await serveMirrorWebAssets(request, env, path);
    if (assetResp) {
      return assetResp;
    }
  }

  return jsonResponse({ error: "not_found" }, 404, "no-store");
}

const mirrorWorker = {
  async fetch(
    request: Request,
    env: MirrorWorkerEnv,
    ctx: WorkerExecutionContextLike = { waitUntil: () => {} },
  ): Promise<Response> {
    try {
      const response = await routeMirrorRequest(request, env, ctx);
      if (request.method === "HEAD") {
        await response.body?.cancel().catch(() => {});
        return new Response(null, { status: response.status, headers: response.headers });
      }
      return response;
    } catch (error) {
      const url = new URL(request.url);
      console.error(
        JSON.stringify({
          message: "unhandled_mirror_worker_error",
          method: request.method,
          path: url.pathname,
          error: error instanceof Error ? error.message : String(error),
        }),
      );
      return jsonResponse({ error: "internal_error" }, 500, "no-store");
    }
  },
};

export default mirrorWorker;
