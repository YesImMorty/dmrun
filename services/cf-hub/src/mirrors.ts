// Voluntary Community Mirror Registry with Cryptographic Anti-Poisoning Verification.
// Endpoints:
//   GET    /api/v1/mirrors           (public healthy mirrors list, cached 60s)
//   POST   /api/v1/mirrors/register  (open voluntary registration + active /api/v1/pubkey probe)
//   POST   /api/v1/mirrors/verify    (unauthenticated re-verification heartbeat)
//   DELETE /api/v1/mirrors/:id       (community deregistration via manage_token or HEARTBEAT_SECRET)

import {
  base64UrlEncode,
  constantTimeEqualString,
  getNowMs,
  loadSigningKeyMaterial,
  parsePositiveInt,
  resolveClientIp,
  sha256Hex,
} from "./crypto.ts";
import type { D1DatabaseLike, HubEnv, WorkerExecutionContextLike } from "./crypto.ts";

declare module "./crypto.ts" {
  interface HubEnv {
    MIRROR_STALE_TTL_MS?: string;
    // Optional test-only hook overriding outbound mirror probe fetch (never set in production).
    fetchMirrorProbe?: typeof fetch;
  }
}

export interface PublicMirrorEntry {
  id: string;
  url: string;
  operator: string;
  region: string;
  note?: string;
  last_verified_ms: number;
}

export interface MirrorsListResponse {
  schema_version: 1;
  generated_at: number;
  hub_name: string;
  pubkey_hex?: string;
  mirrors: PublicMirrorEntry[];
}

interface MirrorDbRow {
  id: string;
  url: string;
  operator: string;
  region: string;
  note: string;
  pubkey_hex: string;
  manage_token_hash: string;
  status: string;
  last_verified_ms: number;
  created_at_ms: number;
  updated_at_ms: number;
}

interface PublicMirrorDbRow {
  id: string;
  url: string;
  operator: string;
  region: string;
  note: string;
  last_verified_ms: number;
}

interface RateLimitRow {
  count: number;
  window_start_ms: number;
}

const DEFAULT_MIRROR_STALE_TTL_MS = 7 * 24 * 60 * 60 * 1000;
const MIRROR_PROBE_TIMEOUT_MS = 4_000;
const MAX_ACTIVE_MIRRORS = 100;
const MAX_MIRROR_BODY_BYTES = 8 * 1024;
const MAX_PROBE_BODY_BYTES = 8 * 1024;
const RATE_LIMIT_WINDOW_MS = 60 * 60 * 1000;
const RATE_LIMIT_MAX_PER_HOUR = 10;
const MIRROR_LIST_CACHE_CONTROL = "public, max-age=60, s-maxage=60";

const DNS_LABEL_RE = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
const REGION_RE = /^[A-Z][A-Z0-9_-]{1,15}$/;
const PUBKEY_HEX_RE = /^[0-9a-f]{64}$/;
const CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/;
const IPV4_LITERAL_RE = /^\d{1,3}(?:\.\d{1,3}){3}$/;
const NUMERIC_LABEL_RE = /^(?:0x[0-9a-f]+|\d+)$/i;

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

function extractBearerToken(request: Request): string | null {
  const header = request.headers.get("Authorization");
  if (!header) return null;
  const match = /^Bearer\s+(.+)$/i.exec(header.trim());
  const token = match?.[1]?.trim();
  return token && token.length > 0 ? token : null;
}

function mirrorHostname(url: string): string | null {
  try {
    return new URL(url).hostname.toLowerCase();
  } catch {
    return null;
  }
}

async function readBoundedJsonStream(
  body: ReadableStream<Uint8Array> | null,
  contentLengthHeader: string | null,
  maxBytes: number,
): Promise<Record<string, unknown> | null> {
  if (contentLengthHeader) {
    const declared = Number.parseInt(contentLengthHeader, 10);
    if (Number.isFinite(declared) && declared > maxBytes) {
      return null;
    }
  }
  const reader = body?.getReader();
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

function isBlockedIpv4OrNumericHost(host: string, labels: string[]): boolean {
  if (IPV4_LITERAL_RE.test(host)) {
    return true;
  }
  if (labels.every((label) => NUMERIC_LABEL_RE.test(label))) {
    return true;
  }
  // Defense-in-depth checks for private / loopback / link-local prefixes.
  const first = Number.parseInt(labels[0] ?? "", 10);
  const second = Number.parseInt(labels[1] ?? "", 10);
  if (
    labels.length === 4 &&
    labels.every((l) => /^\d+$/.test(l)) &&
    (first === 0 ||
      first === 10 ||
      first === 127 ||
      (first === 169 && second === 254) ||
      (first === 172 && second >= 16 && second <= 31) ||
      (first === 192 && second === 168))
  ) {
    return true;
  }
  return false;
}

/**
 * Validates and normalizes a community mirror base URL with strict SSRF protection.
 * Accepts only public `https://` domain URLs (optional subpath, trailing slashes stripped).
 * Rejects `http://`, credentials, query/hash, `*.workers.dev`, localhost, private/loopback/
 * link-local ranges, IPv6 literals, and numeric IP literals.
 */
export function validateMirrorUrl(raw: string): string | null {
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

  if (parsed.protocol !== "https:") {
    return null;
  }
  if (parsed.username !== "" || parsed.password !== "") {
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

  // Reject IPv6 literals (including ::1, fc00::/7, fe80::/10, IPv4-mapped IPv6).
  if (host.startsWith("[") || host.includes(":")) {
    return null;
  }

  // Reject localhost, internal DNS suffixes, and Cloudflare *.workers.dev domains.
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

  const labels = host.split(".");
  if (labels.length < 2) {
    return null;
  }
  if (isBlockedIpv4OrNumericHost(host, labels)) {
    return null;
  }
  if (!labels.every((label) => DNS_LABEL_RE.test(label))) {
    return null;
  }
  const tld = labels[labels.length - 1]!;
  if (!/[a-z]/.test(tld)) {
    return null;
  }

  if (parsed.pathname.includes("//") || parsed.pathname.length > 128) {
    return null;
  }
  const cleanPath = parsed.pathname.replace(/\/+$/, "");
  return `${parsed.origin}${cleanPath}`;
}

function normalizeOperator(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  const codePoints = Array.from(trimmed);
  if (codePoints.length < 2 || codePoints.length > 48 || CONTROL_CHAR_RE.test(trimmed)) {
    return null;
  }
  return trimmed;
}

function normalizeRegion(raw: unknown): string | null {
  if (raw === undefined || raw === null || raw === "") {
    return "GLOBAL";
  }
  if (typeof raw !== "string") return null;
  const upper = raw.trim().toUpperCase();
  if (upper.length === 0) return "GLOBAL";
  if (!REGION_RE.test(upper)) return null;
  return upper;
}

function normalizeNote(raw: unknown): string | null {
  if (raw === undefined || raw === null) return "";
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (CONTROL_CHAR_RE.test(trimmed) || Array.from(trimmed).length > 160) {
    return null;
  }
  return trimmed;
}

function generateManageToken(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  return `dmrm1_${base64UrlEncode(bytes)}`;
}

function rowToPublicMirror(row: PublicMirrorDbRow): PublicMirrorEntry {
  return {
    id: row.id,
    url: row.url,
    operator: row.operator,
    region: row.region,
    ...(row.note ? { note: row.note } : {}),
    last_verified_ms: Number(row.last_verified_ms) || 0,
  };
}

async function consumeIpRateLimit(
  db: D1DatabaseLike,
  request: Request,
  env: HubEnv,
  bucket: string,
  nowMs: number,
  maxPerWindow: number,
  windowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const ip = await resolveClientIp(request, env);
  const ipHash = await sha256Hex(ip);
  const key = `${bucket}:${ipHash}`;

  const existing = await db
    .prepare("SELECT count, window_start_ms FROM rate_limits WHERE key = ?1")
    .bind(key)
    .first<RateLimitRow>();

  if (existing && nowMs - existing.window_start_ms < windowMs && existing.count >= maxPerWindow) {
    const remainingMs = existing.window_start_ms + windowMs - nowMs;
    const retryAfterSecs = Math.max(1, Math.ceil(remainingMs / 1000));
    return { allowed: false, retryAfterSecs };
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
    .bind(key, nowMs, windowMs)
    .run();

  return { allowed: true };
}

async function pruneExpiredRateLimits(db: D1DatabaseLike, nowMs: number): Promise<void> {
  try {
    await db
      .prepare("DELETE FROM rate_limits WHERE window_start_ms <= ?1")
      .bind(nowMs - RATE_LIMIT_WINDOW_MS)
      .run();
  } catch (error) {
    console.error(
      JSON.stringify({
        message: "rate_limit_prune_failed",
        error: error instanceof Error ? error.message : String(error),
      }),
    );
  }
}

async function probeMirrorPubkey(
  normalizedUrl: string,
  expectedPubkeyHex: string,
  env: HubEnv,
): Promise<{ ok: true } | { ok: false; reason: string }> {
  const fetchFn = env.fetchMirrorProbe ?? fetch;
  const probeUrl = `${normalizedUrl}/api/v1/pubkey`;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), MIRROR_PROBE_TIMEOUT_MS);

  try {
    const response = await fetchFn(probeUrl, {
      method: "GET",
      redirect: "error",
      signal: controller.signal,
      headers: {
        Accept: "application/json",
        "User-Agent": "dmrun-cf-hub-mirror-probe/1",
      },
    });
    if (response.status !== 200) {
      await response.body?.cancel().catch(() => {});
      return { ok: false, reason: `unexpected_status_${response.status}` };
    }
    const payload = await readBoundedJsonStream(
      response.body,
      response.headers.get("Content-Length"),
      MAX_PROBE_BODY_BYTES,
    );
    if (!payload || typeof payload["pubkey_hex"] !== "string") {
      return { ok: false, reason: "missing_pubkey_hex" };
    }
    const probedHex = payload["pubkey_hex"].trim().toLowerCase();
    if (!PUBKEY_HEX_RE.test(probedHex)) {
      return { ok: false, reason: "malformed_pubkey_hex" };
    }
    const matches = await constantTimeEqualString(probedHex, expectedPubkeyHex.toLowerCase());
    if (!matches) {
      return { ok: false, reason: "pubkey_mismatch" };
    }
    return { ok: true };
  } catch (error) {
    const isAbort = error instanceof Error && error.name === "AbortError";
    return { ok: false, reason: isAbort ? "probe_timeout" : "probe_network_error" };
  } finally {
    clearTimeout(timer);
  }
}

async function isAuthorizedForMirror(
  bearerToken: string,
  storedManageTokenHash: string | null,
  env: HubEnv,
): Promise<boolean> {
  if (env.HEARTBEAT_SECRET && env.HEARTBEAT_SECRET.length > 0) {
    if (await constantTimeEqualString(bearerToken, env.HEARTBEAT_SECRET)) {
      return true;
    }
  }
  if (storedManageTokenHash) {
    const candidateHash = await sha256Hex(bearerToken);
    if (await constantTimeEqualString(candidateHash, storedManageTokenHash.toLowerCase())) {
      return true;
    }
  }
  return false;
}

/**
 * Returns verified, fresh community mirrors ordered with `CN` (or the requested
 * region) first, then most recently verified. Used by both `/api/v1/mirrors` and
 * `/api/v1/servers` / `/servers.json`.
 */
export async function listHealthyMirrors(
  env: HubEnv,
  limit = 24,
  regionFilter?: string,
): Promise<PublicMirrorEntry[]> {
  const nowMs = getNowMs(env);
  const staleTtlMs = parsePositiveInt(env.MIRROR_STALE_TTL_MS, DEFAULT_MIRROR_STALE_TTL_MS);
  const minLastVerifiedMs = nowMs - staleTtlMs;
  const boundedLimit = Math.max(1, Math.min(MAX_ACTIVE_MIRRORS, Math.trunc(limit)));
  const normalizedRegion = regionFilter?.trim().toUpperCase() || "";

  try {
    const queryResult = normalizedRegion
      ? await env.DB.prepare(
          `SELECT id, url, operator, region, note, last_verified_ms
           FROM mirrors
           WHERE status = 'verified' AND last_verified_ms >= ?1 AND region = ?2
           ORDER BY last_verified_ms DESC, id ASC
           LIMIT ?3`,
        )
          .bind(minLastVerifiedMs, normalizedRegion, boundedLimit)
          .all<PublicMirrorDbRow>()
      : await env.DB.prepare(
          `SELECT id, url, operator, region, note, last_verified_ms
           FROM mirrors
           WHERE status = 'verified' AND last_verified_ms >= ?1
           ORDER BY CASE WHEN region = 'CN' THEN 0 ELSE 1 END ASC, last_verified_ms DESC, id ASC
           LIMIT ?2`,
        )
          .bind(minLastVerifiedMs, boundedLimit)
          .all<PublicMirrorDbRow>();

    return queryResult.results.map(rowToPublicMirror);
  } catch (error) {
    const msg = error instanceof Error ? error.message.toLowerCase() : String(error).toLowerCase();
    if (msg.includes("no such table")) {
      console.error(JSON.stringify({ message: "mirrors_table_missing" }));
      return [];
    }
    throw error;
  }
}

export async function handleListMirrors(request: Request, env: HubEnv): Promise<Response> {
  const url = new URL(request.url);
  const rawRegion = url.searchParams.get("region")?.trim() ?? "";
  let regionFilter: string | undefined;
  if (rawRegion.length > 0) {
    const upper = rawRegion.toUpperCase();
    if (!REGION_RE.test(upper)) {
      return jsonResponse({ error: "invalid_region" }, 400, "no-store");
    }
    regionFilter = upper;
  }

  const nowMs = getNowMs(env);
  const mirrors = await listHealthyMirrors(env, MAX_ACTIVE_MIRRORS, regionFilter);

  let pubkeyHex: string | undefined;
  if (env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    const keyMaterial = await loadSigningKeyMaterial(
      env.HUB_SIGNING_KEY_PKCS8_B64,
      env.HUB_KEY_ID?.trim() || "dmrun-hub-1",
    );
    pubkeyHex = keyMaterial.pubkeyHex;
  }

  const body: MirrorsListResponse = {
    schema_version: 1,
    generated_at: nowMs,
    hub_name: env.HUB_NAME?.trim() || "DMRun Community Directory",
    ...(pubkeyHex ? { pubkey_hex: pubkeyHex } : {}),
    mirrors,
  };

  return jsonResponse(body, 200, MIRROR_LIST_CACHE_CONTROL);
}

export async function handleRegisterMirror(
  request: Request,
  env: HubEnv,
  ctx: WorkerExecutionContextLike,
): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return jsonResponse({ error: "signing_key_unconfigured" }, 503, "no-store");
  }

  const payload = await readBoundedJsonStream(
    request.body,
    request.headers.get("Content-Length"),
    MAX_MIRROR_BODY_BYTES,
  );
  if (!payload) {
    return jsonResponse({ error: "invalid_json" }, 400, "no-store");
  }

  const normalizedUrl =
    typeof payload["url"] === "string" ? validateMirrorUrl(payload["url"]) : null;
  if (!normalizedUrl) {
    return jsonResponse({ error: "invalid_mirror_url" }, 400, "no-store");
  }

  const hasOperatorField = payload["operator"] !== undefined;
  const parsedOperator = hasOperatorField ? normalizeOperator(payload["operator"]) : null;
  if (hasOperatorField && !parsedOperator) {
    return jsonResponse({ error: "invalid_operator" }, 400, "no-store");
  }

  const hasRegionField =
    payload["region"] !== undefined && payload["region"] !== null && payload["region"] !== "";
  const parsedRegion = normalizeRegion(payload["region"]);
  if (!parsedRegion) {
    return jsonResponse({ error: "invalid_region" }, 400, "no-store");
  }

  const hasNoteField = payload["note"] !== undefined && payload["note"] !== null;
  const parsedNote = normalizeNote(payload["note"]);
  if (parsedNote === null) {
    return jsonResponse({ error: "invalid_note" }, 400, "no-store");
  }

  const nowMs = getNowMs(env);
  const staleTtlMs = parsePositiveInt(env.MIRROR_STALE_TTL_MS, DEFAULT_MIRROR_STALE_TTL_MS);
  const minLastVerifiedMs = nowMs - staleTtlMs;

  const rateCheck = await consumeIpRateLimit(
    env.DB,
    request,
    env,
    "mirror_reg",
    nowMs,
    RATE_LIMIT_MAX_PER_HOUR,
    RATE_LIMIT_WINDOW_MS,
  );
  if (!rateCheck.allowed) {
    return jsonResponse(
      { error: "rate_limited", retry_after: rateCheck.retryAfterSecs },
      429,
      "no-store",
      { "Retry-After": String(rateCheck.retryAfterSecs) },
    );
  }
  ctx.waitUntil(pruneExpiredRateLimits(env.DB, nowMs));

  // Prune stale mirrors past TTL so abandoned mirrors do not consume capacity or lock domains.
  await env.DB.prepare("DELETE FROM mirrors WHERE last_verified_ms < ?1")
    .bind(minLastVerifiedMs)
    .run();

  const existing = await env.DB.prepare(
    `SELECT id, url, operator, region, note, pubkey_hex, manage_token_hash, status,
            last_verified_ms, created_at_ms, updated_at_ms
     FROM mirrors
     WHERE url = ?1`,
  )
    .bind(normalizedUrl)
    .first<MirrorDbRow>();

  const bearerToken = extractBearerToken(request);
  let authorizedToUpdate = false;

  if (existing) {
    if (bearerToken) {
      authorizedToUpdate = await isAuthorizedForMirror(
        bearerToken,
        existing.manage_token_hash,
        env,
      );
      if (!authorizedToUpdate) {
        return jsonResponse({ error: "unauthorized" }, 401, "no-store");
      }
    } else {
      const wantsOperatorChange = parsedOperator !== null && parsedOperator !== existing.operator;
      const wantsRegionChange = hasRegionField && parsedRegion !== existing.region;
      const wantsNoteChange = hasNoteField && parsedNote !== existing.note;
      if (wantsOperatorChange || wantsRegionChange || wantsNoteChange) {
        return jsonResponse({ error: "unauthorized" }, 401, "no-store");
      }
    }
  } else {
    const regSecret = env.MIRROR_REGISTER_SECRET?.trim();
    if (regSecret) {
      let authorized = false;
      if (bearerToken) {
        authorized = await constantTimeEqualString(bearerToken, regSecret);
        if (!authorized && env.HEARTBEAT_SECRET?.trim()) {
          authorized = await constantTimeEqualString(bearerToken, env.HEARTBEAT_SECRET.trim());
        }
      }
      if (!authorized) {
        return jsonResponse({ error: "unauthorized" }, 401, "no-store");
      }
    }
    if (!parsedOperator) {
      return jsonResponse({ error: "invalid_operator" }, 400, "no-store");
    }
    // Enforce at most one active mirror per hostname so a single domain cannot flood
    // capacity with distinct subpaths (/m1../m100).
    const activeRows = await env.DB.prepare(
      "SELECT url FROM mirrors WHERE status = 'verified' AND last_verified_ms >= ?1",
    )
      .bind(minLastVerifiedMs)
      .all<{ url: string }>();
    if (activeRows.results.length >= MAX_ACTIVE_MIRRORS) {
      return jsonResponse({ error: "mirror_capacity_reached" }, 409, "no-store");
    }
    const targetHost = mirrorHostname(normalizedUrl);
    if (targetHost && activeRows.results.some((row) => mirrorHostname(row.url) === targetHost)) {
      return jsonResponse({ error: "mirror_host_registered" }, 409, "no-store");
    }
  }

  const hubKey = await loadSigningKeyMaterial(
    env.HUB_SIGNING_KEY_PKCS8_B64,
    env.HUB_KEY_ID?.trim() || "dmrun-hub-1",
  );

  // Cryptographic anti-poisoning verification: actively probe <mirror>/api/v1/pubkey.
  const probeResult = await probeMirrorPubkey(normalizedUrl, hubKey.pubkeyHex, env);
  if (!probeResult.ok) {
    console.warn(
      JSON.stringify({
        message: "mirror_verification_failed",
        url: normalizedUrl,
        reason: probeResult.reason,
      }),
    );
    return jsonResponse(
      { error: "mirror_verification_failed", reason: probeResult.reason },
      422,
      "no-store",
    );
  }

  if (existing) {
    const nextOperator = authorizedToUpdate && parsedOperator ? parsedOperator : existing.operator;
    const nextRegion = authorizedToUpdate && hasRegionField ? parsedRegion : existing.region;
    const nextNote = authorizedToUpdate && hasNoteField ? parsedNote : existing.note;

    await env.DB.prepare(
      `UPDATE mirrors
       SET operator = ?1,
           region = ?2,
           note = ?3,
           pubkey_hex = ?4,
           status = 'verified',
           last_verified_ms = ?5,
           updated_at_ms = ?5
       WHERE id = ?6`,
    )
      .bind(nextOperator, nextRegion, nextNote, hubKey.pubkeyHex, nowMs, existing.id)
      .run();

    const mirror = rowToPublicMirror({
      id: existing.id,
      url: existing.url,
      operator: nextOperator,
      region: nextRegion,
      note: nextNote,
      last_verified_ms: nowMs,
    });
    return jsonResponse({ ok: true, mirror }, 200, "no-store");
  }

  const id = crypto.randomUUID();
  const manageToken = generateManageToken();
  const manageTokenHash = await sha256Hex(manageToken);

  await env.DB.prepare(
    `INSERT INTO mirrors (
       id, url, operator, region, note, pubkey_hex, manage_token_hash,
       status, last_verified_ms, created_at_ms, updated_at_ms
     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'verified', ?8, ?8, ?8)`,
  )
    .bind(
      id,
      normalizedUrl,
      parsedOperator!,
      parsedRegion,
      parsedNote,
      hubKey.pubkeyHex,
      manageTokenHash,
      nowMs,
    )
    .run();

  const mirror = rowToPublicMirror({
    id,
    url: normalizedUrl,
    operator: parsedOperator!,
    region: parsedRegion,
    note: parsedNote,
    last_verified_ms: nowMs,
  });

  return jsonResponse({ ok: true, mirror, manage_token: manageToken }, 201, "no-store");
}

export async function handleVerifyMirror(
  request: Request,
  env: HubEnv,
  ctx: WorkerExecutionContextLike,
): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return jsonResponse({ error: "signing_key_unconfigured" }, 503, "no-store");
  }

  const payload = await readBoundedJsonStream(
    request.body,
    request.headers.get("Content-Length"),
    MAX_MIRROR_BODY_BYTES,
  );
  if (!payload) {
    return jsonResponse({ error: "invalid_json" }, 400, "no-store");
  }

  const rawUrl = typeof payload["url"] === "string" ? payload["url"] : null;
  const rawId = typeof payload["id"] === "string" ? payload["id"].trim() : null;
  const normalizedUrl = rawUrl !== null ? validateMirrorUrl(rawUrl) : null;

  if (rawUrl !== null && !normalizedUrl) {
    return jsonResponse({ error: "invalid_mirror_url" }, 400, "no-store");
  }
  if (!normalizedUrl && (!rawId || rawId.length > 128)) {
    return jsonResponse({ error: "missing_mirror_identifier" }, 400, "no-store");
  }

  const nowMs = getNowMs(env);
  const rateCheck = await consumeIpRateLimit(
    env.DB,
    request,
    env,
    "mirror_reg",
    nowMs,
    RATE_LIMIT_MAX_PER_HOUR,
    RATE_LIMIT_WINDOW_MS,
  );
  if (!rateCheck.allowed) {
    return jsonResponse(
      { error: "rate_limited", retry_after: rateCheck.retryAfterSecs },
      429,
      "no-store",
      { "Retry-After": String(rateCheck.retryAfterSecs) },
    );
  }
  ctx.waitUntil(pruneExpiredRateLimits(env.DB, nowMs));

  const existing = normalizedUrl
    ? await env.DB.prepare(
        `SELECT id, url, operator, region, note, pubkey_hex, manage_token_hash, status,
                last_verified_ms, created_at_ms, updated_at_ms
         FROM mirrors
         WHERE url = ?1`,
      )
        .bind(normalizedUrl)
        .first<MirrorDbRow>()
    : await env.DB.prepare(
        `SELECT id, url, operator, region, note, pubkey_hex, manage_token_hash, status,
                last_verified_ms, created_at_ms, updated_at_ms
         FROM mirrors
         WHERE id = ?1`,
      )
        .bind(rawId!)
        .first<MirrorDbRow>();

  if (!existing) {
    return jsonResponse({ error: "not_found" }, 404, "no-store");
  }

  const hubKey = await loadSigningKeyMaterial(
    env.HUB_SIGNING_KEY_PKCS8_B64,
    env.HUB_KEY_ID?.trim() || "dmrun-hub-1",
  );
  const probeResult = await probeMirrorPubkey(existing.url, hubKey.pubkeyHex, env);
  if (!probeResult.ok) {
    return jsonResponse(
      { error: "mirror_verification_failed", reason: probeResult.reason },
      422,
      "no-store",
    );
  }

  await env.DB.prepare(
    `UPDATE mirrors
     SET pubkey_hex = ?1,
         status = 'verified',
         last_verified_ms = ?2,
         updated_at_ms = ?2
     WHERE id = ?3`,
  )
    .bind(hubKey.pubkeyHex, nowMs, existing.id)
    .run();

  const mirror = rowToPublicMirror({
    id: existing.id,
    url: existing.url,
    operator: existing.operator,
    region: existing.region,
    note: existing.note,
    last_verified_ms: nowMs,
  });

  return jsonResponse({ ok: true, mirror }, 200, "no-store");
}

export async function handleDeleteMirror(
  request: Request,
  env: HubEnv,
  mirrorId: string,
): Promise<Response> {
  const bearerToken = extractBearerToken(request);
  if (!bearerToken) {
    return jsonResponse({ error: "unauthorized" }, 401, "no-store");
  }

  let isAdmin = false;
  if (env.HEARTBEAT_SECRET && env.HEARTBEAT_SECRET.length > 0) {
    isAdmin = await constantTimeEqualString(bearerToken, env.HEARTBEAT_SECRET);
  }

  const existing = await env.DB.prepare(
    "SELECT id, manage_token_hash FROM mirrors WHERE id = ?1",
  )
    .bind(mirrorId)
    .first<{ id: string; manage_token_hash: string }>();

  if (!existing) {
    return jsonResponse({ error: isAdmin ? "not_found" : "unauthorized" }, isAdmin ? 404 : 401, "no-store");
  }

  let authorized = isAdmin;
  if (!authorized) {
    const candidateHash = await sha256Hex(bearerToken);
    authorized = await constantTimeEqualString(
      candidateHash,
      existing.manage_token_hash.toLowerCase(),
    );
  }
  if (!authorized) {
    return jsonResponse({ error: "unauthorized" }, 401, "no-store");
  }

  await env.DB.prepare("DELETE FROM mirrors WHERE id = ?1").bind(mirrorId).run();
  return jsonResponse({ ok: true, deleted: mirrorId }, 200, "no-store");
}
