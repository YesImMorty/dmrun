// Serverless Community Directory API:
//   GET  /api/v1/servers            (filtered live community server list + mirrors)
//   GET  /servers.json              (unfiltered mirror snapshot)
//   POST /api/v1/servers/claim      (one-click self-registration returning per-server token)
//   POST /api/v1/servers/heartbeat  (authenticated server heartbeat)
// Follows frozen DMRun directory JSON schema v1 with edge cache & CORS headers.

import {
  bytesToHex,
  constantTimeEqualString,
  getNowMs,
  loadSigningKeyMaterial,
  parsePositiveInt,
  resolveClientIp,
  sha256Hex,
} from "./crypto.ts";
import type { D1DatabaseLike, HubEnv, WorkerExecutionContextLike } from "./crypto.ts";
import { listHealthyMirrors } from "./mirrors.ts";
import type { PublicMirrorEntry } from "./mirrors.ts";

export interface DirectoryServer {
  id: string;
  name: string;
  address: string;
  web_url: string | null;
  tagline: string;
  banner_url: string | null;
  codebase: string;
  language: string;
  tags: string[];
  players: number;
  max_players: number;
  auth_mode: string;
  pubkey_auth: boolean;
  sso_label: string | null;
  online: boolean;
  last_seen_ms: number;
}

export interface DirectoryResponse {
  schema_version: 1;
  generated_at: number;
  hub_name: string;
  pubkey_hex?: string;
  servers: DirectoryServer[];
  mirrors: PublicMirrorEntry[];
}

interface ServerDbRow {
  id: string;
  name: string;
  address: string;
  web_url?: string | null;
  tagline: string;
  banner_url: string | null;
  codebase: string;
  language: string;
  tags_json: string;
  players: number;
  max_players: number;
  auth_mode: string;
  pubkey_auth: number;
  sso_label: string | null;
  online: number;
  last_seen_ms: number;
}

interface TokenLookupRow {
  token_hash: string | null;
  expires_at_ms?: number | null;
}

interface RateLimitRow {
  count: number;
  window_start_ms: number;
}

const DEFAULT_STALE_TTL_MS = 180_000;
const MIN_HEARTBEAT_TTL_MS = 30_000;
const MAX_HEARTBEAT_TTL_MS = 300_000;
const MAX_HEARTBEAT_BODY_BYTES = 16 * 1024;
const MAX_CLAIM_PROBE_BODY_BYTES = 64 * 1024;
const CLAIM_PROBE_TIMEOUT_MS = 4_000;
const CLAIM_RATE_LIMIT_WINDOW_MS = 60 * 60 * 1000;
const CLAIM_RATE_LIMIT_MAX_PER_HOUR = 10;
const SERVER_ID_RE = /^[a-zA-Z0-9][a-zA-Z0-9._-]{1,63}$/;
const DNS_LABEL_RE = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
const IPV4_LITERAL_RE = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/;
const NUMERIC_LABEL_RE = /^(?:0x[0-9a-f]+|\d+)$/i;
const DIRECTORY_CACHE_CONTROL = "public, max-age=10, stale-while-revalidate=30";

function jsonResponse(
  body: unknown,
  status: number,
  cacheControl: string,
  extraHeaders?: Record<string, string>,
): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": cacheControl,
      "Access-Control-Allow-Origin": "*",
      ...extraHeaders,
    },
  });
}

function validateHttpUrl(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (trimmed.length === 0 || trimmed.length > 512) return null;
  if (/[\s\u0000-\u001f\u007f]/.test(trimmed)) return null;
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return null;
  }
  if (!parsed.hostname || parsed.username !== "" || parsed.password !== "") {
    return null;
  }
  return parsed.toString();
}

function validateByondUrl(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (trimmed.length === 0 || trimmed.length > 512) return null;
  if (/[\s\u0000-\u001f\u007f\\]/.test(trimmed)) return null;
  if (!/^byond:\/\//i.test(trimmed)) return null;
  const rest = trimmed.slice("byond://".length).replace(/\/+$/, "");
  if (!rest || rest.includes("@") || rest.includes("/") || rest.includes("?") || rest.includes("#")) {
    return null;
  }
  let host = rest;
  let portPart: string | null = null;
  if (rest.startsWith("[")) {
    const closeIdx = rest.indexOf("]");
    if (closeIdx <= 1) return null;
    host = rest.slice(0, closeIdx + 1);
    const tail = rest.slice(closeIdx + 1);
    if (tail.startsWith(":")) {
      portPart = tail.slice(1);
    } else if (tail.length > 0) {
      return null;
    }
  } else {
    const colonIdx = rest.lastIndexOf(":");
    if (colonIdx !== -1) {
      host = rest.slice(0, colonIdx);
      portPart = rest.slice(colonIdx + 1);
    }
  }
  if (!host || host.includes(":")) {
    if (!(host.startsWith("[") && host.endsWith("]"))) return null;
  }
  if (portPart !== null) {
    if (!/^\d{1,5}$/.test(portPart)) return null;
    const port = Number.parseInt(portPart, 10);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
  }
  return `byond://${host.toLowerCase()}${portPart !== null ? `:${portPart}` : ""}`;
}

function validateHeartbeatAddress(raw: unknown): string | null {
  return validateHttpUrl(raw) ?? validateByondUrl(raw);
}

function parseOptionalWebUrl(
  raw: unknown,
): { ok: true; value: string | null } | { ok: false } {
  if (raw === undefined || raw === null || raw === "") {
    return { ok: true, value: null };
  }
  const valid = validateHttpUrl(raw);
  if (!valid) {
    return { ok: false };
  }
  return { ok: true, value: valid };
}

export function resolveWebUrl(
  address: string,
  explicitWebUrl?: string | null,
): string | null {
  if (typeof explicitWebUrl === "string") {
    const validExplicit = validateHttpUrl(explicitWebUrl);
    if (validExplicit) return validExplicit;
  }
  const trimmedAddr = address.trim();
  if (/^https?:\/\//i.test(trimmedAddr)) {
    return trimmedAddr;
  }
  return null;
}

function isMissingWebUrlColumnError(error: unknown): boolean {
  const msg = error instanceof Error ? error.message : String(error);
  return /no such column:\s*web_url|has no column named\s+web_url/i.test(msg);
}

async function tryMigrateWebUrlColumn(db: D1DatabaseLike): Promise<boolean> {
  try {
    await db.prepare("ALTER TABLE servers ADD COLUMN web_url TEXT").run();
    return true;
  } catch (error) {
    const msg = error instanceof Error ? error.message : String(error);
    return /duplicate column name:\s*web_url/i.test(msg);
  }
}

function parseTags(raw: unknown): string[] | null {
  if (raw === undefined || raw === null) return [];
  if (!Array.isArray(raw)) return null;
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of raw) {
    if (typeof item !== "string") return null;
    const tag = item.trim();
    if (!tag || tag.length > 32) continue;
    const lower = tag.toLowerCase();
    if (!seen.has(lower)) {
      seen.add(lower);
      out.push(tag);
    }
    if (out.length >= 12) break;
  }
  return out;
}

function parseTagsJson(tagsJson: string): string[] {
  try {
    const parsed: unknown = JSON.parse(tagsJson);
    return Array.isArray(parsed)
      ? parsed.filter((v): v is string => typeof v === "string")
      : [];
  } catch {
    return [];
  }
}

function parseNonNegInt(raw: unknown, fallback: number, max: number): number | null {
  if (raw === undefined || raw === null) return fallback;
  if (typeof raw !== "number" || !Number.isFinite(raw) || raw < 0 || raw > max) {
    return null;
  }
  return Math.trunc(raw);
}

function rowToDirectoryServer(row: ServerDbRow): DirectoryServer {
  return {
    id: row.id,
    name: row.name,
    address: row.address,
    web_url: resolveWebUrl(row.address, row.web_url),
    tagline: row.tagline,
    banner_url: row.banner_url ?? null,
    codebase: row.codebase,
    language: row.language,
    tags: parseTagsJson(row.tags_json),
    players: Number(row.players) || 0,
    max_players: Number(row.max_players) || 0,
    auth_mode: row.auth_mode,
    pubkey_auth: Boolean(row.pubkey_auth),
    sso_label: row.sso_label ?? null,
    online: Boolean(row.online),
    last_seen_ms: Number(row.last_seen_ms) || 0,
  };
}

function extractBearerToken(request: Request): string | null {
  const header = request.headers.get("Authorization");
  if (!header) return null;
  const match = /^Bearer\s+(.+)$/i.exec(header.trim());
  const token = match?.[1]?.trim();
  return token && token.length > 0 ? token : null;
}

async function pruneExpiredDynamicServers(db: D1DatabaseLike, nowMs: number): Promise<void> {
  try {
    await db
      .prepare("DELETE FROM servers WHERE expires_at_ms <= ?1 AND token_hash IS NULL")
      .bind(nowMs)
      .run();
  } catch (error) {
    console.error(
      JSON.stringify({
        message: "server_prune_failed",
        error: error instanceof Error ? error.message : String(error),
      }),
    );
  }
}

function applyDirectoryFilters(servers: DirectoryServer[], params: URLSearchParams): DirectoryServer[] {
  const lang = params.get("lang")?.trim().toLowerCase() ?? "";
  const codebase = params.get("codebase")?.trim().toLowerCase() ?? "";
  const rawTag = params.get("tag")?.trim() ?? "";
  const requiredTags = rawTag
    ? rawTag
        .split(",")
        .map((t) => t.trim().toLowerCase())
        .filter((t) => t.length > 0)
    : [];
  const q = params.get("q")?.trim().toLowerCase() ?? "";

  return servers.filter((srv) => {
    if (lang && srv.language.toLowerCase() !== lang) {
      return false;
    }
    if (codebase && srv.codebase.toLowerCase() !== codebase) {
      return false;
    }
    if (requiredTags.length > 0) {
      const serverTagsLower = new Set(srv.tags.map((t) => t.toLowerCase()));
      for (const reqTag of requiredTags) {
        if (!serverTagsLower.has(reqTag)) {
          return false;
        }
      }
    }
    if (q) {
      const haystack = [
        srv.id,
        srv.name,
        srv.tagline,
        srv.codebase,
        srv.language,
        srv.sso_label ?? "",
        ...srv.tags,
      ]
        .join(" ")
        .toLowerCase();
      if (!haystack.includes(q)) {
        return false;
      }
    }
    return true;
  });
}

async function queryLiveServers(
  db: D1DatabaseLike,
  nowMs: number,
  minLastSeenMs: number,
): Promise<{ results: ServerDbRow[] }> {
  try {
    return await db
      .prepare(
        `SELECT id, name, address, web_url, tagline, banner_url, codebase, language, tags_json,
                players, max_players, auth_mode, pubkey_auth, sso_label, online, last_seen_ms
         FROM servers
         WHERE online = 1 AND expires_at_ms > ?1 AND last_seen_ms >= ?2
         ORDER BY players DESC, name ASC`,
      )
      .bind(nowMs, minLastSeenMs)
      .all<ServerDbRow>();
  } catch (error) {
    if (!isMissingWebUrlColumnError(error)) {
      throw error;
    }
    return db
      .prepare(
        `SELECT id, name, address, tagline, banner_url, codebase, language, tags_json,
                players, max_players, auth_mode, pubkey_auth, sso_label, online, last_seen_ms
         FROM servers
         WHERE online = 1 AND expires_at_ms > ?1 AND last_seen_ms >= ?2
         ORDER BY players DESC, name ASC`,
      )
      .bind(nowMs, minLastSeenMs)
      .all<ServerDbRow>();
  }
}

export async function handleListServers(
  request: Request,
  env: HubEnv,
  ctx: WorkerExecutionContextLike,
  isStaticMirrorPath: boolean,
): Promise<Response> {
  const nowMs = getNowMs(env);
  const staleTtlMs = parsePositiveInt(env.SERVER_STALE_TTL_MS, DEFAULT_STALE_TTL_MS);
  const minLastSeenMs = nowMs - staleTtlMs;

  const [queryResult, mirrors] = await Promise.all([
    queryLiveServers(env.DB, nowMs, minLastSeenMs),
    listHealthyMirrors(env),
  ]);

  ctx.waitUntil(pruneExpiredDynamicServers(env.DB, nowMs));

  let servers = queryResult.results.map(rowToDirectoryServer);
  if (!isStaticMirrorPath) {
    const url = new URL(request.url);
    servers = applyDirectoryFilters(servers, url.searchParams);
  }

  let pubkeyHex: string | undefined;
  if (env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    const keyMaterial = await loadSigningKeyMaterial(
      env.HUB_SIGNING_KEY_PKCS8_B64,
      env.HUB_KEY_ID?.trim() || "dmrun-hub-1",
    );
    pubkeyHex = keyMaterial.pubkeyHex;
  }

  const body: DirectoryResponse = {
    schema_version: 1,
    generated_at: nowMs,
    hub_name: env.HUB_NAME?.trim() || "DMRun Community Directory",
    ...(pubkeyHex ? { pubkey_hex: pubkeyHex } : {}),
    servers,
    mirrors,
  };

  return jsonResponse(body, 200, DIRECTORY_CACHE_CONTROL);
}

async function readBoundedJson(request: Request, maxBytes: number): Promise<Record<string, unknown> | null> {
  const contentLength = request.headers.get("Content-Length");
  if (contentLength) {
    const declared = Number.parseInt(contentLength, 10);
    if (Number.isFinite(declared) && declared > maxBytes) {
      return null;
    }
  }
  const reader = request.body?.getReader();
  if (!reader) return null;

  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (value) {
        total += value.byteLength;
        if (total > maxBytes) {
          await reader.cancel();
          return null;
        }
        chunks.push(value);
      }
    }
  } finally {
    reader.releaseLock();
  }

  const merged = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }
  try {
    const parsed: unknown = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(merged));
    if (typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
    return null;
  } catch {
    return null;
  }
}

export async function handleHeartbeat(
  request: Request,
  env: HubEnv,
  ctx: WorkerExecutionContextLike,
): Promise<Response> {
  const bearerToken = extractBearerToken(request);
  if (!bearerToken) {
    return jsonResponse({ error: "unauthorized" }, 401, "no-store");
  }

  const payload = await readBoundedJson(request, MAX_HEARTBEAT_BODY_BYTES);
  if (!payload) {
    return jsonResponse({ error: "invalid_json" }, 400, "no-store");
  }

  const id = typeof payload["id"] === "string" ? payload["id"].trim() : "";
  if (!SERVER_ID_RE.test(id)) {
    return jsonResponse({ error: "invalid_server_id" }, 400, "no-store");
  }

  let authorizedByHeartbeatSecret = false;
  let authorized = false;
  if (env.HEARTBEAT_SECRET && env.HEARTBEAT_SECRET.length > 0) {
    authorizedByHeartbeatSecret = await constantTimeEqualString(bearerToken, env.HEARTBEAT_SECRET);
    authorized = authorizedByHeartbeatSecret;
  }
  if (!authorized) {
    const existing = await env.DB.prepare("SELECT token_hash FROM servers WHERE id = ?1")
      .bind(id)
      .first<TokenLookupRow>();
    if (existing?.token_hash) {
      const candidateHash = await sha256Hex(bearerToken);
      authorized = await constantTimeEqualString(candidateHash, existing.token_hash.toLowerCase());
    }
  }
  if (!authorized) {
    return jsonResponse({ error: "unauthorized" }, 401, "no-store");
  }

  const name = typeof payload["name"] === "string" ? payload["name"].trim() : "";
  if (name.length === 0 || name.length > 120) {
    return jsonResponse({ error: "invalid_name" }, 400, "no-store");
  }

  // Self-claimed per-server tokens must stay within public claim-safe HTTP(S) endpoints
  // (preventing post-claim address rewrites to loopback/internal hosts, query URLs, or byond://).
  const address = authorizedByHeartbeatSecret
    ? validateHeartbeatAddress(payload["address"])
    : validateClaimAddress(payload["address"]);
  if (!address) {
    return jsonResponse({ error: "invalid_address" }, 400, "no-store");
  }

  const parsedWebUrl = parseOptionalWebUrl(payload["web_url"]);
  if (!parsedWebUrl.ok) {
    return jsonResponse({ error: "invalid_web_url" }, 400, "no-store");
  }
  if (!authorizedByHeartbeatSecret && parsedWebUrl.value !== null && !validateClaimAddress(parsedWebUrl.value)) {
    return jsonResponse({ error: "invalid_web_url" }, 400, "no-store");
  }
  const webUrl = parsedWebUrl.value;

  let bannerUrl: string | null = null;
  if (payload["banner_url"] !== undefined && payload["banner_url"] !== null && payload["banner_url"] !== "") {
    const validBanner = validateHttpUrl(payload["banner_url"]);
    if (!validBanner) {
      return jsonResponse({ error: "invalid_banner_url" }, 400, "no-store");
    }
    bannerUrl = validBanner;
  }

  const tagline = typeof payload["tagline"] === "string" ? payload["tagline"].trim().slice(0, 240) : "";
  const codebase =
    typeof payload["codebase"] === "string" && payload["codebase"].trim().length > 0
      ? payload["codebase"].trim().slice(0, 64)
      : "unknown";
  const language =
    typeof payload["language"] === "string" && payload["language"].trim().length > 0
      ? payload["language"].trim().slice(0, 32)
      : "en";

  const tags = parseTags(payload["tags"]);
  if (tags === null) {
    return jsonResponse({ error: "invalid_tags" }, 400, "no-store");
  }

  const players = parseNonNegInt(payload["players"], 0, 100_000);
  const maxPlayers = parseNonNegInt(payload["max_players"], 0, 100_000);
  if (players === null || maxPlayers === null) {
    return jsonResponse({ error: "invalid_player_counts" }, 400, "no-store");
  }

  const authMode =
    typeof payload["auth_mode"] === "string" && payload["auth_mode"].trim().length > 0
      ? payload["auth_mode"].trim().slice(0, 32)
      : "legacy";
  const pubkeyAuth = Boolean(payload["pubkey_auth"]);
  const ssoLabel =
    typeof payload["sso_label"] === "string" && payload["sso_label"].trim().length > 0
      ? payload["sso_label"].trim().slice(0, 80)
      : null;
  // A responsive instance can still be booting, verifying a release or
  // shutting down. Keep existing heartbeat semantics for older senders.
  const online = payload["admission_open"] !== false &&
    (payload["online"] === undefined || Boolean(payload["online"]));

  const defaultTtlMs = parsePositiveInt(env.SERVER_STALE_TTL_MS, DEFAULT_STALE_TTL_MS);
  const requestedTtlMs = parseNonNegInt(payload["ttl_ms"], defaultTtlMs, MAX_HEARTBEAT_TTL_MS);
  if (requestedTtlMs === null) {
    return jsonResponse({ error: "invalid_ttl_ms" }, 400, "no-store");
  }
  const effectiveTtlMs = Math.max(MIN_HEARTBEAT_TTL_MS, Math.min(MAX_HEARTBEAT_TTL_MS, requestedTtlMs));

  const nowMs = getNowMs(env);
  const expiresAtMs = nowMs + effectiveTtlMs;

  const runHeartbeatUpsert = async (withWebUrl: boolean): Promise<void> => {
    if (withWebUrl) {
      await env.DB.prepare(
        `INSERT INTO servers (
           id, name, address, web_url, tagline, banner_url, codebase, language, tags_json,
           players, max_players, auth_mode, pubkey_auth, sso_label, online,
           last_seen_ms, expires_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           address = excluded.address,
           web_url = excluded.web_url,
           tagline = excluded.tagline,
           banner_url = excluded.banner_url,
           codebase = excluded.codebase,
           language = excluded.language,
           tags_json = excluded.tags_json,
           players = excluded.players,
           max_players = excluded.max_players,
           auth_mode = excluded.auth_mode,
           pubkey_auth = excluded.pubkey_auth,
           sso_label = excluded.sso_label,
           online = excluded.online,
           last_seen_ms = excluded.last_seen_ms,
           expires_at_ms = excluded.expires_at_ms`,
      )
        .bind(
          id,
          name,
          address,
          webUrl,
          tagline,
          bannerUrl,
          codebase,
          language,
          JSON.stringify(tags),
          players,
          maxPlayers,
          authMode,
          pubkeyAuth ? 1 : 0,
          ssoLabel,
          online ? 1 : 0,
          nowMs,
          expiresAtMs,
        )
        .run();
      return;
    }
    await env.DB.prepare(
      `INSERT INTO servers (
         id, name, address, tagline, banner_url, codebase, language, tags_json,
         players, max_players, auth_mode, pubkey_auth, sso_label, online,
         last_seen_ms, expires_at_ms
       ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
       ON CONFLICT(id) DO UPDATE SET
         name = excluded.name,
         address = excluded.address,
         tagline = excluded.tagline,
         banner_url = excluded.banner_url,
         codebase = excluded.codebase,
         language = excluded.language,
         tags_json = excluded.tags_json,
         players = excluded.players,
         max_players = excluded.max_players,
         auth_mode = excluded.auth_mode,
         pubkey_auth = excluded.pubkey_auth,
         sso_label = excluded.sso_label,
         online = excluded.online,
         last_seen_ms = excluded.last_seen_ms,
         expires_at_ms = excluded.expires_at_ms`,
    )
      .bind(
        id,
        name,
        address,
        tagline,
        bannerUrl,
        codebase,
        language,
        JSON.stringify(tags),
        players,
        maxPlayers,
        authMode,
        pubkeyAuth ? 1 : 0,
        ssoLabel,
        online ? 1 : 0,
        nowMs,
        expiresAtMs,
      )
      .run();
  };

  try {
    await runHeartbeatUpsert(true);
  } catch (error) {
    if (!isMissingWebUrlColumnError(error)) {
      throw error;
    }
    const migrated = await tryMigrateWebUrlColumn(env.DB);
    await runHeartbeatUpsert(migrated);
  }

  ctx.waitUntil(pruneExpiredDynamicServers(env.DB, nowMs));

  const server: DirectoryServer = {
    id,
    name,
    address,
    web_url: resolveWebUrl(address, webUrl),
    tagline,
    banner_url: bannerUrl,
    codebase,
    language,
    tags,
    players,
    max_players: maxPlayers,
    auth_mode: authMode,
    pubkey_auth: pubkeyAuth,
    sso_label: ssoLabel,
    online,
    last_seen_ms: nowMs,
  };

  return jsonResponse({ ok: true, server, expires_at_ms: expiresAtMs }, 200, "no-store");
}

function isBlockedIpv4Octets(a: number, b: number, c: number, d: number): boolean {
  if (
    !Number.isInteger(a) ||
    !Number.isInteger(b) ||
    !Number.isInteger(c) ||
    !Number.isInteger(d) ||
    a < 0 ||
    a > 255 ||
    b < 0 ||
    b > 255 ||
    c < 0 ||
    c > 255 ||
    d < 0 ||
    d > 255
  ) {
    return true;
  }
  return (
    a === 0 || // 0.0.0.0/8
    a === 10 || // 10.0.0.0/8
    (a === 100 && b >= 64 && b <= 127) || // 100.64.0.0/10 CGNAT
    a === 127 || // 127.0.0.0/8 loopback
    (a === 169 && b === 254) || // 169.254.0.0/16 link-local & cloud metadata
    (a === 172 && b >= 16 && b <= 31) || // 172.16.0.0/12 private
    (a === 192 && b === 0 && c === 0) || // 192.0.0.0/24 IETF protocol assignments
    (a === 192 && b === 168) || // 192.168.0.0/16 private
    (a === 198 && (b === 18 || b === 19)) || // 198.18.0.0/15 benchmarking
    a >= 224 // multicast & reserved
  );
}

function parseIpv6Groups(raw: string): number[] | null {
  const inner = raw.startsWith("[") && raw.endsWith("]") ? raw.slice(1, -1) : raw;
  if (!inner || inner.includes("%")) return null;
  const halves = inner.split("::");
  if (halves.length > 2) return null;

  const parseSide = (part: string): number[] | null => {
    if (part === "") return [];
    const tokens = part.split(":");
    const groups: number[] = [];
    for (let i = 0; i < tokens.length; i++) {
      const tok = tokens[i]!;
      if (tok.includes(".")) {
        if (i !== tokens.length - 1) return null;
        const m = IPV4_LITERAL_RE.exec(tok);
        if (!m) return null;
        const o1 = Number.parseInt(m[1]!, 10);
        const o2 = Number.parseInt(m[2]!, 10);
        const o3 = Number.parseInt(m[3]!, 10);
        const o4 = Number.parseInt(m[4]!, 10);
        if (o1 > 255 || o2 > 255 || o3 > 255 || o4 > 255) return null;
        groups.push((o1 << 8) | o2, (o3 << 8) | o4);
      } else {
        if (!/^[0-9a-f]{1,4}$/i.test(tok)) return null;
        groups.push(Number.parseInt(tok, 16));
      }
    }
    return groups;
  };

  const left = parseSide(halves[0]!);
  if (!left) return null;
  if (halves.length === 1) {
    return left.length === 8 ? left : null;
  }
  const right = parseSide(halves[1]!);
  if (!right) return null;
  const missing = 8 - (left.length + right.length);
  if (missing < 1) return null;
  return [...left, ...new Array<number>(missing).fill(0), ...right];
}

function isBlockedIpv6Literal(host: string): boolean {
  const groups = parseIpv6Groups(host);
  if (!groups || groups.length !== 8) return true;
  const [g0, g1, g2, g3, g4, g5, g6, g7] = groups as [
    number,
    number,
    number,
    number,
    number,
    number,
    number,
    number,
  ];
  // :: (unspecified) and ::1 (loopback)
  if (g0 === 0 && g1 === 0 && g2 === 0 && g3 === 0 && g4 === 0 && g5 === 0 && g6 === 0 && g7 <= 1) {
    return true;
  }
  // IPv4-mapped (::ffff:a.b.c.d) & deprecated IPv4-compatible (::a.b.c.d)
  if (g0 === 0 && g1 === 0 && g2 === 0 && g3 === 0 && g4 === 0 && (g5 === 0xffff || g5 === 0)) {
    const a = g6 >> 8;
    const b = g6 & 0xff;
    const c = g7 >> 8;
    const d = g7 & 0xff;
    return g5 === 0 || isBlockedIpv4Octets(a, b, c, d);
  }
  // Unique local (fc00::/7)
  if ((g0 & 0xfe00) === 0xfc00) return true;
  // Link-local (fe80::/10) and deprecated site-local (fec0::/10)
  if ((g0 & 0xffc0) === 0xfe80 || (g0 & 0xffc0) === 0xfec0) return true;
  // Multicast (ff00::/8)
  if ((g0 & 0xff00) === 0xff00) return true;
  // Discard prefix (100::/64) and NAT64 well-known prefix (64:ff9b::/96)
  if (g0 === 0x0100 && g1 === 0 && g2 === 0 && g3 === 0) return true;
  if (g0 === 0x0064 && g1 === 0xff9b) return true;
  // Documentation (2001:db8::/32)
  if (g0 === 0x2001 && g1 === 0x0db8) return true;
  return false;
}

/**
 * Validates a public `http://` or `https://` game server address for self-claim registration,
 * rejecting localhost, loopback, RFC1918/link-local/CGNAT IPv4, private/local IPv6,
 * `*.workers.dev`, embedded credentials, and control characters (SSRF guard).
 */
export function validateClaimAddress(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (trimmed.length === 0 || trimmed.length > 512) return null;
  if (
    trimmed.includes("?") ||
    trimmed.includes("#") ||
    /[\s\u0000-\u001f\u007f\\]/.test(trimmed)
  ) {
    return null;
  }

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return null;
  }
  if (!parsed.hostname || parsed.username !== "" || parsed.password !== "") {
    return null;
  }
  if (parsed.search !== "" || parsed.hash !== "") {
    return null;
  }

  const host = parsed.hostname.toLowerCase();
  if (
    host.length === 0 ||
    host.length > 253 ||
    host.startsWith(".") ||
    host.endsWith(".") ||
    host.includes("..")
  ) {
    return null;
  }

  // IPv6 literal check
  if (host.startsWith("[") || host.includes(":")) {
    if (isBlockedIpv6Literal(host)) {
      return null;
    }
    return parsed.toString();
  }

  // Reject localhost, internal DNS suffixes, and Cloudflare *.workers.dev
  if (
    host === "localhost" ||
    host.endsWith(".localhost") ||
    host.endsWith(".local") ||
    host.endsWith(".internal") ||
    host.endsWith(".arpa") ||
    host === "workers.dev" ||
    host.endsWith(".workers.dev")
  ) {
    return null;
  }

  // Dotted IPv4 literal check
  const ipv4Match = IPV4_LITERAL_RE.exec(host);
  if (ipv4Match) {
    const a = Number.parseInt(ipv4Match[1]!, 10);
    const b = Number.parseInt(ipv4Match[2]!, 10);
    const c = Number.parseInt(ipv4Match[3]!, 10);
    const d = Number.parseInt(ipv4Match[4]!, 10);
    if (isBlockedIpv4Octets(a, b, c, d)) {
      return null;
    }
    return parsed.toString();
  }

  const labels = host.split(".");
  if (labels.length < 2) {
    return null;
  }
  if (labels.every((label) => NUMERIC_LABEL_RE.test(label))) {
    return null;
  }
  if (!labels.every((label) => DNS_LABEL_RE.test(label))) {
    return null;
  }
  const tld = labels[labels.length - 1]!;
  if (!/[a-z]/.test(tld)) {
    return null;
  }

  return parsed.toString();
}

async function consumeClaimRateLimit(
  db: D1DatabaseLike,
  request: Request,
  env: HubEnv,
  nowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const clientIp = await resolveClientIp(request, env);
  const ipHash = await sha256Hex(clientIp);
  const key = `server_claim:${ipHash}`;

  const existing = await db
    .prepare("SELECT count, window_start_ms FROM rate_limits WHERE key = ?1")
    .bind(key)
    .first<RateLimitRow>();

  if (
    existing &&
    nowMs - existing.window_start_ms < CLAIM_RATE_LIMIT_WINDOW_MS &&
    existing.count >= CLAIM_RATE_LIMIT_MAX_PER_HOUR
  ) {
    const remainingMs = existing.window_start_ms + CLAIM_RATE_LIMIT_WINDOW_MS - nowMs;
    return { allowed: false, retryAfterSecs: Math.max(1, Math.ceil(remainingMs / 1000)) };
  }

  await db
    .prepare(
      `INSERT INTO rate_limits (key, count, window_start_ms)
       VALUES (?1, 1, ?2)
       ON CONFLICT(key) DO UPDATE SET
         count = CASE
           WHEN ?2 - rate_limits.window_start_ms >= ?3 THEN 1
           ELSE rate_limits.count + 1
         END,
         window_start_ms = CASE
           WHEN ?2 - rate_limits.window_start_ms >= ?3 THEN ?2
           ELSE rate_limits.window_start_ms
         END`,
    )
    .bind(key, nowMs, CLAIM_RATE_LIMIT_WINDOW_MS)
    .run();

  return { allowed: true };
}

async function pruneClaimRateLimits(db: D1DatabaseLike, nowMs: number): Promise<void> {
  try {
    await db
      .prepare("DELETE FROM rate_limits WHERE window_start_ms <= ?1")
      .bind(nowMs - CLAIM_RATE_LIMIT_WINDOW_MS)
      .run();
  } catch {
    // Best-effort cleanup only.
  }
}

async function probeServerStatus(
  address: string,
  env: HubEnv,
): Promise<{ ok: true } | { ok: false; detail: string }> {
  let parsed: URL;
  try {
    parsed = new URL(address);
  } catch {
    return { ok: false, detail: "invalid_probe_url" };
  }
  if (parsed.search !== "" || parsed.hash !== "") {
    return { ok: false, detail: "invalid_probe_url" };
  }
  const basePath = parsed.pathname.replace(/\/+$/, "");
  const probeUrl = `${parsed.origin}${basePath}/status`;
  const fetchFn = env.fetchClaimProbe ?? fetch;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), CLAIM_PROBE_TIMEOUT_MS);

  try {
    const response = await fetchFn(probeUrl, {
      method: "GET",
      redirect: "error",
      signal: controller.signal,
      headers: {
        Accept: "application/json",
        "User-Agent": "dmrun-cf-hub-claim-probe/1",
      },
    });
    if (response.status !== 200) {
      await response.body?.cancel().catch(() => {});
      return { ok: false, detail: `status endpoint returned HTTP ${response.status}` };
    }
    const reader = response.body?.getReader();
    if (!reader) {
      return { ok: false, detail: "empty status response body" };
    }
    const chunks: Uint8Array[] = [];
    let total = 0;
    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        if (value) {
          total += value.byteLength;
          if (total > MAX_CLAIM_PROBE_BODY_BYTES) {
            await reader.cancel();
            return { ok: false, detail: "status response too large" };
          }
          chunks.push(value);
        }
      }
    } finally {
      reader.releaseLock();
    }
    const merged = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
      merged.set(chunk, offset);
      offset += chunk.byteLength;
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(merged));
    } catch {
      return { ok: false, detail: "status endpoint did not return valid JSON" };
    }
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
      return { ok: false, detail: "status endpoint JSON must be an object" };
    }
    if ("admission_open" in parsed && parsed.admission_open === false) {
      return { ok: false, detail: "server is not accepting players yet" };
    }
    return { ok: true };
  } catch (error) {
    const isAbort = error instanceof Error && error.name === "AbortError";
    return {
      ok: false,
      detail: isAbort
        ? "timed out waiting for GET /status"
        : error instanceof Error
          ? error.message
          : "network error probing GET /status",
    };
  } finally {
    clearTimeout(timer);
  }
}

export async function handleClaimServer(
  request: Request,
  env: HubEnv,
  ctx: WorkerExecutionContextLike,
): Promise<Response> {
  const payload = await readBoundedJson(request, MAX_HEARTBEAT_BODY_BYTES);
  if (!payload) {
    return jsonResponse({ error: "invalid_json" }, 400, "no-store");
  }

  const id = typeof payload["id"] === "string" ? payload["id"].trim() : "";
  if (!SERVER_ID_RE.test(id)) {
    return jsonResponse({ error: "invalid_server_id" }, 400, "no-store");
  }

  const name = typeof payload["name"] === "string" ? payload["name"].trim() : "";
  if (name.length === 0 || name.length > 120) {
    return jsonResponse({ error: "invalid_name" }, 400, "no-store");
  }

  const address = validateClaimAddress(payload["address"]);
  if (!address) {
    return jsonResponse({ error: "invalid_address" }, 400, "no-store");
  }

  const parsedWebUrl = parseOptionalWebUrl(payload["web_url"]);
  if (!parsedWebUrl.ok) {
    return jsonResponse({ error: "invalid_web_url" }, 400, "no-store");
  }
  if (parsedWebUrl.value !== null && !validateClaimAddress(parsedWebUrl.value)) {
    return jsonResponse({ error: "invalid_web_url" }, 400, "no-store");
  }
  const webUrl = parsedWebUrl.value;

  let bannerUrl: string | null = null;
  if (
    payload["banner_url"] !== undefined &&
    payload["banner_url"] !== null &&
    payload["banner_url"] !== ""
  ) {
    const validBanner = validateHttpUrl(payload["banner_url"]);
    if (!validBanner) {
      return jsonResponse({ error: "invalid_banner_url" }, 400, "no-store");
    }
    bannerUrl = validBanner;
  }

  const tagline =
    typeof payload["tagline"] === "string" ? payload["tagline"].trim().slice(0, 240) : "";
  const codebase =
    typeof payload["codebase"] === "string" && payload["codebase"].trim().length > 0
      ? payload["codebase"].trim().slice(0, 64)
      : "unknown";
  const language =
    typeof payload["language"] === "string" && payload["language"].trim().length > 0
      ? payload["language"].trim().slice(0, 32)
      : "en";

  const tags = parseTags(payload["tags"]);
  if (tags === null) {
    return jsonResponse({ error: "invalid_tags" }, 400, "no-store");
  }

  const players = parseNonNegInt(payload["players"], 0, 100_000);
  const maxPlayers = parseNonNegInt(payload["max_players"], 0, 100_000);
  if (players === null || maxPlayers === null) {
    return jsonResponse({ error: "invalid_player_counts" }, 400, "no-store");
  }

  const authMode =
    typeof payload["auth_mode"] === "string" && payload["auth_mode"].trim().length > 0
      ? payload["auth_mode"].trim().slice(0, 32)
      : "legacy";
  const pubkeyAuth = Boolean(payload["pubkey_auth"]);
  const ssoLabel =
    typeof payload["sso_label"] === "string" && payload["sso_label"].trim().length > 0
      ? payload["sso_label"].trim().slice(0, 80)
      : null;

  const nowMs = getNowMs(env);

  const rateCheck = await consumeClaimRateLimit(env.DB, request, env, nowMs);
  if (!rateCheck.allowed) {
    return jsonResponse(
      { error: "rate_limited", retry_after: rateCheck.retryAfterSecs },
      429,
      "no-store",
      { "Retry-After": String(rateCheck.retryAfterSecs) },
    );
  }
  ctx.waitUntil(pruneClaimRateLimits(env.DB, nowMs));

  const existing = await env.DB.prepare("SELECT token_hash, expires_at_ms FROM servers WHERE id = ?1")
    .bind(id)
    .first<TokenLookupRow>();
  if (existing && (existing.token_hash || Number(existing.expires_at_ms ?? 0) > nowMs)) {
    return jsonResponse({ error: "server_id_claimed" }, 409, "no-store");
  }

  let verified = false;
  if (env.SKIP_CLAIM_PROBE !== "1") {
    const probe = await probeServerStatus(address, env);
    if (!probe.ok) {
      return jsonResponse(
        { error: "server_unreachable", detail: probe.detail },
        422,
        "no-store",
      );
    }
    verified = true;
  }

  const tokenBytes = new Uint8Array(32);
  crypto.getRandomValues(tokenBytes);
  const serverToken = bytesToHex(tokenBytes);
  const tokenHash = await sha256Hex(serverToken);

  const ttlMs = parsePositiveInt(env.SERVER_STALE_TTL_MS, DEFAULT_STALE_TTL_MS);
  const expiresAtMs = nowMs + ttlMs;

  const runClaimUpsert = async (withWebUrl: boolean) => {
    if (withWebUrl) {
      return env.DB.prepare(
        `INSERT INTO servers (
           id, name, address, web_url, tagline, banner_url, codebase, language, tags_json,
           players, max_players, auth_mode, pubkey_auth, sso_label, online,
           last_seen_ms, expires_at_ms, token_hash
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 1, ?15, ?16, ?17)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           address = excluded.address,
           web_url = excluded.web_url,
           tagline = excluded.tagline,
           banner_url = excluded.banner_url,
           codebase = excluded.codebase,
           language = excluded.language,
           tags_json = excluded.tags_json,
           players = excluded.players,
           max_players = excluded.max_players,
           auth_mode = excluded.auth_mode,
           pubkey_auth = excluded.pubkey_auth,
           sso_label = excluded.sso_label,
           online = 1,
           last_seen_ms = excluded.last_seen_ms,
           expires_at_ms = excluded.expires_at_ms,
           token_hash = excluded.token_hash
         WHERE servers.token_hash IS NULL AND servers.expires_at_ms <= ?15`,
      )
        .bind(
          id,
          name,
          address,
          webUrl,
          tagline,
          bannerUrl,
          codebase,
          language,
          JSON.stringify(tags),
          players,
          maxPlayers,
          authMode,
          pubkeyAuth ? 1 : 0,
          ssoLabel,
          nowMs,
          expiresAtMs,
          tokenHash,
        )
        .run();
    }
    return env.DB.prepare(
      `INSERT INTO servers (
         id, name, address, tagline, banner_url, codebase, language, tags_json,
         players, max_players, auth_mode, pubkey_auth, sso_label, online,
         last_seen_ms, expires_at_ms, token_hash
       ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1, ?14, ?15, ?16)
       ON CONFLICT(id) DO UPDATE SET
         name = excluded.name,
         address = excluded.address,
         tagline = excluded.tagline,
         banner_url = excluded.banner_url,
         codebase = excluded.codebase,
         language = excluded.language,
         tags_json = excluded.tags_json,
         players = excluded.players,
         max_players = excluded.max_players,
         auth_mode = excluded.auth_mode,
         pubkey_auth = excluded.pubkey_auth,
         sso_label = excluded.sso_label,
         online = 1,
         last_seen_ms = excluded.last_seen_ms,
         expires_at_ms = excluded.expires_at_ms,
         token_hash = excluded.token_hash
       WHERE servers.token_hash IS NULL AND servers.expires_at_ms <= ?14`,
    )
      .bind(
        id,
        name,
        address,
        tagline,
        bannerUrl,
        codebase,
        language,
        JSON.stringify(tags),
        players,
        maxPlayers,
        authMode,
        pubkeyAuth ? 1 : 0,
        ssoLabel,
        nowMs,
        expiresAtMs,
        tokenHash,
      )
      .run();
  };

  let result;
  try {
    result = await runClaimUpsert(true);
  } catch (error) {
    if (!isMissingWebUrlColumnError(error)) {
      throw error;
    }
    const migrated = await tryMigrateWebUrlColumn(env.DB);
    result = await runClaimUpsert(migrated);
  }

  if (result.meta?.changes === 0) {
    return jsonResponse({ error: "server_id_claimed" }, 409, "no-store");
  }

  ctx.waitUntil(pruneExpiredDynamicServers(env.DB, nowMs));

  return jsonResponse(
    {
      ok: true,
      server_id: id,
      server_token: serverToken,
      web_url: resolveWebUrl(address, webUrl),
      expires_at_ms: expiresAtMs,
      verified,
    },
    201,
    "no-store",
  );
}
