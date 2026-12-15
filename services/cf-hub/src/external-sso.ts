// Generic External Community SSO / OAuth2-OIDC & Signed Handoff -> DMRun Passport Issuance.
// 100% config-driven via `EXTERNAL_SSO_PROVIDERS_JSON` and `EXTERNAL_SSO_SECRETS_JSON` —
// zero hardcoded community brands or endpoints in upstream DMRun Hub.
//
// Endpoints:
//   POST /api/v1/auth/external/:provider/start
//   GET  /api/v1/auth/external/:provider/callback
//   GET  /api/v1/auth/external/poll?session_id=...
//   GET  /api/v1/auth/external/links
//   POST /api/v1/auth/external/:provider/unlink

import {
  authJson,
  authenticatePassportBearer,
  buildAuthUser,
  consumeAuthRateLimit,
  extractBearerToken,
  getIssuer,
  issueUserPassport,
  normalizeEmail,
  normalizeRegisteredKey,
  readBoundedAuthJson,
  readOptionalBoundedAuthJson,
  USER_SELECT_COLS,
  validateByondIdentity,
} from "./auth.ts";
import type { UserRow } from "./auth.ts";
import {
  base64UrlDecodeStrict,
  base64UrlEncode,
  bytesToHex,
  constantTimeEqualBytes,
  constantTimeEqualString,
  getNowMs,
  resolveClientIp,
  sha256Bytes,
  sha256Hex,
} from "./crypto.ts";
import type { HubEnv } from "./crypto.ts";

export type ExternalSsoProtocol = "oauth2" | "signed_handoff";
export type ExternalAuthMode = "login" | "link";
export type ExternalReturnMode = "poll" | "web_redirect" | "desktop_callback";

export interface ExternalSsoProviderConfig {
  id: string;
  label: string;
  label_en?: string;
  protocol: ExternalSsoProtocol;
  authorize_url: string;
  token_url?: string;
  userinfo_url?: string;
  callback_url?: string;
  client_id?: string;
  public_client?: boolean;
  scopes?: string[];
  icon_url?: string;
  subject_claim?: string;
  ckey_claim?: string;
  ckey_verified_claim?: string;
  display_key_claim?: string;
  email_claim?: string;
  email_verified_claim?: string;
  banned_claim?: string;
  trust_verified_ckey?: boolean;
}

export interface PublicExternalSsoProvider {
  id: string;
  label: string;
  label_en: string;
  protocol: ExternalSsoProtocol;
  icon_url?: string;
}

interface ExternalAuthSessionRow {
  session_id: string;
  provider_id: string;
  mode: ExternalAuthMode;
  user_id: string | null;
  code_verifier: string | null;
  return_mode: ExternalReturnMode;
  return_url: string | null;
  desktop_port: number | null;
  desktop_state: string | null;
  status: "pending" | "verified" | "consumed" | "error";
  verified_user_id: string | null;
  error: string | null;
  created_at_ms: number;
  expires_at_ms: number;
}

interface ExternalIdentityClaims {
  sub: string;
  displayKey: string | null;
  ckey: string | null;
  ckeyVerified: boolean;
  email: string | null;
  emailVerified: boolean;
  isBanned: boolean;
}

const PROVIDER_ID_RE = /^[a-z0-9][a-z0-9_-]{0,47}$/;
const SESSION_ID_HEX_RE = /^[0-9a-f]{32}$/i;
const DESKTOP_STATE_RE = /^[0-9a-fA-F_-]{16,128}$/;
const EXTERNAL_SESSION_TTL_MS = 10 * 60_000;
const EXTERNAL_RATE_WINDOW_MS = 600_000;
const EXTERNAL_START_MAX_PER_WINDOW = 30;
const HANDOFF_MAX_LIFETIME_SECS = 600;
const HANDOFF_CLOCK_SKEW_SECS = 60;
const MAX_UPSTREAM_BODY_BYTES = 64 * 1024;
const TEXT_ENCODER = new TextEncoder();
const TEXT_DECODER_STRICT = new TextDecoder("utf-8", { fatal: true });

function isAllowedEndpointUrl(raw: unknown, allowDevHttp: boolean): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 2048 || /[\s\x00-\x1f\x7f]/.test(trimmed)) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.username || parsed.password || parsed.hash) return null;
    if (parsed.protocol === "https:") return parsed.toString();
    if (
      allowDevHttp &&
      parsed.protocol === "http:" &&
      (parsed.hostname === "127.0.0.1" || parsed.hostname === "localhost" || parsed.hostname === "[::1]")
    ) {
      return parsed.toString();
    }
    return null;
  } catch {
    return null;
  }
}

function parseProviderSecrets(env: HubEnv): Record<string, string> {
  const raw = env.EXTERNAL_SSO_SECRETS_JSON?.trim();
  if (!raw) return {};
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof v === "string" && v.trim().length > 0) {
        out[k.trim().toLowerCase()] = v.trim();
      }
    }
    return out;
  } catch {
    return {};
  }
}

export function parseExternalSsoProviders(env: HubEnv): ExternalSsoProviderConfig[] {
  const raw = env.EXTERNAL_SSO_PROVIDERS_JSON?.trim();
  if (!raw) return [];
  const allowDevHttp = env.ALLOW_DEV_CODES === "1";
  const secrets = parseProviderSecrets(env);
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    console.warn(JSON.stringify({ message: "invalid_external_sso_providers_json" }));
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  const seen = new Set<string>();
  const out: ExternalSsoProviderConfig[] = [];

  for (const item of parsed) {
    if (!item || typeof item !== "object" || Array.isArray(item)) continue;
    const obj = item as Record<string, unknown>;
    const id = typeof obj["id"] === "string" ? obj["id"].trim().toLowerCase() : "";
    if (!PROVIDER_ID_RE.test(id) || seen.has(id)) continue;
    const label = typeof obj["label"] === "string" ? obj["label"].trim() : "";
    if (!label || label.length > 64) continue;
    const labelEnRaw = typeof obj["label_en"] === "string" ? obj["label_en"].trim() : "";
    const labelEn = labelEnRaw && labelEnRaw.length <= 64 ? labelEnRaw : undefined;
    const protocol: ExternalSsoProtocol =
      obj["protocol"] === "signed_handoff" ? "signed_handoff" : "oauth2";
    const authorizeUrl = isAllowedEndpointUrl(obj["authorize_url"], allowDevHttp);
    if (!authorizeUrl) continue;

    const secret = secrets[id] ?? "";
    const callbackUrl = isAllowedEndpointUrl(obj["callback_url"], allowDevHttp) ?? undefined;
    const iconUrl = isAllowedEndpointUrl(obj["icon_url"], allowDevHttp) ?? undefined;

    if (protocol === "oauth2") {
      const tokenUrl = isAllowedEndpointUrl(obj["token_url"], allowDevHttp);
      const userinfoUrl = isAllowedEndpointUrl(obj["userinfo_url"], allowDevHttp);
      const clientId = typeof obj["client_id"] === "string" ? obj["client_id"].trim() : "";
      const publicClient = obj["public_client"] === true;
      if (!tokenUrl || !userinfoUrl || !clientId) continue;
      if (!publicClient && !secret) continue;
      const scopes = Array.isArray(obj["scopes"])
        ? obj["scopes"]
            .filter((s): s is string => typeof s === "string" && s.trim().length > 0)
            .map((s) => s.trim())
        : ["openid", "profile", "email"];
      seen.add(id);
      out.push({
        id,
        label,
        ...(labelEn ? { label_en: labelEn } : {}),
        protocol,
        authorize_url: authorizeUrl,
        token_url: tokenUrl,
        userinfo_url: userinfoUrl,
        ...(callbackUrl ? { callback_url: callbackUrl } : {}),
        client_id: clientId,
        public_client: publicClient,
        scopes: scopes.length > 0 ? scopes : ["openid", "profile", "email"],
        ...(iconUrl ? { icon_url: iconUrl } : {}),
        ...extractClaimOverrides(obj),
      });
    } else {
      if (secret.length < 16) continue;
      seen.add(id);
      out.push({
        id,
        label,
        ...(labelEn ? { label_en: labelEn } : {}),
        protocol,
        authorize_url: authorizeUrl,
        ...(callbackUrl ? { callback_url: callbackUrl } : {}),
        ...(iconUrl ? { icon_url: iconUrl } : {}),
        ...extractClaimOverrides(obj),
      });
    }
  }
  return out;
}

function extractClaimOverrides(obj: Record<string, unknown>): Partial<ExternalSsoProviderConfig> {
  const str = (k: string): string | undefined => {
    const v = obj[k];
    return typeof v === "string" && v.trim().length > 0 && v.trim().length <= 64 ? v.trim() : undefined;
  };
  return {
    ...(str("subject_claim") ? { subject_claim: str("subject_claim") } : {}),
    ...(str("ckey_claim") ? { ckey_claim: str("ckey_claim") } : {}),
    ...(str("ckey_verified_claim") ? { ckey_verified_claim: str("ckey_verified_claim") } : {}),
    ...(str("display_key_claim") ? { display_key_claim: str("display_key_claim") } : {}),
    ...(str("email_claim") ? { email_claim: str("email_claim") } : {}),
    ...(str("email_verified_claim") ? { email_verified_claim: str("email_verified_claim") } : {}),
    ...(str("banned_claim") ? { banned_claim: str("banned_claim") } : {}),
    trust_verified_ckey: obj["trust_verified_ckey"] === true,
  };
}

export function listPublicExternalProviders(env: HubEnv): PublicExternalSsoProvider[] {
  return parseExternalSsoProviders(env).map((p) => ({
    id: p.id,
    label: p.label,
    label_en: p.label_en ?? p.label,
    protocol: p.protocol,
    ...(p.icon_url ? { icon_url: p.icon_url } : {}),
  }));
}

function findProvider(env: HubEnv, rawId: string): { provider: ExternalSsoProviderConfig; secret: string } | null {
  const norm = rawId.trim().toLowerCase();
  if (!PROVIDER_ID_RE.test(norm)) return null;
  const provider = parseExternalSsoProviders(env).find((p) => p.id === norm);
  if (!provider) return null;
  const secrets = parseProviderSecrets(env);
  return { provider, secret: secrets[norm] ?? "" };
}

function allowedWebReturnOrigins(request: Request, env: HubEnv): Set<string> {
  const origins = new Set<string>();
  const add = (raw?: string) => {
    const trimmed = raw?.trim();
    if (!trimmed) return;
    try {
      const u = new URL(trimmed);
      if (u.protocol === "http:" || u.protocol === "https:") {
        origins.add(u.origin.toLowerCase());
      }
    } catch {
      /* ignore */
    }
  };
  add(request.url);
  add(getIssuer(env));
  add(env.GLOBAL_DL_ORIGIN);
  add(env.CN_DL_ORIGIN);
  return origins;
}

function normalizeWebReturnUrl(raw: unknown, request: Request, env: HubEnv): string | null {
  if (typeof raw !== "string" || !raw.trim()) {
    const reqUrl = new URL(request.url);
    return `${reqUrl.origin}/`;
  }
  try {
    const parsed = new URL(raw.trim());
    if ((parsed.protocol !== "https:" && parsed.protocol !== "http:") || parsed.username || parsed.password) {
      return null;
    }
    const allowed = allowedWebReturnOrigins(request, env);
    if (!allowed.has(parsed.origin.toLowerCase())) {
      return null;
    }
    parsed.hash = "";
    return parsed.toString();
  } catch {
    return null;
  }
}

async function resolvePublicHubOrigin(request: Request, env: HubEnv): Promise<string> {
  const mirrorSecret = env.MIRROR_FORWARD_SECRET?.trim();
  if (mirrorSecret) {
    const provided = request.headers.get("X-DMRun-Mirror-Secret")?.trim();
    const fwdHost = request.headers.get("X-Forwarded-Host")?.split(",")[0]?.trim();
    const fwdProto = request.headers.get("X-Forwarded-Proto")?.split(",")[0]?.trim().toLowerCase();
    if (
      provided &&
      fwdHost &&
      (fwdProto === "https" || fwdProto === "http") &&
      (await constantTimeEqualString(provided, mirrorSecret))
    ) {
      try {
        const candidate = new URL(`${fwdProto}://${fwdHost}`);
        if (!candidate.username && !candidate.password) {
          return candidate.origin;
        }
      } catch {
        /* fall through */
      }
    }
  }
  try {
    return new URL(request.url).origin;
  } catch {
    return getIssuer(env).replace(/\/+$/, "");
  }
}

function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  const buf = new ArrayBuffer(bytes.byteLength);
  new Uint8Array(buf).set(bytes);
  return buf;
}

export async function signExternalHandoffToken(
  payload: Record<string, unknown>,
  secret: string,
): Promise<string> {
  const payloadB64 = base64UrlEncode(TEXT_ENCODER.encode(JSON.stringify(payload)));
  const signingInput = `dmr_ext1.${payloadB64}`;
  const key = await crypto.subtle.importKey(
    "raw",
    toArrayBuffer(TEXT_ENCODER.encode(secret)),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const sigBuf = await crypto.subtle.sign("HMAC", key, toArrayBuffer(TEXT_ENCODER.encode(signingInput)));
  return `${signingInput}.${base64UrlEncode(new Uint8Array(sigBuf))}`;
}

async function verifyExternalHandoffToken(
  rawToken: string,
  secret: string,
  expectedState: string,
  nowMs: number,
): Promise<{ ok: true; payload: Record<string, unknown> } | { ok: false; error: string }> {
  const trimmed = rawToken.trim();
  if (!trimmed || trimmed.length > 8192) {
    return { ok: false, error: "invalid_handoff_token" };
  }
  const parts = trimmed.split(".");
  let signingInput = "";
  let payloadB64 = "";
  let sigB64 = "";
  if (parts.length === 3 && parts[0] === "dmr_ext1") {
    signingInput = `${parts[0]}.${parts[1]}`;
    payloadB64 = parts[1]!;
    sigB64 = parts[2]!;
  } else if (parts.length === 2) {
    signingInput = parts[0]!;
    payloadB64 = parts[0]!;
    sigB64 = parts[1]!;
  } else {
    return { ok: false, error: "invalid_handoff_token" };
  }

  let payloadBytes: Uint8Array;
  let sigBytes: Uint8Array;
  try {
    payloadBytes = base64UrlDecodeStrict(payloadB64);
    sigBytes = base64UrlDecodeStrict(sigB64);
  } catch {
    return { ok: false, error: "invalid_handoff_token" };
  }
  if (sigBytes.byteLength !== 32) {
    return { ok: false, error: "invalid_handoff_token" };
  }

  const key = await crypto.subtle.importKey(
    "raw",
    toArrayBuffer(TEXT_ENCODER.encode(secret)),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const expectedBuf = await crypto.subtle.sign("HMAC", key, toArrayBuffer(TEXT_ENCODER.encode(signingInput)));
  const expectedSig = new Uint8Array(expectedBuf);
  if (!constantTimeEqualBytes(sigBytes, expectedSig)) {
    return { ok: false, error: "invalid_handoff_signature" };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(TEXT_DECODER_STRICT.decode(payloadBytes));
  } catch {
    return { ok: false, error: "invalid_handoff_token" };
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return { ok: false, error: "invalid_handoff_token" };
  }
  const payload = parsed as Record<string, unknown>;
  const nowSecs = Math.floor(nowMs / 1000);
  const exp = typeof payload["exp"] === "number" && Number.isFinite(payload["exp"]) ? payload["exp"] : 0;
  const iat = typeof payload["iat"] === "number" && Number.isFinite(payload["iat"]) ? payload["iat"] : 0;
  if (exp <= nowSecs || (iat > 0 && iat > nowSecs + HANDOFF_CLOCK_SKEW_SECS)) {
    return { ok: false, error: "handoff_expired" };
  }
  if (iat > 0 && exp - iat > HANDOFF_MAX_LIFETIME_SECS) {
    return { ok: false, error: "invalid_handoff_token" };
  }
  const tokenState = typeof payload["state"] === "string" ? payload["state"].trim() : "";
  if (!tokenState || !(await constantTimeEqualString(tokenState, expectedState))) {
    return { ok: false, error: "state_mismatch" };
  }
  return { ok: true, payload };
}

function readNestedField(obj: Record<string, unknown>, path: string): unknown {
  if (path in obj) return obj[path];
  if (obj["user"] && typeof obj["user"] === "object" && !Array.isArray(obj["user"])) {
    const nested = obj["user"] as Record<string, unknown>;
    if (path in nested) return nested[path];
  }
  return undefined;
}

function extractExternalClaims(
  raw: Record<string, unknown>,
  provider: ExternalSsoProviderConfig,
): ExternalIdentityClaims {
  const firstStr = (keys: string[]): string | null => {
    for (const k of keys) {
      if (!k) continue;
      const v = readNestedField(raw, k);
      if (typeof v === "string" && v.trim().length > 0) return v.trim();
      if (typeof v === "number" && Number.isFinite(v)) return String(v);
    }
    return null;
  };
  const firstBool = (keys: string[]): boolean => {
    for (const k of keys) {
      if (!k) continue;
      const v = readNestedField(raw, k);
      if (typeof v === "boolean") return v;
      if (v === 1 || v === "true") return true;
      if (v === 0 || v === "false") return false;
    }
    return false;
  };

  const sub = firstStr([provider.subject_claim ?? "", "sub", "id", "user_id"]) ?? "";
  const ckey = firstStr([provider.ckey_claim ?? "", "ckey", "ss13_ckey", "preferred_username"]);
  const ckeyVerified = firstBool([provider.ckey_verified_claim ?? "", "ckey_verified", "ss13_ckey_verified"]);
  const displayKey = firstStr([
    provider.display_key_claim ?? "",
    "display_key",
    "name",
    "username",
    "preferred_username",
    "ckey",
    "ss13_ckey",
  ]);
  const rawEmail = firstStr([provider.email_claim ?? "", "email"]);
  const email = rawEmail ? normalizeEmail(rawEmail) : null;
  const emailVerified = Boolean(email) && firstBool([provider.email_verified_claim ?? "", "email_verified"]);
  const isBanned = firstBool([provider.banned_claim ?? "", "is_banned", "banned"]);

  return { sub, displayKey, ckey, ckeyVerified, email, emailVerified, isBanned };
}

async function readBoundedResponseJson(response: Response): Promise<Record<string, unknown> | null> {
  const reader = response.body?.getReader();
  if (!reader) return null;
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (value) {
        total += value.byteLength;
        if (total > MAX_UPSTREAM_BODY_BYTES) {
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
    const parsed: unknown = JSON.parse(TEXT_DECODER_STRICT.decode(merged));
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Record<string, unknown>)
      : null;
  } catch {
    return null;
  }
}

async function fetchOAuth2Claims(
  env: HubEnv,
  provider: ExternalSsoProviderConfig,
  secret: string,
  code: string,
  codeVerifier: string,
  redirectUri: string,
): Promise<{ ok: true; raw: Record<string, unknown> } | { ok: false; error: string }> {
  const fetchFn = env.fetchExternalSso ?? fetch;
  const form = new URLSearchParams({
    grant_type: "authorization_code",
    code,
    redirect_uri: redirectUri,
    client_id: provider.client_id ?? "",
    code_verifier: codeVerifier,
  });
  if (secret) {
    form.set("client_secret", secret);
  }
  let tokenResp: Response;
  try {
    tokenResp = await fetchFn(provider.token_url!, {
      method: "POST",
      headers: {
        "Content-Type": "application/x-www-form-urlencoded",
        Accept: "application/json",
      },
      body: form.toString(),
      redirect: "error",
    });
  } catch {
    return { ok: false, error: "upstream_error" };
  }
  if (!tokenResp.ok) {
    await tokenResp.body?.cancel().catch(() => {});
    return { ok: false, error: "upstream_error" };
  }
  const tokenJson = await readBoundedResponseJson(tokenResp);
  const accessToken =
    typeof tokenJson?.["access_token"] === "string" ? tokenJson["access_token"].trim() : "";
  if (!accessToken) {
    return { ok: false, error: "upstream_error" };
  }

  let userResp: Response;
  try {
    userResp = await fetchFn(provider.userinfo_url!, {
      method: "GET",
      headers: {
        Authorization: `Bearer ${accessToken}`,
        Accept: "application/json",
      },
      redirect: "error",
    });
  } catch {
    return { ok: false, error: "upstream_error" };
  }
  if (!userResp.ok) {
    await userResp.body?.cancel().catch(() => {});
    return { ok: false, error: "upstream_error" };
  }
  const userJson = await readBoundedResponseJson(userResp);
  if (!userJson) {
    return { ok: false, error: "upstream_error" };
  }
  return { ok: true, raw: userJson };
}

async function allocateAvailableHandle(
  env: HubEnv,
  rawDisplay: string | null,
  rawCkey: string | null,
  providerId: string,
): Promise<{ key: string; ckey: string }> {
  const candidates = [rawDisplay, rawCkey, `${providerId}_user`];
  let baseKey = "Spaceman";
  let baseCkey = "spaceman";
  for (const cand of candidates) {
    const norm = normalizeRegisteredKey(cand);
    if (norm) {
      baseKey = norm.key;
      baseCkey = norm.ckey;
      break;
    }
  }
  const existing = await env.DB.prepare("SELECT id FROM users WHERE ckey = ?1")
    .bind(baseCkey)
    .first<{ id: string }>();
  if (!existing) {
    return { key: baseKey, ckey: baseCkey };
  }

  for (let attempt = 0; attempt < 8; attempt++) {
    const suffixBytes = new Uint8Array(2);
    crypto.getRandomValues(suffixBytes);
    const suffix = bytesToHex(suffixBytes);
    const trimmed = Array.from(baseKey).slice(0, 19).join("").trim() || "User";
    const candidateKey = `${trimmed}_${suffix}`;
    const norm = normalizeRegisteredKey(candidateKey);
    if (!norm) continue;
    const taken = await env.DB.prepare("SELECT id FROM users WHERE ckey = ?1")
      .bind(norm.ckey)
      .first<{ id: string }>();
    if (!taken) {
      return norm;
    }
  }
  const randBytes = new Uint8Array(6);
  crypto.getRandomValues(randBytes);
  const fallback = `u_${bytesToHex(randBytes)}`;
  return { key: fallback, ckey: fallback.replace(/_/g, "") };
}

async function finalizeExternalIdentity(
  env: HubEnv,
  provider: ExternalSsoProviderConfig,
  mode: ExternalAuthMode,
  currentUserId: string | null,
  claims: ExternalIdentityClaims,
  nowMs: number,
): Promise<{ ok: true; user: UserRow } | { ok: false; status: number; error: string }> {
  if (claims.isBanned) {
    return { ok: false, status: 403, error: "banned" };
  }
  const sub = claims.sub.trim();
  if (!sub || sub.length > 256) {
    return { ok: false, status: 400, error: "invalid_external_identity" };
  }

  // Only inherit verified BYOND ckey if the Hub administrator explicitly marked this IdP trusted
  // AND the IdP asserts `ckey_verified == true`.
  const trustedByond =
    provider.trust_verified_ckey && claims.ckeyVerified && claims.ckey
      ? (() => {
          const derived = claims.ckey.replace(/[^A-Za-z0-9]/g, "").toLowerCase();
          const dispCandidate =
            claims.displayKey &&
            claims.displayKey.replace(/[^A-Za-z0-9]/g, "").toLowerCase() === derived
              ? claims.displayKey
              : claims.ckey;
          return validateByondIdentity(dispCandidate, derived);
        })()
      : null;

  if (mode === "link") {
    if (!currentUserId) {
      return { ok: false, status: 401, error: "invalid_passport" };
    }
    const targetUser = await env.DB.prepare(`SELECT ${USER_SELECT_COLS} FROM users WHERE id = ?1`)
      .bind(currentUserId)
      .first<UserRow>();
    if (!targetUser) {
      return { ok: false, status: 401, error: "invalid_passport" };
    }

    const existingSub = await env.DB.prepare(
      "SELECT user_id FROM external_identities WHERE provider_id = ?1 AND external_sub = ?2",
    )
      .bind(provider.id, sub)
      .first<{ user_id: string }>();
    if (existingSub && existingSub.user_id !== currentUserId) {
      return { ok: false, status: 409, error: "external_account_taken" };
    }

    const existingForUser = await env.DB.prepare(
      "SELECT external_sub FROM external_identities WHERE user_id = ?1 AND provider_id = ?2",
    )
      .bind(currentUserId, provider.id)
      .first<{ external_sub: string }>();
    if (existingForUser && existingForUser.external_sub !== sub) {
      return { ok: false, status: 409, error: "external_already_linked" };
    }

    let updatedUser = targetUser;
    if (trustedByond) {
      if (targetUser.byond_ckey !== null && targetUser.byond_ckey !== trustedByond.byondCkey) {
        return { ok: false, status: 409, error: "byond_ckey_taken" };
      }
      if (targetUser.byond_ckey === null) {
        const owner = await env.DB.prepare(
          "SELECT id FROM users WHERE byond_ckey = ?1 AND id <> ?2",
        )
          .bind(trustedByond.byondCkey, currentUserId)
          .first<{ id: string }>();
        if (owner) {
          return { ok: false, status: 409, error: "byond_ckey_taken" };
        }
        await env.DB.prepare(
          `UPDATE users
           SET byond_ckey = ?1, byond_display_key = ?2, byond_verified_at_ms = ?3
           WHERE id = ?4 AND byond_ckey IS NULL`,
        )
          .bind(trustedByond.byondCkey, trustedByond.byondKey, nowMs, currentUserId)
          .run();
        updatedUser = {
          ...targetUser,
          byond_ckey: trustedByond.byondCkey,
          byond_display_key: trustedByond.byondKey,
          byond_verified_at_ms: nowMs,
        };
      }
    }

    if (!existingSub) {
      await env.DB.prepare(
        `INSERT INTO external_identities
           (provider_id, external_sub, user_id, external_ckey, external_email, created_at_ms, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)`,
      )
        .bind(provider.id, sub, currentUserId, claims.ckey, claims.email, nowMs)
        .run();
    } else {
      await env.DB.prepare(
        `UPDATE external_identities
         SET external_ckey = ?1, external_email = ?2, updated_at_ms = ?3
         WHERE provider_id = ?4 AND external_sub = ?5`,
      )
        .bind(claims.ckey, claims.email, nowMs, provider.id, sub)
        .run();
    }

    return { ok: true, user: updatedUser };
  }

  // mode === "login"
  const existingLink = await env.DB.prepare(
    "SELECT user_id FROM external_identities WHERE provider_id = ?1 AND external_sub = ?2",
  )
    .bind(provider.id, sub)
    .first<{ user_id: string }>();

  if (existingLink) {
    const existingUser = await env.DB.prepare(`SELECT ${USER_SELECT_COLS} FROM users WHERE id = ?1`)
      .bind(existingLink.user_id)
      .first<UserRow>();
    if (existingUser) {
      let nextUser = { ...existingUser, last_login_at_ms: nowMs };
      if (trustedByond && existingUser.byond_ckey === null) {
        const owner = await env.DB.prepare(
          "SELECT id FROM users WHERE byond_ckey = ?1 AND id <> ?2",
        )
          .bind(trustedByond.byondCkey, existingUser.id)
          .first<{ id: string }>();
        if (!owner) {
          await env.DB.prepare(
            `UPDATE users
             SET byond_ckey = ?1, byond_display_key = ?2, byond_verified_at_ms = ?3, last_login_at_ms = ?4
             WHERE id = ?5 AND byond_ckey IS NULL`,
          )
            .bind(trustedByond.byondCkey, trustedByond.byondKey, nowMs, nowMs, existingUser.id)
            .run();
          nextUser = {
            ...nextUser,
            byond_ckey: trustedByond.byondCkey,
            byond_display_key: trustedByond.byondKey,
            byond_verified_at_ms: nowMs,
          };
        } else {
          await env.DB.prepare("UPDATE users SET last_login_at_ms = ?1 WHERE id = ?2")
            .bind(nowMs, existingUser.id)
            .run();
        }
      } else {
        await env.DB.prepare("UPDATE users SET last_login_at_ms = ?1 WHERE id = ?2")
          .bind(nowMs, existingUser.id)
          .run();
      }
      await env.DB.prepare(
        `UPDATE external_identities
         SET external_ckey = ?1, external_email = ?2, updated_at_ms = ?3
         WHERE provider_id = ?4 AND external_sub = ?5`,
      )
        .bind(claims.ckey, claims.email, nowMs, provider.id, sub)
        .run();
      return { ok: true, user: nextUser };
    }
    // Orphan link pointing to a deleted user: remove and recreate below.
    await env.DB.prepare(
      "DELETE FROM external_identities WHERE provider_id = ?1 AND external_sub = ?2",
    )
      .bind(provider.id, sub)
      .run();
  }

  // Try matching an existing Hub user by trusted verified BYOND ckey or verified email.
  let matchedUser: UserRow | null = null;
  if (trustedByond) {
    const byByond = await env.DB.prepare(`SELECT ${USER_SELECT_COLS} FROM users WHERE byond_ckey = ?1`)
      .bind(trustedByond.byondCkey)
      .first<UserRow>();
    if (byByond) {
      const otherSub = await env.DB.prepare(
        "SELECT external_sub FROM external_identities WHERE user_id = ?1 AND provider_id = ?2",
      )
        .bind(byByond.id, provider.id)
        .first<{ external_sub: string }>();
      if (otherSub && otherSub.external_sub !== sub) {
        return { ok: false, status: 409, error: "byond_ckey_taken" };
      }
      matchedUser = byByond;
    }
  }
  if (!matchedUser && claims.email && claims.emailVerified) {
    const byEmail = await env.DB.prepare(
      `SELECT ${USER_SELECT_COLS} FROM users WHERE email = ?1 AND email_verified = 1`,
    )
      .bind(claims.email)
      .first<UserRow>();
    if (byEmail) {
      const otherSub = await env.DB.prepare(
        "SELECT external_sub FROM external_identities WHERE user_id = ?1 AND provider_id = ?2",
      )
        .bind(byEmail.id, provider.id)
        .first<{ external_sub: string }>();
      const byondConflict =
        trustedByond && byEmail.byond_ckey !== null && byEmail.byond_ckey !== trustedByond.byondCkey;
      if (!otherSub && !byondConflict) {
        matchedUser = byEmail;
      }
    }
  }

  if (matchedUser) {
    let nextUser = { ...matchedUser, last_login_at_ms: nowMs };
    if (trustedByond && matchedUser.byond_ckey === null) {
      await env.DB.prepare(
        `UPDATE users
         SET byond_ckey = ?1, byond_display_key = ?2, byond_verified_at_ms = ?3, last_login_at_ms = ?4
         WHERE id = ?5 AND byond_ckey IS NULL`,
      )
        .bind(trustedByond.byondCkey, trustedByond.byondKey, nowMs, nowMs, matchedUser.id)
        .run();
      nextUser = {
        ...nextUser,
        byond_ckey: trustedByond.byondCkey,
        byond_display_key: trustedByond.byondKey,
        byond_verified_at_ms: nowMs,
      };
    } else {
      await env.DB.prepare("UPDATE users SET last_login_at_ms = ?1 WHERE id = ?2")
        .bind(nowMs, matchedUser.id)
        .run();
    }
    await env.DB.prepare(
      `INSERT INTO external_identities
         (provider_id, external_sub, user_id, external_ckey, external_email, created_at_ms, updated_at_ms)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)`,
    )
      .bind(provider.id, sub, matchedUser.id, claims.ckey, claims.email, nowMs)
      .run();
    return { ok: true, user: nextUser };
  }

  // Create a brand new DMRun Hub user backed by this external identity.
  const newUserId = crypto.randomUUID();
  let createdRow: UserRow;
  if (trustedByond) {
    await env.DB.prepare(
      `INSERT INTO users
         (id, email, ckey, display_key, password_hash, email_verified, byond_ckey, byond_display_key, byond_verified_at_ms, created_at_ms, last_login_at_ms)
       VALUES (?1, NULL, NULL, ?2, NULL, 0, ?3, ?2, ?4, ?4, ?4)`,
    )
      .bind(newUserId, trustedByond.byondKey, trustedByond.byondCkey, nowMs)
      .run();
    createdRow = {
      id: newUserId,
      email: null,
      ckey: null,
      display_key: trustedByond.byondKey,
      password_hash: null,
      email_verified: 0,
      byond_ckey: trustedByond.byondCkey,
      byond_display_key: trustedByond.byondKey,
      byond_verified_at_ms: nowMs,
      created_at_ms: nowMs,
      last_login_at_ms: nowMs,
    };
  } else {
    const handle = await allocateAvailableHandle(env, claims.displayKey, claims.ckey, provider.id);
    await env.DB.prepare(
      `INSERT INTO users
         (id, email, ckey, display_key, password_hash, email_verified, byond_ckey, byond_display_key, byond_verified_at_ms, created_at_ms, last_login_at_ms)
       VALUES (?1, NULL, ?2, ?3, NULL, 0, NULL, NULL, NULL, ?4, ?4)`,
    )
      .bind(newUserId, handle.ckey, handle.key, nowMs)
      .run();
    createdRow = {
      id: newUserId,
      email: null,
      ckey: handle.ckey,
      display_key: handle.key,
      password_hash: null,
      email_verified: 0,
      byond_ckey: null,
      byond_display_key: null,
      byond_verified_at_ms: null,
      created_at_ms: nowMs,
      last_login_at_ms: nowMs,
    };
  }

  await env.DB.prepare(
    `INSERT INTO external_identities
       (provider_id, external_sub, user_id, external_ckey, external_email, created_at_ms, updated_at_ms)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)`,
  )
    .bind(provider.id, sub, newUserId, claims.ckey, claims.email, nowMs)
    .run();

  return { ok: true, user: createdRow };
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function renderCallbackHtml(title: string, bodyZh: string, bodyEn: string, status = 200): Response {
  const html = `<!doctype html>
<html lang="zh-Hans">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>${escapeHtml(title)} · DMRun</title>
<style>
  :root { color-scheme: dark; }
  body { margin: 0; font: 15px/1.6 system-ui, -apple-system, sans-serif; background: #0e0c16; color: #ece7ff; display: grid; place-items: center; min-height: 100vh; padding: 24px; }
  main { max-width: 520px; width: 100%; background: #1b1728; border: 1px solid #2f2942; border-radius: 14px; padding: 26px; }
  h1 { margin: 0 0 10px; font-size: 20px; color: ${status >= 400 ? "#f87171" : "#34d399"}; }
  p { margin: 0 0 8px; color: #c7bedf; }
</style>
</head>
<body>
<main>
  <h1>${escapeHtml(title)}</h1>
  <p>${escapeHtml(bodyZh)}</p>
  <p>${escapeHtml(bodyEn)}</p>
</main>
</body>
</html>`;
  return new Response(html, {
    status,
    headers: {
      "Content-Type": "text/html; charset=utf-8",
      "Cache-Control": "no-store",
      "Referrer-Policy": "no-referrer",
    },
  });
}

function redirectResponse(location: string): Response {
  return new Response(null, {
    status: 302,
    headers: {
      Location: location,
      "Cache-Control": "no-store",
      "Referrer-Policy": "no-referrer",
    },
  });
}

export async function handleExternalStart(
  request: Request,
  env: HubEnv,
  providerId: string,
): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return authJson({ error: "signing_key_unconfigured" }, 503);
  }
  const found = findProvider(env, providerId);
  if (!found) {
    return authJson({ error: "external_provider_not_found" }, 404);
  }
  const { provider } = found;

  const body = await readOptionalBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const rawMode = body["mode"];
  const mode: ExternalAuthMode = rawMode === "link" ? "link" : rawMode === undefined || rawMode === "login" ? "login" : (() => {
    return "" as ExternalAuthMode;
  })();
  if (!mode) {
    return authJson({ error: "invalid_mode" }, 400);
  }

  const nowMs = getNowMs(env);
  let userId: string | null = null;
  if (mode === "link") {
    const auth = await authenticatePassportBearer(request, env, nowMs);
    if (!auth.ok) return auth.response;
    const exists = await env.DB.prepare("SELECT id FROM users WHERE id = ?1")
      .bind(auth.claims.sub)
      .first<{ id: string }>();
    if (!exists) {
      return authJson({ error: "invalid_passport" }, 401);
    }
    userId = exists.id;
  }

  const rawReturnMode = typeof body["return_mode"] === "string" ? body["return_mode"].trim() : "poll";
  let returnMode: ExternalReturnMode = "poll";
  let returnUrl: string | null = null;
  let desktopPort: number | null = null;
  let desktopState: string | null = null;

  if (rawReturnMode === "web_redirect") {
    returnMode = "web_redirect";
    returnUrl = normalizeWebReturnUrl(body["return_url"], request, env);
    if (!returnUrl) {
      return authJson({ error: "invalid_return_url" }, 400);
    }
  } else if (rawReturnMode === "desktop_callback") {
    returnMode = "desktop_callback";
    const portNum = Number(body["desktop_port"]);
    const rawState = typeof body["desktop_state"] === "string" ? body["desktop_state"].trim() : "";
    if (!Number.isInteger(portNum) || portNum < 1024 || portNum > 65535 || !DESKTOP_STATE_RE.test(rawState)) {
      return authJson({ error: "invalid_desktop_callback" }, 400);
    }
    desktopPort = portNum;
    desktopState = rawState;
  } else if (rawReturnMode !== "poll") {
    return authJson({ error: "invalid_return_mode" }, 400);
  }

  const clientIp = await resolveClientIp(request, env);
  const ipHash = await sha256Hex(`ext-sso-start:${clientIp}`);
  const limit = await consumeAuthRateLimit(
    env,
    "external_sso_start",
    ipHash,
    nowMs,
    EXTERNAL_START_MAX_PER_WINDOW,
    EXTERNAL_RATE_WINDOW_MS,
  );
  if (!limit.allowed) {
    return authJson(
      { error: "rate_limited", retry_after: limit.retryAfterSecs },
      429,
      { "Retry-After": String(limit.retryAfterSecs) },
    );
  }

  const sessionBytes = new Uint8Array(16);
  crypto.getRandomValues(sessionBytes);
  const sessionId = bytesToHex(sessionBytes);
  const expiresAtMs = nowMs + EXTERNAL_SESSION_TTL_MS;

  let codeVerifier: string | null = null;
  let codeChallenge: string | null = null;
  if (provider.protocol === "oauth2") {
    const verifierBytes = new Uint8Array(32);
    crypto.getRandomValues(verifierBytes);
    codeVerifier = base64UrlEncode(verifierBytes);
    codeChallenge = base64UrlEncode(await sha256Bytes(codeVerifier));
  }

  await env.DB.prepare("DELETE FROM external_auth_sessions WHERE expires_at_ms <= ?1")
    .bind(nowMs)
    .run();

  await env.DB.prepare(
    `INSERT INTO external_auth_sessions
       (session_id, provider_id, mode, user_id, code_verifier, return_mode, return_url, desktop_port, desktop_state, status, verified_user_id, error, created_at_ms, expires_at_ms)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending', NULL, NULL, ?10, ?11)`,
  )
    .bind(
      sessionId,
      provider.id,
      mode,
      userId,
      codeVerifier,
      returnMode,
      returnUrl,
      desktopPort,
      desktopState,
      nowMs,
      expiresAtMs,
    )
    .run();

  const publicOrigin = await resolvePublicHubOrigin(request, env);
  const callbackUri =
    provider.callback_url ?? `${publicOrigin}/api/v1/auth/external/${encodeURIComponent(provider.id)}/callback`;

  const authUrl = new URL(provider.authorize_url);
  authUrl.searchParams.set("state", sessionId);
  authUrl.searchParams.set("redirect_uri", callbackUri);
  if (provider.protocol === "oauth2") {
    authUrl.searchParams.set("response_type", "code");
    authUrl.searchParams.set("client_id", provider.client_id ?? "");
    authUrl.searchParams.set("scope", (provider.scopes ?? ["openid", "profile", "email"]).join(" "));
    if (codeChallenge) {
      authUrl.searchParams.set("code_challenge", codeChallenge);
      authUrl.searchParams.set("code_challenge_method", "S256");
    }
  }

  return authJson(
    {
      ok: true,
      session_id: sessionId,
      provider_id: provider.id,
      protocol: provider.protocol,
      mode,
      authorize_url: authUrl.toString(),
      expires_in: Math.floor(EXTERNAL_SESSION_TTL_MS / 1000),
    },
    200,
  );
}

async function finishCallbackError(
  env: HubEnv,
  session: ExternalAuthSessionRow | null,
  errorCode: string,
): Promise<Response> {
  if (session) {
    await env.DB.prepare(
      "UPDATE external_auth_sessions SET status = 'error', error = ?1 WHERE session_id = ?2",
    )
      .bind(errorCode, session.session_id)
      .run();
    if (session.return_mode === "web_redirect" && session.return_url) {
      return redirectResponse(
        `${session.return_url}#dmrun_auth_error=${encodeURIComponent(errorCode)}`,
      );
    }
  }
  return renderCallbackHtml(
    "认证失败 / Sign-In Failed",
    `社区账号登录未能完成（错误码：${errorCode}），请返回 DMRun 重试。`,
    `Community account sign-in could not complete (${errorCode}). Please return to DMRun and try again.`,
    400,
  );
}

export async function handleExternalCallback(
  request: Request,
  env: HubEnv,
  providerId: string,
): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return renderCallbackHtml(
      "服务暂不可用 / Service Unavailable",
      "DMRun Hub 尚未配置签名密钥。",
      "DMRun Hub signing key is not configured.",
      503,
    );
  }
  const found = findProvider(env, providerId);
  if (!found) {
    return finishCallbackError(env, null, "external_provider_not_found");
  }
  const { provider, secret } = found;
  const url = new URL(request.url);
  const rawState = url.searchParams.get("state")?.trim() ?? "";
  if (!SESSION_ID_HEX_RE.test(rawState)) {
    return finishCallbackError(env, null, "invalid_session");
  }
  const sessionId = rawState.toLowerCase();
  const nowMs = getNowMs(env);

  const session = await env.DB.prepare(
    `SELECT session_id, provider_id, mode, user_id, code_verifier, return_mode, return_url, desktop_port, desktop_state, status, verified_user_id, error, created_at_ms, expires_at_ms
     FROM external_auth_sessions
     WHERE session_id = ?1`,
  )
    .bind(sessionId)
    .first<ExternalAuthSessionRow>();

  if (!session || session.provider_id !== provider.id || session.status !== "pending" || session.expires_at_ms <= nowMs) {
    return finishCallbackError(env, null, "sso_expired");
  }

  const upstreamError = url.searchParams.get("error")?.trim();
  if (upstreamError) {
    const safeErr = /^[a-z0-9_-]{1,64}$/i.test(upstreamError) ? upstreamError.toLowerCase() : "upstream_error";
    return finishCallbackError(env, session, safeErr);
  }

  // Atomically claim the pending session so a callback replay cannot execute twice.
  const claimRes = await env.DB.prepare(
    `UPDATE external_auth_sessions
     SET status = 'consumed'
     WHERE session_id = ?1 AND status = 'pending' AND expires_at_ms > ?2`,
  )
    .bind(sessionId, nowMs)
    .run();
  if ((claimRes.meta?.changes ?? 0) !== 1) {
    return finishCallbackError(env, null, "sso_expired");
  }

  let rawClaims: Record<string, unknown>;
  if (provider.protocol === "oauth2") {
    const code = url.searchParams.get("code")?.trim() ?? "";
    if (!code || !session.code_verifier) {
      return finishCallbackError(env, session, "missing_code");
    }
    const publicOrigin = await resolvePublicHubOrigin(request, env);
    const callbackUri =
      provider.callback_url ?? `${publicOrigin}/api/v1/auth/external/${encodeURIComponent(provider.id)}/callback`;
    const fetched = await fetchOAuth2Claims(
      env,
      provider,
      secret,
      code,
      session.code_verifier,
      callbackUri,
    );
    if (!fetched.ok) {
      return finishCallbackError(env, session, fetched.error);
    }
    rawClaims = fetched.raw;
  } else {
    const handoffToken = url.searchParams.get("token")?.trim() ?? "";
    if (!handoffToken) {
      return finishCallbackError(env, session, "missing_token");
    }
    const verified = await verifyExternalHandoffToken(handoffToken, secret, sessionId, nowMs);
    if (!verified.ok) {
      return finishCallbackError(env, session, verified.error);
    }
    rawClaims = verified.payload;
  }

  const claims = extractExternalClaims(rawClaims, provider);
  const finalized = await finalizeExternalIdentity(
    env,
    provider,
    session.mode,
    session.user_id,
    claims,
    nowMs,
  );
  if (!finalized.ok) {
    return finishCallbackError(env, session, finalized.error);
  }

  const user = buildAuthUser(finalized.user);
  const { passport } = await issueUserPassport(env, user, nowMs);
  const publicOrigin = await resolvePublicHubOrigin(request, env);

  if (session.return_mode === "web_redirect" && session.return_url) {
    const frag = new URLSearchParams({
      dmrun_passport: passport,
      dmrun_hub: publicOrigin,
      dmrun_ext_provider: provider.id,
    });
    return redirectResponse(`${session.return_url}#${frag.toString()}`);
  }

  // Record verified_user_id so desktop fallback polling can also retrieve the passport cleanly if
  // localhost loopback redirect is blocked by the user's browser.
  await env.DB.prepare(
    `UPDATE external_auth_sessions
     SET status = 'verified', verified_user_id = ?1, error = NULL
     WHERE session_id = ?2`,
  )
    .bind(user.id, sessionId)
    .run();

  if (session.return_mode === "desktop_callback" && session.desktop_port && session.desktop_state) {
    const cb = new URL(`http://127.0.0.1:${session.desktop_port}/sso-callback`);
    cb.searchParams.set("state", session.desktop_state);
    cb.searchParams.set("token", passport);
    cb.searchParams.set("passport", passport);
    cb.searchParams.set("kind", "hub_passport");
    cb.searchParams.set("provider", provider.id);
    cb.searchParams.set("key", user.key);
    cb.searchParams.set("ckey", user.ckey);
    return redirectResponse(cb.toString());
  }

  return renderCallbackHtml(
    "登录成功 / Sign-In Complete",
    `欢迎 ${user.key}！已为您签发 DMRun 全局通行证，请返回 DMRun 启动器，您可以安全关闭此标签页。`,
    `Welcome ${user.key}! Your global DMRun Passport is ready — return to DMRun Launcher and close this tab.`,
    200,
  );
}

export async function handleExternalPoll(request: Request, env: HubEnv): Promise<Response> {
  const url = new URL(request.url);
  const rawSessionId = url.searchParams.get("session_id")?.trim() ?? "";
  if (!SESSION_ID_HEX_RE.test(rawSessionId)) {
    return authJson({ error: "invalid_session" }, 400);
  }
  const sessionId = rawSessionId.toLowerCase();
  const nowMs = getNowMs(env);

  const row = await env.DB.prepare(
    `SELECT session_id, provider_id, mode, user_id, code_verifier, return_mode, return_url, desktop_port, desktop_state, status, verified_user_id, error, created_at_ms, expires_at_ms
     FROM external_auth_sessions
     WHERE session_id = ?1`,
  )
    .bind(sessionId)
    .first<ExternalAuthSessionRow>();

  if (!row || row.expires_at_ms <= nowMs || row.status === "consumed") {
    return authJson({ status: "expired" }, 200);
  }
  if (row.status === "pending") {
    return authJson({ status: "pending" }, 200);
  }
  if (row.status === "error") {
    return authJson({ status: "error", error: row.error || "external_auth_failed" }, 200);
  }

  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return authJson({ error: "signing_key_unconfigured" }, 503);
  }
  if (!row.verified_user_id) {
    return authJson({ status: "error", error: "external_auth_failed" }, 200);
  }

  const consumeRes = await env.DB.prepare(
    `UPDATE external_auth_sessions
     SET status = 'consumed'
     WHERE session_id = ?1 AND status = 'verified'`,
  )
    .bind(sessionId)
    .run();
  if ((consumeRes.meta?.changes ?? 0) !== 1) {
    return authJson({ status: "expired" }, 200);
  }

  const userRow = await env.DB.prepare(`SELECT ${USER_SELECT_COLS} FROM users WHERE id = ?1`)
    .bind(row.verified_user_id)
    .first<UserRow>();
  if (!userRow) {
    return authJson({ status: "error", error: "invalid_passport" }, 200);
  }

  const user = buildAuthUser(userRow);
  const { passport, claims } = await issueUserPassport(env, user, nowMs);

  return authJson(
    {
      status: "verified",
      ok: true,
      provider_id: row.provider_id,
      passport,
      claims,
      user,
    },
    200,
  );
}

export async function handleExternalLinks(request: Request, env: HubEnv): Promise<Response> {
  const nowMs = getNowMs(env);
  const auth = await authenticatePassportBearer(request, env, nowMs);
  if (!auth.ok) return auth.response;

  const rows = await env.DB.prepare(
    `SELECT provider_id, external_sub, external_ckey, external_email, created_at_ms, updated_at_ms
     FROM external_identities
     WHERE user_id = ?1
     ORDER BY created_at_ms ASC`,
  )
    .bind(auth.claims.sub)
    .all<{
      provider_id: string;
      external_sub: string;
      external_ckey: string | null;
      external_email: string | null;
      created_at_ms: number;
      updated_at_ms: number;
    }>();

  return authJson({ ok: true, links: rows.results }, 200);
}

export async function handleExternalUnlink(
  request: Request,
  env: HubEnv,
  providerId: string,
): Promise<Response> {
  const found = findProvider(env, providerId);
  if (!found || !found.secret) {
    return authJson({ error: "external_provider_not_found" }, 404);
  }
  const providedSecret = extractBearerToken(request);
  if (!providedSecret || !(await constantTimeEqualString(providedSecret, found.secret))) {
    return authJson({ error: "unauthorized" }, 401);
  }
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }
  const subject = typeof body["subject"] === "string" && body["subject"].trim() ? body["subject"].trim() : null;
  const rawCkey = typeof body["ckey"] === "string" && body["ckey"].trim() ? body["ckey"].trim() : null;
  const ckey = rawCkey ? rawCkey.replace(/[^A-Za-z0-9]/g, "").toLowerCase() : null;
  if (!subject && !ckey) {
    return authJson({ error: "invalid_input" }, 400);
  }

  const matched = await env.DB.prepare(
    `SELECT e.user_id, e.external_sub
     FROM external_identities e
     LEFT JOIN users u ON u.id = e.user_id
     WHERE e.provider_id = ?1
       AND ((?2 IS NOT NULL AND e.external_sub = ?2)
            OR (?3 IS NOT NULL AND (LOWER(COALESCE(e.external_ckey, '')) = ?3 OR u.byond_ckey = ?3)))`,
  )
    .bind(found.provider.id, subject, ckey)
    .all<{ user_id: string; external_sub: string }>();

  let unlinked = 0;
  let clearedByond = 0;
  for (const row of matched.results) {
    const del = await env.DB.prepare(
      "DELETE FROM external_identities WHERE provider_id = ?1 AND external_sub = ?2",
    )
      .bind(found.provider.id, row.external_sub)
      .run();
    unlinked += del.meta?.changes ?? 0;

    if (found.provider.trust_verified_ckey) {
      // Only clear byond_ckey if this user was created strictly from this trusted external IdP
      // without email/password and with no remaining external identities.
      const remaining = await env.DB.prepare(
        "SELECT COUNT(*) AS cnt FROM external_identities WHERE user_id = ?1",
      )
        .bind(row.user_id)
        .first<{ cnt: number }>();
      if ((remaining?.cnt ?? 0) === 0) {
        const res = await env.DB.prepare(
          `DELETE FROM users
           WHERE id = ?1 AND email IS NULL AND password_hash IS NULL AND ckey IS NULL`,
        )
          .bind(row.user_id)
          .run();
        clearedByond += res.meta?.changes ?? 0;
      }
    }
  }

  return authJson({ ok: true, unlinked, cleared_orphan_users: clearedByond }, 200);
}
