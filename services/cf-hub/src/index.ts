// DMRun Serverless Cloudflare Workers Hub Entrypoint.
// Zero module-level mutable request state; structured JSON observability logging.

import {
  handleAuthConfig,
  handleByondBindDmrun,
  handleByondComplete,
  handleByondPoll,
  handleByondRedeem,
  handleByondStart,
  handleCompleteProfile,
  handleEmailOtp,
  handleLogin,
  handleRegister,
  handleResetPassword,
  handleSendCode,
  handleSetPassword,
  handleVerify,
} from "./auth.ts";
import {
  handleExternalCallback,
  handleExternalLinks,
  handleExternalPoll,
  handleExternalStart,
  handleExternalUnlink,
} from "./external-sso.ts";
import { loadSigningKeyMaterial } from "./crypto.ts";
import type { HubEnv, WorkerExecutionContextLike } from "./crypto.ts";
import { handleClaimServer, handleHeartbeat, handleListServers } from "./directory.ts";
import {
  handleDeleteMirror,
  handleListMirrors,
  handleRegisterMirror,
  handleVerifyMirror,
} from "./mirrors.ts";
import {
  handleListReleaseHistory,
  handleListReleases,
  handleReleaseDownload,
} from "./releases.ts";

export type { HubEnv, WorkerExecutionContextLike };

const PUBKEY_CACHE_CONTROL = "public, max-age=60, stale-while-revalidate=300";
const PRESETS_CACHE_CONTROL = "public, max-age=300, stale-while-revalidate=600";

function renderFallbackLandingHtml(env: HubEnv): string {
  const hubName = env.HUB_NAME?.trim() || "DMRun";
  return `<!doctype html>
<html lang="zh-Hans">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>${hubName} · Web Launcher & Hub</title>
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
  <h1>${hubName}</h1>
  <p>DMRun Serverless Hub &amp; Release Distribution is online. Build &amp; attach <code>client/dist/launcher-web</code> via Workers Static Assets (<code>ASSETS</code>) to serve the full interactive Web Launcher here.</p>
  <ul>
    <li><a href="/api/v1/servers">/api/v1/servers</a> — Live community directory &amp; mirrors</li>
    <li><a href="/api/v1/releases">/api/v1/releases</a> — Desktop client installers (Global &amp; China Mirror)</li>
    <li><a href="/api/v1/pubkey">/api/v1/pubkey</a> — Offline Ed25519 Passport public key</li>
    <li><a href="/.well-known/jwks.json">/.well-known/jwks.json</a> — Ed25519 JWKS</li>
    <li><a href="/healthz">/healthz</a> — Health probe</li>
  </ul>
</main>
</body>
</html>`;
}

function handleLauncherPresets(env: HubEnv): Response {
  const globalDl = (env.GLOBAL_DL_ORIGIN?.trim() || "https://dmrun.org").replace(/\/+$/, "");
  const cnDl = (env.CN_DL_ORIGIN?.trim() || globalDl).replace(/\/+$/, "");
  const defaultMirror = env.DEFAULT_DOWNLOAD_MIRROR?.trim().toLowerCase() === "cn" ? "cn" : "global";
  const directoryMirrors = Array.from(
    new Set(
      defaultMirror === "cn"
        ? [`${cnDl}/api/v1/servers`, `${globalDl}/api/v1/servers`]
        : [`${globalDl}/api/v1/servers`, `${cnDl}/api/v1/servers`],
    ),
  );
  return jsonResponse(
    {
      schema_version: 1,
      preset_id: defaultMirror === "cn" ? "dmrun-cn-mirror" : "dmrun-global",
      brand: {
        name: env.HUB_NAME?.trim() || "DMRun",
        portal_url: defaultMirror === "cn" ? cnDl : globalDl,
      },
      directoryMirrors,
      directory_mirrors: directoryMirrors,
      download_mirror: defaultMirror,
      downloadMirrors: {
        global: globalDl,
        cn: cnDl,
      },
      download_origins: {
        global: globalDl,
        cn: cnDl,
      },
      releases_url: "/api/v1/releases",
      ssoProviders: [],
      sso_providers: [],
    },
    200,
    PRESETS_CACHE_CONTROL,
  );
}

async function serveWebLauncherAssets(
  request: Request,
  env: HubEnv,
  path: string,
): Promise<Response | null> {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return null;
  }
  if (env.ASSETS) {
    const assetResp = await env.ASSETS.fetch(request);
    if (assetResp.status !== 404) {
      return assetResp;
    }
    const lastSeg = path.split("/").pop() || "";
    const looksLikeFile = lastSeg.includes(".");
    if (!looksLikeFile && !path.startsWith("/api/")) {
      const rootUrl = new URL("/", request.url);
      const spaResp = await env.ASSETS.fetch(new Request(rootUrl.toString(), request));
      if (spaResp.status !== 404) {
        return spaResp;
      }
    }
  }
  if (path === "/" || path === "/index.html") {
    return new Response(renderFallbackLandingHtml(env), {
      status: 200,
      headers: {
        "Content-Type": "text/html; charset=utf-8",
        "Cache-Control": "public, max-age=60",
        "Access-Control-Allow-Origin": "*",
      },
    });
  }
  return null;
}

function corsPreflightResponse(): Response {
  return new Response(null, {
    status: 204,
    headers: {
      "Access-Control-Allow-Origin": "*",
      "Access-Control-Allow-Methods": "GET, HEAD, POST, DELETE, OPTIONS",
      "Access-Control-Allow-Headers": "Content-Type, Authorization",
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
    },
  });
}

async function handleJwks(env: HubEnv): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return jsonResponse({ error: "signing_key_unconfigured" }, 503, "no-store");
  }
  const kid = env.HUB_KEY_ID?.trim() || "dmrun-hub-1";
  const material = await loadSigningKeyMaterial(env.HUB_SIGNING_KEY_PKCS8_B64, kid);
  return jsonResponse({ keys: [material.jwk] }, 200, PUBKEY_CACHE_CONTROL);
}

async function handlePubkey(env: HubEnv): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return jsonResponse({ error: "signing_key_unconfigured" }, 503, "no-store");
  }
  const kid = env.HUB_KEY_ID?.trim() || "dmrun-hub-1";
  const issuer = env.HUB_ISSUER?.trim() || "https://dmrun.org";
  const material = await loadSigningKeyMaterial(env.HUB_SIGNING_KEY_PKCS8_B64, kid);
  return jsonResponse(
    {
      alg: "Ed25519",
      issuer,
      pubkey_hex: material.pubkeyHex,
      pubkey_b64url: material.pubkeyBase64Url,
    },
    200,
    PUBKEY_CACHE_CONTROL,
  );
}

async function routeRequest(
  request: Request,
  env: HubEnv,
  ctx: WorkerExecutionContextLike,
): Promise<Response> {
  if (request.method === "OPTIONS") {
    return corsPreflightResponse();
  }

  const url = new URL(request.url);
  const path = url.pathname;
  const method = request.method;

  if (path === "/healthz") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return jsonResponse({ status: "ok", service: "dmrun-cf-hub" }, 200, "no-store");
  }

  if (path === "/.well-known/jwks.json") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleJwks(env);
  }

  if (path === "/api/v1/pubkey") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handlePubkey(env);
  }

  if (path === "/api/v1/servers") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleListServers(request, env, ctx, false);
  }

  if (path === "/servers.json") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleListServers(request, env, ctx, true);
  }

  if (path === "/api/v1/servers/claim") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleClaimServer(request, env, ctx);
  }

  if (path === "/api/v1/servers/heartbeat") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleHeartbeat(request, env, ctx);
  }

  if (path === "/api/v1/mirrors") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleListMirrors(request, env);
  }

  if (path === "/api/v1/mirrors/register") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleRegisterMirror(request, env, ctx);
  }

  if (path === "/api/v1/mirrors/verify") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleVerifyMirror(request, env, ctx);
  }

  if (path.startsWith("/api/v1/mirrors/")) {
    const rawId = path.slice("/api/v1/mirrors/".length);
    if (rawId.length > 0 && !rawId.includes("/")) {
      let decodedId: string;
      try {
        decodedId = decodeURIComponent(rawId);
      } catch {
        return jsonResponse({ error: "invalid_mirror_id" }, 400, "no-store");
      }
      if (decodedId.length > 0 && decodedId.length <= 128 && !decodedId.includes("/")) {
        if (method !== "DELETE") {
          return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
        }
        return handleDeleteMirror(request, env, decodedId);
      }
    }
  }

  if (path === "/api/v1/auth/config") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleAuthConfig(env, request);
  }

  if (path === "/api/v1/auth/send-code") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleSendCode(request, env);
  }

  if (path === "/api/v1/auth/email-otp") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleEmailOtp(request, env);
  }

  if (path === "/api/v1/auth/complete-profile") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleCompleteProfile(request, env);
  }

  if (path === "/api/v1/auth/set-password") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleSetPassword(request, env);
  }

  if (path === "/api/v1/auth/register") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleRegister(request, env);
  }

  if (path === "/api/v1/auth/login") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleLogin(request, env);
  }

  if (path === "/api/v1/auth/verify") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleVerify(request, env);
  }

  if (path === "/api/v1/auth/reset-password") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleResetPassword(request, env);
  }

  if (path === "/api/v1/auth/byond/start") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleByondStart(request, env);
  }

  if (path === "/api/v1/auth/byond/complete") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleByondComplete(request, env);
  }

  if (path === "/api/v1/auth/byond/poll") {
    if (method !== "GET") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleByondPoll(request, env);
  }

  if (path === "/api/v1/auth/byond/redeem") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleByondRedeem(request, env);
  }

  if (path === "/api/v1/auth/byond/bind-dmrun") {
    if (method !== "POST") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleByondBindDmrun(request, env);
  }

  if (path === "/api/v1/auth/external/poll") {
    if (method !== "GET") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleExternalPoll(request, env);
  }

  if (path === "/api/v1/auth/external/links") {
    if (method !== "GET") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleExternalLinks(request, env);
  }

  if (path.startsWith("/api/v1/auth/external/")) {
    const rel = path.slice("/api/v1/auth/external/".length);
    const segments = rel.split("/");
    if (segments.length === 2 && segments[0]!.length > 0 && segments[1]!.length > 0) {
      let providerId: string;
      try {
        providerId = decodeURIComponent(segments[0]!);
      } catch {
        return jsonResponse({ error: "external_provider_not_found" }, 400, "no-store");
      }
      const action = segments[1]!;
      if (action === "start") {
        if (method !== "POST") {
          return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
        }
        return handleExternalStart(request, env, providerId);
      }
      if (action === "callback") {
        if (method !== "GET") {
          return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
        }
        return handleExternalCallback(request, env, providerId);
      }
      if (action === "unlink") {
        if (method !== "POST") {
          return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
        }
        return handleExternalUnlink(request, env, providerId);
      }
    }
  }

  if (path === "/api/v1/releases" || path === "/releases/latest.json") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleListReleases(request, env, ctx);
  }

  if (path === "/api/v1/releases/history") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    return handleListReleaseHistory(request, env, ctx);
  }

  if (path.startsWith("/releases/") || path.startsWith("/dl/")) {
    const rawRelPath = path.startsWith("/releases/")
      ? path.slice("/releases/".length)
      : path.slice("/dl/".length);
    const segments = rawRelPath.split("/");
    if (segments.length === 1 && segments[0]!.length > 0) {
      return handleReleaseDownload(request, env, ctx, segments[0]!);
    }
    if (segments.length === 2 && segments[0]!.length > 0 && segments[1]!.length > 0) {
      return handleReleaseDownload(request, env, ctx, segments[1]!, segments[0]!);
    }
    return jsonResponse({ error: "invalid_filename" }, 400, "no-store");
  }

  if (path === "/launcher-presets.json") {
    if (method !== "GET" && method !== "HEAD") {
      return jsonResponse({ error: "method_not_allowed" }, 405, "no-store");
    }
    if (env.ASSETS) {
      const assetPreset = await env.ASSETS.fetch(request);
      if (assetPreset.status !== 404) {
        return assetPreset;
      }
    }
    return handleLauncherPresets(env);
  }

  // Serve Web Launcher static assets on `/`, `/assets/*`, and SPA routes.
  if (!path.startsWith("/api/")) {
    const assetResponse = await serveWebLauncherAssets(request, env, path);
    if (assetResponse) {
      return assetResponse;
    }
  }

  return jsonResponse({ error: "not_found" }, 404, "no-store");
}

const worker = {
  async fetch(
    request: Request,
    env: HubEnv,
    ctx: WorkerExecutionContextLike = { waitUntil: () => {} },
  ): Promise<Response> {
    try {
      const response = await routeRequest(request, env, ctx);
      if (request.method === "HEAD") {
        await response.body?.cancel().catch(() => {});
        return new Response(null, { status: response.status, headers: response.headers });
      }
      return response;
    } catch (error) {
      const url = new URL(request.url);
      console.error(
        JSON.stringify({
          message: "unhandled_worker_error",
          method: request.method,
          path: url.pathname,
          error: error instanceof Error ? error.message : String(error),
        }),
      );
      return jsonResponse({ error: "internal_error" }, 500, "no-store");
    }
  },
};

export default worker;
