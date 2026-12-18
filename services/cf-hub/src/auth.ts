// Serverless Auth & Offline Ed25519 Passport Issuance (D1 + Resend + PBKDF2-SHA256 + BYOND One-Click Login).
// Endpoints:
//   GET  /api/v1/auth/config
//   POST /api/v1/auth/send-code
//   POST /api/v1/auth/email-otp
//   POST /api/v1/auth/complete-profile
//   POST /api/v1/auth/set-password
//   POST /api/v1/auth/register
//   POST /api/v1/auth/login
//   POST /api/v1/auth/verify
//   POST /api/v1/auth/reset-password
//   POST /api/v1/auth/byond/start
//   POST /api/v1/auth/byond/complete
//   GET  /api/v1/auth/byond/poll
//   POST /api/v1/auth/byond/redeem
//   POST /api/v1/auth/byond/bind-dmrun

import { consumeWindow, readBoundedJson } from "./bounded.ts";
import {
  bytesToHex,
  constantTimeEqualString,
  DUMMY_PASSWORD_HASH,
  generateSixDigitCode,
  getNowMs,
  hashPassword,
  hashVerificationCode,
  loadSigningKeyMaterial,
  normalizeClientIp,
  parsePositiveInt,
  resolveClientIp,
  sha256Hex,
  signPassport,
  signSetupToken,
  verifyPassport,
  verifyPassword,
  verifySetupToken,
  verifyVerificationCode,
} from "./crypto.ts";
export { normalizeClientIp };
import type { HubEnv, PassportClaims } from "./crypto.ts";
import { listPublicExternalProviders } from "./external-sso.ts";

type EmailCodePurpose = "register" | "reset" | "bind";
type EmailCodeTemplate = EmailCodePurpose | "otp";
type ByondAuthMode = "login" | "link";

interface EmailCodeRow {
  email: string;
  purpose: string;
  code_hash: string;
  sent_at_ms: number;
  expires_at_ms: number;
  attempts: number;
  used: number;
}

export interface UserRow {
  id: string;
  email: string | null;
  ckey: string | null;
  display_key: string;
  password_hash: string | null;
  email_verified: number;
  byond_ckey: string | null;
  byond_display_key: string | null;
  byond_verified_at_ms: number | null;
  created_at_ms: number;
  last_login_at_ms: number | null;
}

interface ByondAuthSessionRow {
  session_id: string;
  mode: ByondAuthMode;
  user_id: string | null;
  client_ip_hash: string;
  status: "pending" | "verified" | "consumed" | "error";
  byond_ckey: string | null;
  byond_display_key: string | null;
  error: string | null;
  created_at_ms: number;
  expires_at_ms: number;
}

interface ByondAuthTicketRow {
  code_hash: string;
  byond_ckey: string;
  byond_display_key: string;
  used: number;
  created_at_ms: number;
  expires_at_ms: number;
}

export interface AuthUserSummary {
  id: string;
  key: string;
  ckey: string;
  email: string | null;
  email_verified: boolean;
  namespace: "dmrun";
  has_dmrun_account: boolean;
  has_password: boolean;
  byond_verified: boolean;
  byond_ckey?: string;
  byond_display_key?: string;
}

export const USER_SELECT_COLS =
  "id, email, ckey, display_key, password_hash, email_verified, byond_ckey, byond_display_key, byond_verified_at_ms, created_at_ms, last_login_at_ms";

const CODE_COOLDOWN_MS = 60_000;
const CODE_TTL_MS = 15 * 60_000;
const MAX_CODE_ATTEMPTS = 5;
const DEFAULT_PASSPORT_TTL_SECS = 7 * 24 * 3600;
const SETUP_TOKEN_TTL_SECS = 30 * 60;
const MAX_AUTH_BODY_BYTES = 8 * 1024;
const BYOND_SESSION_TTL_MS = 300_000;
const BYOND_AUTO_MATCH_WINDOW_MS = 120_000;
const BYOND_TICKET_TTL_MS = 600_000;
const BYOND_RATE_WINDOW_MS = 600_000;
const BYOND_START_MAX_PER_WINDOW = 30;
const BYOND_REDEEM_MAX_PER_WINDOW = 20;
const LOGIN_RATE_WINDOW_MS = 600_000;
const LOGIN_IP_MAX_PER_WINDOW = 20;
const LOGIN_EMAIL_MAX_PER_WINDOW = 10;
const SEND_CODE_IP_WINDOW_MS = 3_600_000;
const SEND_CODE_IP_MAX_PER_WINDOW = 10;

const SIX_DIGIT_RE = /^[0-9]{6}$/;
const EMAIL_LOCAL_RE = /^[a-zA-Z0-9.!#$%&'*+/=?^_`{|}~-]+$/;
const DNS_LABEL_RE = /^[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$/;
const KEY_ALLOWED_RE = /^[\p{L}\p{N} _-]+$/u;
const CKEY_KEEP_RE = /[\p{L}\p{N}]/gu;
const SESSION_ID_HEX_RE = /^[0-9a-f]{32}$/i;
const ASCII_PRINTABLE_RE = /^[\x20-\x7e]+$/;
const BYOND_TICKET_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const BYOND_TICKET_RAW_RE = /^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{8}$/;

export function authJson(
  body: unknown,
  status: number,
  extraHeaders?: Record<string, string>,
): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "no-store",
      "Access-Control-Allow-Origin": "*",
      ...extraHeaders,
    },
  });
}

export function extractBearerToken(request: Request): string | null {
  const header = request.headers.get("Authorization");
  if (!header) return null;
  const match = /^Bearer\s+(.+)$/i.exec(header.trim());
  const token = match?.[1]?.trim();
  return token && token.length > 0 ? token : null;
}

export function readBoundedAuthJson(request: Request) {
  return readBoundedJson(request, MAX_AUTH_BODY_BYTES);
}

export function readOptionalBoundedAuthJson(request: Request) {
  return readBoundedJson(request, MAX_AUTH_BODY_BYTES, true);
}

export function normalizeEmail(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (trimmed.length === 0 || trimmed.length > 254) return null;
  const atIndex = trimmed.indexOf("@");
  if (atIndex <= 0 || atIndex !== trimmed.lastIndexOf("@")) return null;
  const local = trimmed.slice(0, atIndex);
  const domain = trimmed.slice(atIndex + 1);
  if (
    local.length > 64 ||
    local.startsWith(".") ||
    local.endsWith(".") ||
    local.includes("..") ||
    !EMAIL_LOCAL_RE.test(local) ||
    !domain.includes(".")
  ) {
    return null;
  }
  const labels = domain.split(".");
  if (!labels.every((label) => DNS_LABEL_RE.test(label))) {
    return null;
  }
  return trimmed.toLowerCase();
}

export function normalizeRegisteredKey(raw: unknown): { key: string; ckey: string } | null {
  if (typeof raw !== "string") return null;
  const key = raw.trim();
  const codePoints = Array.from(key);
  if (codePoints.length === 0 || codePoints.length > 24 || !KEY_ALLOWED_RE.test(key)) {
    return null;
  }
  const matched = key.match(CKEY_KEEP_RE);
  const ckey = matched ? matched.join("").toLowerCase() : "";
  if (ckey.length === 0 || ckey.startsWith("guest")) {
    return null;
  }
  return { key, ckey };
}

export function validateNewPassword(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const codePoints = Array.from(raw);
  if (codePoints.length < 8 || raw.length > 1024) {
    return null;
  }
  return raw;
}

async function hashByondIp(normIp: string): Promise<string> {
  return sha256Hex(`byond-ip:${normIp}`);
}

export function validateByondIdentity(
  rawKey: unknown,
  rawCkey: unknown,
): { byondKey: string; byondCkey: string } | null {
  if (typeof rawKey !== "string" || typeof rawCkey !== "string") {
    return null;
  }
  const byondKey = rawKey.trim();
  if (
    byondKey.length === 0 ||
    byondKey.length > 32 ||
    byondKey.includes("@") ||
    !ASCII_PRINTABLE_RE.test(byondKey)
  ) {
    return null;
  }
  const derivedCkey = byondKey.replace(/[^A-Za-z0-9]/g, "").toLowerCase();
  if (derivedCkey.length === 0 || derivedCkey.startsWith("guest")) {
    return null;
  }
  if (rawCkey.trim().toLowerCase() !== derivedCkey) {
    return null;
  }
  return { byondKey, byondCkey: derivedCkey };
}

function generateByondFallbackTicket(): { raw8: string; formatted: string } {
  // Alphabet length is exactly 32 (power of 2), so `byte & 31` is unbiased.
  const bytes = new Uint8Array(8);
  crypto.getRandomValues(bytes);
  let raw8 = "";
  for (let i = 0; i < 8; i++) {
    raw8 += BYOND_TICKET_ALPHABET[bytes[i]! & 31]!;
  }
  return {
    raw8,
    formatted: `${raw8.slice(0, 4)}-${raw8.slice(4, 8)}`,
  };
}

function normalizeByondTicketCode(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const cleaned = raw.replace(/[\s-]+/g, "").toUpperCase();
  return BYOND_TICKET_RAW_RE.test(cleaned) ? cleaned : null;
}

export function getIssuer(env: HubEnv): string {
  return env.HUB_ISSUER?.trim() || "https://dmrun.org";
}

function getKeyId(env: HubEnv): string {
  return env.HUB_KEY_ID?.trim() || "dmrun-hub-1";
}

export function buildAuthUser(row: UserRow): AuthUserSummary {
  const hasDmrunAccount = Boolean(row.email && (row.email_verified || row.password_hash));
  const hasPassword = Boolean(row.password_hash);
  const byondCkey = row.byond_ckey?.trim() || undefined;
  const byondDisplayKey = row.byond_display_key?.trim() || undefined;
  const byondVerified = Boolean(byondCkey);
  const ckey = row.ckey ?? byondCkey ?? "";
  if (!ckey) {
    throw new Error("User record has neither ckey nor byond_ckey");
  }
  const key = row.ckey ? row.display_key : (byondDisplayKey ?? row.display_key);
  return {
    id: row.id,
    key,
    ckey,
    email: row.email ?? null,
    email_verified: Boolean(row.email_verified),
    namespace: "dmrun",
    has_dmrun_account: hasDmrunAccount,
    has_password: hasPassword,
    byond_verified: byondVerified,
    ...(byondCkey ? { byond_ckey: byondCkey } : {}),
    ...(byondDisplayKey ? { byond_display_key: byondDisplayKey } : {}),
  };
}

export async function issueUserPassport(
  env: HubEnv,
  user: AuthUserSummary,
  nowMs: number,
): Promise<{ passport: string; claims: PassportClaims }> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    throw new Error("HUB_SIGNING_KEY_PKCS8_B64 secret is not configured");
  }
  const signingKey = await loadSigningKeyMaterial(env.HUB_SIGNING_KEY_PKCS8_B64, getKeyId(env));
  const ttlSecs = parsePositiveInt(env.PASSPORT_TTL_SECS, DEFAULT_PASSPORT_TTL_SECS);
  const iat = Math.floor(nowMs / 1000);
  const claims: PassportClaims = {
    iss: getIssuer(env),
    sub: user.id,
    key: user.key,
    ckey: user.ckey,
    email: user.email,
    email_verified: user.email_verified,
    iat,
    exp: iat + ttlSecs,
    namespace: "dmrun",
    ...(user.byond_ckey ? { byond_ckey: user.byond_ckey } : {}),
    ...(user.byond_display_key ? { byond_display_key: user.byond_display_key } : {}),
    byond_verified: user.byond_verified,
    has_dmrun_account: user.has_dmrun_account,
    has_password: user.has_password,
  };
  const passport = await signPassport(claims, signingKey.privateKey);
  return { passport, claims };
}

async function issueUserSetupToken(
  env: HubEnv,
  userId: string,
  email: string,
  nowMs: number,
): Promise<{ setupToken: string; expiresIn: number }> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    throw new Error("HUB_SIGNING_KEY_PKCS8_B64 secret is not configured");
  }
  const signingKey = await loadSigningKeyMaterial(env.HUB_SIGNING_KEY_PKCS8_B64, getKeyId(env));
  const iat = Math.floor(nowMs / 1000);
  const setupToken = await signSetupToken(
    {
      iss: getIssuer(env),
      sub: userId,
      email,
      purpose: "complete_profile",
      iat,
      exp: iat + SETUP_TOKEN_TTL_SECS,
    },
    signingKey.privateKey,
  );
  return { setupToken, expiresIn: SETUP_TOKEN_TTL_SECS };
}

export async function authenticatePassportBearer(
  request: Request,
  env: HubEnv,
  nowMs: number,
): Promise<{ ok: true; claims: PassportClaims } | { ok: false; response: Response }> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return { ok: false, response: authJson({ error: "signing_key_unconfigured" }, 503) };
  }
  const token = extractBearerToken(request);
  if (!token) {
    return { ok: false, response: authJson({ error: "invalid_passport" }, 401) };
  }
  const keyMaterial = await loadSigningKeyMaterial(env.HUB_SIGNING_KEY_PKCS8_B64, getKeyId(env));
  const result = await verifyPassport(token, keyMaterial.publicKey, {
    nowSecs: Math.floor(nowMs / 1000),
    expectedIssuer: getIssuer(env),
  });
  if (!result.valid) {
    return { ok: false, response: authJson({ error: "invalid_passport" }, 401) };
  }
  return { ok: true, claims: result.claims };
}

export async function consumeAuthRateLimit(
  env: HubEnv,
  bucket: string,
  ipHash: string,
  nowMs: number,
  maxPerWindow: number,
  windowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const key = `${bucket}:${ipHash}`;
  return consumeWindow(env.DB, key, nowMs, maxPerWindow, windowMs);
}

async function dispatchVerificationEmail(
  env: HubEnv,
  email: string,
  template: EmailCodeTemplate,
  code: string,
): Promise<{ delivered: boolean; devCode?: string }> {
  const apiKey = env.RESEND_API_KEY?.trim();
  if (apiKey) {
    const from = env.MAIL_FROM?.trim() || "DMRun Hub <noreply@hub.dmrun.org>";
    let subject: string;
    let text: string;
    if (template === "otp") {
      subject = "DMRun 登录验证码 · Sign-In Verification Code";
      text = `您的 DMRun 登录验证码是：${code}\nYour DMRun sign-in verification code is: ${code}\n该验证码 15 分钟内有效 / This code expires in 15 minutes.`;
    } else if (template === "register") {
      subject = "DMRun 邮箱注册验证码 · Registration Verification Code";
      text = `您的 DMRun Hub 注册验证码是：${code}\nYour DMRun Hub registration verification code is: ${code}\n该验证码 15 分钟内有效 / This code expires in 15 minutes.`;
    } else if (template === "bind") {
      subject = "DMRun 绑定账号验证码 · Account Binding Verification Code";
      text = `您的 DMRun Hub 账号绑定验证码是：${code}\nYour DMRun Hub account binding verification code is: ${code}\n该验证码 15 分钟内有效 / This code expires in 15 minutes.`;
    } else {
      subject = "DMRun 密码重置验证码 · Password Reset Code";
      text = `您的 DMRun Hub 密码重置验证码是：${code}\nYour DMRun Hub password reset code is: ${code}\n该验证码 15 分钟内有效 / This code expires in 15 minutes.`;
    }
    const response = await fetch("https://api.resend.com/emails", {
      method: "POST",
      headers: {
        Authorization: `Bearer ${apiKey}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({
        from,
        to: [email],
        subject,
        text,
      }),
    });
    await response.body?.cancel().catch(() => {});
    if (!response.ok) {
      console.error(
        JSON.stringify({
          message: "resend_dispatch_failed",
          status: response.status,
          purpose: template,
          from,
        }),
      );
      return { delivered: false };
    }
    return { delivered: true };
  }

  if (env.ALLOW_DEV_CODES === "1") {
    console.log(
      JSON.stringify({
        message: "dev_verification_code",
        email,
        purpose: template,
        code,
      }),
    );
    return { delivered: true, devCode: code };
  }

  return { delivered: false };
}

async function verifyAndConsumeCode(
  env: HubEnv,
  email: string,
  purpose: EmailCodePurpose,
  rawCode: unknown,
  nowMs: number,
): Promise<{ ok: true; codeHash: string; purpose: EmailCodePurpose } | { ok: false; error: string }> {
  if (typeof rawCode !== "string" || !SIX_DIGIT_RE.test(rawCode)) {
    return { ok: false, error: "invalid_code" };
  }
  // Atomically claim one verification attempt before comparing hashes so concurrent
  // request bursts cannot bypass MAX_CODE_ATTEMPTS.
  const attemptRes = await env.DB.prepare(
    `UPDATE email_codes
     SET attempts = attempts + 1
     WHERE email = ?1 AND purpose = ?2 AND used = 0 AND expires_at_ms > ?3 AND attempts < ?4`,
  )
    .bind(email, purpose, nowMs, MAX_CODE_ATTEMPTS)
    .run();

  if ((attemptRes.meta?.changes ?? 0) !== 1) {
    return { ok: false, error: "invalid_code" };
  }

  const row = await env.DB.prepare(
    `SELECT email, purpose, code_hash, sent_at_ms, expires_at_ms, attempts, used
     FROM email_codes
     WHERE email = ?1 AND purpose = ?2`,
  )
    .bind(email, purpose)
    .first<EmailCodeRow>();

  if (!row || row.used !== 0 || row.expires_at_ms <= nowMs) {
    return { ok: false, error: "invalid_code" };
  }

  const matches = await verifyVerificationCode(rawCode, row.code_hash);
  if (!matches) {
    return { ok: false, error: "invalid_code" };
  }

  return { ok: true, codeHash: row.code_hash, purpose };
}

async function finalizeByondIdentity(
  env: HubEnv,
  mode: ByondAuthMode,
  userId: string | null,
  byondCkey: string,
  byondDisplayKey: string,
  nowMs: number,
): Promise<{ ok: true; user: UserRow } | { ok: false; status: number; error: string }> {
  if (mode === "login") {
    const existing = await env.DB.prepare(
      `SELECT ${USER_SELECT_COLS} FROM users WHERE byond_ckey = ?1`,
    )
      .bind(byondCkey)
      .first<UserRow>();

    if (existing) {
      await env.DB.prepare(
        `UPDATE users
         SET byond_display_key = ?1,
             display_key = CASE WHEN ckey IS NULL THEN ?1 ELSE display_key END,
             last_login_at_ms = ?2
         WHERE id = ?3`,
      )
        .bind(byondDisplayKey, nowMs, existing.id)
        .run();

      return {
        ok: true,
        user: {
          ...existing,
          byond_display_key: byondDisplayKey,
          display_key: existing.ckey === null ? byondDisplayKey : existing.display_key,
          last_login_at_ms: nowMs,
        },
      };
    }

    const newUserId = crypto.randomUUID();
    try {
      await env.DB.prepare(
        `INSERT INTO users
           (id, email, ckey, display_key, password_hash, email_verified, byond_ckey, byond_display_key, byond_verified_at_ms, created_at_ms, last_login_at_ms)
         VALUES (?1, NULL, NULL, ?2, NULL, 0, ?3, ?2, ?4, ?4, ?4)`,
      )
        .bind(newUserId, byondDisplayKey, byondCkey, nowMs)
        .run();
      return {
        ok: true,
        user: {
          id: newUserId,
          email: null,
          ckey: null,
          display_key: byondDisplayKey,
          password_hash: null,
          email_verified: 0,
          byond_ckey: byondCkey,
          byond_display_key: byondDisplayKey,
          byond_verified_at_ms: nowMs,
          created_at_ms: nowMs,
          last_login_at_ms: nowMs,
        },
      };
    } catch (error) {
      // Handle concurrent first-time login race on the same byond_ckey.
      const raced = await env.DB.prepare(
        `SELECT ${USER_SELECT_COLS} FROM users WHERE byond_ckey = ?1`,
      )
        .bind(byondCkey)
        .first<UserRow>();
      if (raced) {
        return { ok: true, user: raced };
      }
      throw error;
    }
  }

  // mode === "link"
  if (!userId) {
    return { ok: false, status: 401, error: "invalid_passport" };
  }
  const targetUser = await env.DB.prepare(`SELECT ${USER_SELECT_COLS} FROM users WHERE id = ?1`)
    .bind(userId)
    .first<UserRow>();
  if (!targetUser) {
    return { ok: false, status: 401, error: "invalid_passport" };
  }
  if (targetUser.byond_ckey !== null) {
    return { ok: false, status: 409, error: "byond_already_linked" };
  }

  const owner = await env.DB.prepare("SELECT id FROM users WHERE byond_ckey = ?1 AND id <> ?2")
    .bind(byondCkey, userId)
    .first<{ id: string }>();
  if (owner) {
    return { ok: false, status: 409, error: "byond_ckey_taken" };
  }

  try {
    const updateRes = await env.DB.prepare(
      `UPDATE users
       SET byond_ckey = ?1, byond_display_key = ?2, byond_verified_at_ms = ?3
       WHERE id = ?4 AND byond_ckey IS NULL`,
    )
      .bind(byondCkey, byondDisplayKey, nowMs, userId)
      .run();

    if ((updateRes.meta?.changes ?? 0) !== 1) {
      return { ok: false, status: 409, error: "byond_already_linked" };
    }
  } catch (error) {
    const msg = error instanceof Error ? error.message.toLowerCase() : String(error).toLowerCase();
    if (msg.includes("byond_ckey") || msg.includes("unique")) {
      return { ok: false, status: 409, error: "byond_ckey_taken" };
    }
    throw error;
  }

  return {
    ok: true,
    user: {
      ...targetUser,
      byond_ckey: byondCkey,
      byond_display_key: byondDisplayKey,
      byond_verified_at_ms: nowMs,
    },
  };
}

function isChinaMirrorRequest(request: Request | undefined, env?: HubEnv): boolean {
  if (!request) return false;
  const mirror = (request.headers.get("X-DMRun-Mirror") ?? "").trim().toLowerCase();
  if (mirror === "cn") return true;
  const cnOriginHost = (() => {
    try {
      const raw = env?.CN_DL_ORIGIN?.trim();
      return raw ? new URL(raw).hostname.toLowerCase() : "";
    } catch {
      return "";
    }
  })();
  if (cnOriginHost) {
    if (new URL(request.url).hostname === cnOriginHost) return true;
    for (const h of ["Origin", "Referer"]) {
      const value = request.headers.get(h);
      if (!value) continue;
      try {
        if (new URL(value).hostname === cnOriginHost) return true;
      } catch { /* Ignore malformed routing hints. */ }
    }
  }
  const cf = (request as Request & { cf?: { country?: string } }).cf;
  if (cf?.country?.toUpperCase() === "CN") return true;
  return false;
}

function resolveByondAuthUrl(request: Request | undefined, env: HubEnv): string {
  const cnUrl = env.BYOND_AUTH_URL_CN?.trim() || "";
  const globalUrl = env.BYOND_AUTH_URL?.trim() || "";
  if (cnUrl && isChinaMirrorRequest(request, env)) {
    return cnUrl;
  }
  return globalUrl || cnUrl;
}

export function handleAuthConfig(env: HubEnv, request?: Request): Response {
  const byondUrl = resolveByondAuthUrl(request, env);
  const byondUrlCn = env.BYOND_AUTH_URL_CN?.trim() || "";
  const byondOneClickEnabled = Boolean(byondUrl && env.BYOND_VERIFIER_SECRET?.trim());
  const mailEnabled = Boolean(env.RESEND_API_KEY?.trim() || env.ALLOW_DEV_CODES === "1");
  const externalProviders = listPublicExternalProviders(env);
  return authJson(
    {
      issuer: getIssuer(env),
      ckey_namespace_suffix: "@dmrun",
      byond_one_click_enabled: byondOneClickEnabled,
      byond_url: byondUrl || null,
      ...(byondUrlCn ? { byond_url_cn: byondUrlCn } : {}),
      mail_enabled: mailEnabled,
      external_providers: externalProviders,
    },
    200,
  );
}

export async function handleSendCode(request: Request, env: HubEnv): Promise<Response> {
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }
  const email = normalizeEmail(body["email"]);
  if (!email) {
    return authJson({ error: "invalid_email" }, 400);
  }
  const rawPurpose = body["purpose"];
  let dbPurpose: EmailCodePurpose;
  let mailTemplate: EmailCodeTemplate;
  if (rawPurpose === "otp" || rawPurpose === "login" || rawPurpose === undefined) {
    // Store under DB CHECK-allowed 'register' slot so zero D1 schema migration is needed.
    dbPurpose = "register";
    mailTemplate = "otp";
  } else if (rawPurpose === "register" || rawPurpose === "reset" || rawPurpose === "bind") {
    dbPurpose = rawPurpose;
    mailTemplate = rawPurpose;
  } else {
    return authJson({ error: "invalid_purpose" }, 400);
  }

  const nowMs = getNowMs(env);
  const existing = await env.DB.prepare(
    "SELECT sent_at_ms FROM email_codes WHERE email = ?1 AND purpose = ?2",
  )
    .bind(email, dbPurpose)
    .first<{ sent_at_ms: number }>();

  if (existing && nowMs - existing.sent_at_ms < CODE_COOLDOWN_MS) {
    const retryAfter = Math.max(1, Math.ceil((CODE_COOLDOWN_MS - (nowMs - existing.sent_at_ms)) / 1000));
    return authJson(
      { error: "rate_limited", retry_after: retryAfter },
      429,
      { "Retry-After": String(retryAfter) },
    );
  }

  const clientIp = await resolveClientIp(request, env);
  const ipHash = await sha256Hex(`send-code-ip:${clientIp}`);
  const ipLimit = await consumeAuthRateLimit(
    env,
    "send_code_ip",
    ipHash,
    nowMs,
    SEND_CODE_IP_MAX_PER_WINDOW,
    SEND_CODE_IP_WINDOW_MS,
  );
  if (!ipLimit.allowed) {
    return authJson(
      { error: "rate_limited", retry_after: ipLimit.retryAfterSecs },
      429,
      { "Retry-After": String(ipLimit.retryAfterSecs) },
    );
  }

  const code = generateSixDigitCode();
  const codeHash = await hashVerificationCode(code);
  const expiresAtMs = nowMs + CODE_TTL_MS;

  await env.DB.prepare(
    `INSERT OR REPLACE INTO email_codes
       (email, purpose, code_hash, sent_at_ms, expires_at_ms, attempts, used)
     VALUES (?1, ?2, ?3, ?4, ?5, 0, 0)`,
  )
    .bind(email, dbPurpose, codeHash, nowMs, expiresAtMs)
    .run();

  const mail = await dispatchVerificationEmail(env, email, mailTemplate, code);
  if (!mail.delivered) {
    await env.DB.prepare(
      "DELETE FROM email_codes WHERE email = ?1 AND purpose = ?2 AND code_hash = ?3",
    )
      .bind(email, dbPurpose, codeHash)
      .run();
    return authJson({ error: "mail_unavailable" }, 503);
  }

  return authJson(
    {
      ok: true,
      expires_in: Math.floor(CODE_TTL_MS / 1000),
      cooldown: Math.floor(CODE_COOLDOWN_MS / 1000),
      ...(mail.devCode ? { dev_code: mail.devCode } : {}),
    },
    200,
  );
}

export async function handleEmailOtp(request: Request, env: HubEnv): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return authJson({ error: "signing_key_unconfigured" }, 503);
  }
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const email = normalizeEmail(body["email"]);
  if (!email) {
    return authJson({ error: "invalid_email" }, 400);
  }

  const nowMs = getNowMs(env);
  const clientIp = await resolveClientIp(request, env);
  const ipHash = await sha256Hex(`login-ip:${clientIp}`);
  const ipLimit = await consumeAuthRateLimit(
    env,
    "login_ip",
    ipHash,
    nowMs,
    LOGIN_IP_MAX_PER_WINDOW,
    LOGIN_RATE_WINDOW_MS,
  );
  if (!ipLimit.allowed) {
    return authJson(
      { error: "rate_limited", retry_after: ipLimit.retryAfterSecs },
      429,
      { "Retry-After": String(ipLimit.retryAfterSecs) },
    );
  }
  const emailHash = await sha256Hex(`login-email:${email}`);
  const emailLimit = await consumeAuthRateLimit(
    env,
    "login_email",
    emailHash,
    nowMs,
    LOGIN_EMAIL_MAX_PER_WINDOW,
    LOGIN_RATE_WINDOW_MS,
  );
  if (!emailLimit.allowed) {
    return authJson(
      { error: "rate_limited", retry_after: emailLimit.retryAfterSecs },
      429,
      { "Retry-After": String(emailLimit.retryAfterSecs) },
    );
  }

  const codeCheck = await verifyAndConsumeCode(env, email, "register", body["code"], nowMs);
  if (!codeCheck.ok) {
    return authJson({ error: codeCheck.error }, 400);
  }

  const consumeRes = await env.DB.prepare(
    `UPDATE email_codes
     SET used = 1
     WHERE email = ?1 AND purpose = 'register' AND code_hash = ?2 AND used = 0 AND expires_at_ms > ?3`,
  )
    .bind(email, codeCheck.codeHash, nowMs)
    .run();
  if ((consumeRes.meta?.changes ?? 0) !== 1) {
    return authJson({ error: "invalid_code" }, 400);
  }

  let userRow = await env.DB.prepare(
    `SELECT ${USER_SELECT_COLS} FROM users WHERE email = ?1`,
  )
    .bind(email)
    .first<UserRow>();

  if (!userRow) {
    const newUserId = crypto.randomUUID();
    try {
      await env.DB.prepare(
        `INSERT INTO users
           (id, email, ckey, display_key, password_hash, email_verified, created_at_ms, last_login_at_ms)
         VALUES (?1, ?2, NULL, '', NULL, 1, ?3, ?3)`,
      )
        .bind(newUserId, email, nowMs)
        .run();
      userRow = {
        id: newUserId,
        email,
        ckey: null,
        display_key: "",
        password_hash: null,
        email_verified: 1,
        byond_ckey: null,
        byond_display_key: null,
        byond_verified_at_ms: null,
        created_at_ms: nowMs,
        last_login_at_ms: nowMs,
      };
    } catch (error) {
      const raced = await env.DB.prepare(
        `SELECT ${USER_SELECT_COLS} FROM users WHERE email = ?1`,
      )
        .bind(email)
        .first<UserRow>();
      if (!raced) {
        throw error;
      }
      userRow = raced;
    }
  } else {
    await env.DB.prepare(
      "UPDATE users SET email_verified = 1, last_login_at_ms = ?1 WHERE id = ?2",
    )
      .bind(nowMs, userRow.id)
      .run();
    userRow = { ...userRow, email_verified: 1, last_login_at_ms: nowMs };
  }

  if (!userRow.ckey && !userRow.byond_ckey) {
    const { setupToken, expiresIn } = await issueUserSetupToken(env, userRow.id, email, nowMs);
    return authJson(
      {
        ok: true,
        needs_username: true,
        setup_token: setupToken,
        email,
        has_password: Boolean(userRow.password_hash),
        expires_in: expiresIn,
      },
      200,
    );
  }

  const user = buildAuthUser(userRow);
  const { passport, claims } = await issueUserPassport(env, user, nowMs);
  return authJson({ ok: true, needs_username: false, passport, claims, user }, 200);
}

export async function handleCompleteProfile(request: Request, env: HubEnv): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return authJson({ error: "signing_key_unconfigured" }, 503);
  }
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const rawSetupToken =
    typeof body["setup_token"] === "string" && body["setup_token"].trim().length > 0
      ? body["setup_token"].trim()
      : extractBearerToken(request) ?? "";
  if (!rawSetupToken) {
    return authJson({ error: "invalid_setup_token" }, 401);
  }

  const nowMs = getNowMs(env);
  const keyMaterial = await loadSigningKeyMaterial(env.HUB_SIGNING_KEY_PKCS8_B64, getKeyId(env));
  const verified = await verifySetupToken(rawSetupToken, keyMaterial.publicKey, {
    nowSecs: Math.floor(nowMs / 1000),
    expectedIssuer: getIssuer(env),
  });
  if (!verified.valid) {
    return authJson({ error: "invalid_setup_token" }, 401);
  }

  const keyInfo = normalizeRegisteredKey(body["key"]);
  if (!keyInfo) {
    return authJson({ error: "invalid_key" }, 400);
  }

  const rawPassword = body["password"];
  let passwordHash: string | null = null;
  if (rawPassword !== undefined && rawPassword !== null && rawPassword !== "") {
    const validatedPassword = validateNewPassword(rawPassword);
    if (!validatedPassword) {
      return authJson({ error: "weak_password" }, 400);
    }
    passwordHash = await hashPassword(validatedPassword);
  }

  const userRow = await env.DB.prepare(
    `SELECT ${USER_SELECT_COLS} FROM users WHERE id = ?1`,
  )
    .bind(verified.claims.sub)
    .first<UserRow>();
  if (!userRow) {
    return authJson({ error: "invalid_setup_token" }, 401);
  }

  if (userRow.ckey !== null) {
    if (userRow.ckey !== keyInfo.ckey) {
      return authJson({ error: "profile_already_completed" }, 409);
    }
    const nextPasswordHash = userRow.password_hash ?? passwordHash;
    if (passwordHash && !userRow.password_hash) {
      await env.DB.prepare("UPDATE users SET password_hash = ?1, last_login_at_ms = ?2 WHERE id = ?3")
        .bind(passwordHash, nowMs, userRow.id)
        .run();
    }
    const user = buildAuthUser({
      ...userRow,
      password_hash: nextPasswordHash,
      email_verified: 1,
      last_login_at_ms: nowMs,
    });
    const { passport, claims } = await issueUserPassport(env, user, nowMs);
    return authJson({ ok: true, passport, claims, user }, 200);
  }

  const existingByCkey = await env.DB.prepare("SELECT id FROM users WHERE ckey = ?1 AND id <> ?2")
    .bind(keyInfo.ckey, userRow.id)
    .first<{ id: string }>();
  if (existingByCkey) {
    return authJson({ error: "ckey_taken" }, 409);
  }

  try {
    const updateRes = await env.DB.prepare(
      `UPDATE users
       SET ckey = ?1,
           display_key = ?2,
           password_hash = COALESCE(?3, password_hash),
           email_verified = 1,
           last_login_at_ms = ?4
       WHERE id = ?5 AND ckey IS NULL`,
    )
      .bind(keyInfo.ckey, keyInfo.key, passwordHash, nowMs, userRow.id)
      .run();
    if ((updateRes.meta?.changes ?? 0) !== 1) {
      return authJson({ error: "profile_already_completed" }, 409);
    }
  } catch (error) {
    const msg = error instanceof Error ? error.message.toLowerCase() : String(error).toLowerCase();
    if (msg.includes("ckey") || msg.includes("unique")) {
      return authJson({ error: "ckey_taken" }, 409);
    }
    throw error;
  }

  const user = buildAuthUser({
    ...userRow,
    ckey: keyInfo.ckey,
    display_key: keyInfo.key,
    password_hash: passwordHash ?? userRow.password_hash,
    email_verified: 1,
    last_login_at_ms: nowMs,
  });
  const { passport, claims } = await issueUserPassport(env, user, nowMs);
  return authJson({ ok: true, passport, claims, user }, 200);
}

export async function handleSetPassword(request: Request, env: HubEnv): Promise<Response> {
  const nowMs = getNowMs(env);
  const auth = await authenticatePassportBearer(request, env, nowMs);
  if (!auth.ok) {
    return auth.response;
  }
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }
  const rawPassword = body["password"] !== undefined ? body["password"] : body["new_password"];
  const newPassword = validateNewPassword(rawPassword);
  if (!newPassword) {
    return authJson({ error: "weak_password" }, 400);
  }

  const userRow = await env.DB.prepare(
    `SELECT ${USER_SELECT_COLS} FROM users WHERE id = ?1`,
  )
    .bind(auth.claims.sub)
    .first<UserRow>();
  if (!userRow) {
    return authJson({ error: "invalid_passport" }, 401);
  }
  if (!userRow.email || !userRow.email_verified) {
    return authJson({ error: "email_required" }, 400);
  }

  const passwordHash = await hashPassword(newPassword);
  await env.DB.prepare("UPDATE users SET password_hash = ?1 WHERE id = ?2")
    .bind(passwordHash, userRow.id)
    .run();

  const user = buildAuthUser({ ...userRow, password_hash: passwordHash });
  const { passport, claims } = await issueUserPassport(env, user, nowMs);
  return authJson({ ok: true, passport, claims, user }, 200);
}

export async function handleRegister(request: Request, env: HubEnv): Promise<Response> {
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const email = normalizeEmail(body["email"]);
  if (!email) {
    return authJson({ error: "invalid_email" }, 400);
  }
  const keyInfo = normalizeRegisteredKey(body["key"]);
  if (!keyInfo) {
    return authJson({ error: "invalid_key" }, 400);
  }
  const password = validateNewPassword(body["password"]);
  if (!password) {
    return authJson({ error: "weak_password" }, 400);
  }

  const nowMs = getNowMs(env);
  const codeCheck = await verifyAndConsumeCode(env, email, "register", body["code"], nowMs);
  if (!codeCheck.ok) {
    return authJson({ error: codeCheck.error }, 400);
  }

  const existingByCkey = await env.DB.prepare("SELECT id FROM users WHERE ckey = ?1")
    .bind(keyInfo.ckey)
    .first<{ id: string }>();
  if (existingByCkey) {
    return authJson({ error: "ckey_taken" }, 409);
  }

  const existingByEmail = await env.DB.prepare(
    `SELECT ${USER_SELECT_COLS} FROM users WHERE email = ?1`,
  )
    .bind(email)
    .first<UserRow>();
  const canCompleteDraft = Boolean(
    existingByEmail &&
      existingByEmail.ckey === null &&
      existingByEmail.byond_ckey === null &&
      existingByEmail.password_hash === null,
  );
  if (existingByEmail && !canCompleteDraft) {
    return authJson({ error: "email_taken" }, 409);
  }

  const passwordHash = await hashPassword(password);
  const userId = existingByEmail?.id ?? crypto.randomUUID();

  const consumeRes = await env.DB.prepare(
    `UPDATE email_codes
     SET used = 1
     WHERE email = ?1 AND purpose = 'register' AND code_hash = ?2 AND used = 0 AND expires_at_ms > ?3`,
  )
    .bind(email, codeCheck.codeHash, nowMs)
    .run();

  if (consumeRes.meta?.changes === 0) {
    return authJson({ error: "invalid_code" }, 400);
  }

  try {
    if (canCompleteDraft) {
      await env.DB.prepare(
        `UPDATE users
         SET ckey = ?1, display_key = ?2, password_hash = ?3, email_verified = 1, last_login_at_ms = ?4
         WHERE id = ?5 AND ckey IS NULL`,
      )
        .bind(keyInfo.ckey, keyInfo.key, passwordHash, nowMs, userId)
        .run();
    } else {
      await env.DB.prepare(
        `INSERT INTO users
           (id, email, ckey, display_key, password_hash, email_verified, created_at_ms, last_login_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?6)`,
      )
        .bind(userId, email, keyInfo.ckey, keyInfo.key, passwordHash, nowMs)
        .run();
    }
  } catch (error) {
    const msg = error instanceof Error ? error.message.toLowerCase() : String(error).toLowerCase();
    if (msg.includes("ckey")) {
      return authJson({ error: "ckey_taken" }, 409);
    }
    if (msg.includes("email") || msg.includes("unique")) {
      return authJson({ error: "email_taken" }, 409);
    }
    throw error;
  }

  const user = buildAuthUser({
    id: userId,
    email,
    ckey: keyInfo.ckey,
    display_key: keyInfo.key,
    password_hash: passwordHash,
    email_verified: 1,
    byond_ckey: null,
    byond_display_key: null,
    byond_verified_at_ms: null,
    created_at_ms: nowMs,
    last_login_at_ms: nowMs,
  });
  const { passport, claims } = await issueUserPassport(env, user, nowMs);

  return authJson({ ok: true, passport, claims, user }, 201);
}

export async function handleLogin(request: Request, env: HubEnv): Promise<Response> {
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const rawEmail =
    typeof body["email"] === "string" && body["email"].trim().length > 0
      ? body["email"]
      : body["login"];
  const email = normalizeEmail(rawEmail);
  const password = typeof body["password"] === "string" ? body["password"] : "";
  if (!email || password.length === 0 || password.length > 1024) {
    return authJson({ error: "invalid_credentials" }, 401);
  }

  const nowMs = getNowMs(env);
  const clientIp = await resolveClientIp(request, env);
  const ipHash = await sha256Hex(`login-ip:${clientIp}`);
  const ipLimit = await consumeAuthRateLimit(
    env,
    "login_ip",
    ipHash,
    nowMs,
    LOGIN_IP_MAX_PER_WINDOW,
    LOGIN_RATE_WINDOW_MS,
  );
  if (!ipLimit.allowed) {
    return authJson(
      { error: "rate_limited", retry_after: ipLimit.retryAfterSecs },
      429,
      { "Retry-After": String(ipLimit.retryAfterSecs) },
    );
  }
  const emailHash = await sha256Hex(`login-email:${email}`);
  const emailLimit = await consumeAuthRateLimit(
    env,
    "login_email",
    emailHash,
    nowMs,
    LOGIN_EMAIL_MAX_PER_WINDOW,
    LOGIN_RATE_WINDOW_MS,
  );
  if (!emailLimit.allowed) {
    return authJson(
      { error: "rate_limited", retry_after: emailLimit.retryAfterSecs },
      429,
      { "Retry-After": String(emailLimit.retryAfterSecs) },
    );
  }

  const userRow = await env.DB.prepare(
    `SELECT ${USER_SELECT_COLS}
     FROM users
     WHERE email = ?1`,
  )
    .bind(email)
    .first<UserRow>();

  const targetHash = userRow?.password_hash ?? DUMMY_PASSWORD_HASH;
  const passwordValid = await verifyPassword(password, targetHash);
  if (!userRow || !userRow.password_hash || !passwordValid) {
    return authJson({ error: "invalid_credentials" }, 401);
  }

  await env.DB.prepare("UPDATE users SET last_login_at_ms = ?1 WHERE id = ?2")
    .bind(nowMs, userRow.id)
    .run();

  if (!userRow.ckey && !userRow.byond_ckey) {
    const { setupToken, expiresIn } = await issueUserSetupToken(env, userRow.id, email, nowMs);
    return authJson(
      {
        ok: true,
        needs_username: true,
        setup_token: setupToken,
        email,
        has_password: true,
        expires_in: expiresIn,
      },
      200,
    );
  }

  const user = buildAuthUser({ ...userRow, last_login_at_ms: nowMs });
  const { passport, claims } = await issueUserPassport(env, user, nowMs);

  return authJson({ ok: true, passport, claims, user }, 200);
}

export async function handleVerify(request: Request, env: HubEnv): Promise<Response> {
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return authJson({ valid: false, error: "signing_key_unconfigured" }, 503);
  }

  let passport = "";
  const body = await readBoundedAuthJson(request);
  if (body && typeof body["passport"] === "string") {
    passport = body["passport"].trim();
  } else {
    const bearer = extractBearerToken(request);
    if (bearer) {
      passport = bearer;
    }
  }

  if (!passport) {
    return authJson({ valid: false, error: "missing_passport" }, 400);
  }

  const keyMaterial = await loadSigningKeyMaterial(env.HUB_SIGNING_KEY_PKCS8_B64, getKeyId(env));
  const nowSecs = Math.floor(getNowMs(env) / 1000);
  const result = await verifyPassport(passport, keyMaterial.publicKey, {
    nowSecs,
    expectedIssuer: getIssuer(env),
  });

  if (!result.valid) {
    return authJson({ valid: false, error: result.error }, 401);
  }

  return authJson({ valid: true, claims: result.claims }, 200);
}

export async function handleResetPassword(request: Request, env: HubEnv): Promise<Response> {
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const email = normalizeEmail(body["email"]);
  if (!email) {
    return authJson({ error: "invalid_email" }, 400);
  }
  const newPassword = validateNewPassword(body["new_password"]);
  if (!newPassword) {
    return authJson({ error: "weak_password" }, 400);
  }

  const nowMs = getNowMs(env);
  const codeCheck = await verifyAndConsumeCode(env, email, "reset", body["code"], nowMs);
  if (!codeCheck.ok) {
    return authJson({ error: codeCheck.error }, 400);
  }

  const user = await env.DB.prepare("SELECT id FROM users WHERE email = ?1")
    .bind(email)
    .first<{ id: string }>();
  if (!user) {
    return authJson({ error: "invalid_code" }, 400);
  }

  const passwordHash = await hashPassword(newPassword);
  const consumeRes = await env.DB.prepare(
    `UPDATE email_codes
     SET used = 1
     WHERE email = ?1 AND purpose = 'reset' AND code_hash = ?2 AND used = 0 AND expires_at_ms > ?3`,
  )
    .bind(email, codeCheck.codeHash, nowMs)
    .run();
  if ((consumeRes.meta?.changes ?? 0) !== 1) {
    return authJson({ error: "invalid_code" }, 400);
  }
  await env.DB.prepare("UPDATE users SET password_hash = ?1, email_verified = 1 WHERE id = ?2")
    .bind(passwordHash, user.id)
    .run();

  return authJson({ ok: true }, 200);
}

export async function handleByondStart(request: Request, env: HubEnv): Promise<Response> {
  const byondUrl = resolveByondAuthUrl(request, env);
  const byondUrlCn = env.BYOND_AUTH_URL_CN?.trim() || "";
  const verifierSecret = env.BYOND_VERIFIER_SECRET?.trim();
  if (!byondUrl || !verifierSecret) {
    return authJson({ error: "byond_auth_unavailable" }, 503);
  }

  const body = await readOptionalBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const rawMode = body["mode"];
  let mode: ByondAuthMode = "login";
  if (rawMode !== undefined) {
    if (rawMode !== "login" && rawMode !== "link") {
      return authJson({ error: "invalid_mode" }, 400);
    }
    mode = rawMode;
  }

  const nowMs = getNowMs(env);
  let userId: string | null = null;
  if (mode === "link") {
    const auth = await authenticatePassportBearer(request, env, nowMs);
    if (!auth.ok) {
      return auth.response;
    }
    const existing = await env.DB.prepare("SELECT id, byond_ckey FROM users WHERE id = ?1")
      .bind(auth.claims.sub)
      .first<{ id: string; byond_ckey: string | null }>();
    if (!existing) {
      return authJson({ error: "invalid_passport" }, 401);
    }
    if (existing.byond_ckey !== null) {
      return authJson({ error: "byond_already_linked" }, 409);
    }
    userId = existing.id;
  }

  const clientIp = await resolveClientIp(request, env);
  const ipHash = await hashByondIp(clientIp);
  const rateLimit = await consumeAuthRateLimit(
    env,
    "byond_start",
    ipHash,
    nowMs,
    BYOND_START_MAX_PER_WINDOW,
    BYOND_RATE_WINDOW_MS,
  );
  if (!rateLimit.allowed) {
    return authJson(
      { error: "rate_limited", retry_after: rateLimit.retryAfterSecs },
      429,
      { "Retry-After": String(rateLimit.retryAfterSecs) },
    );
  }

  const sessionBytes = new Uint8Array(16);
  crypto.getRandomValues(sessionBytes);
  const sessionId = bytesToHex(sessionBytes);
  const expiresAtMs = nowMs + BYOND_SESSION_TTL_MS;

  await env.DB.prepare("DELETE FROM byond_auth_sessions WHERE expires_at_ms <= ?1")
    .bind(nowMs)
    .run();

  await env.DB.prepare(
    `INSERT INTO byond_auth_sessions
       (session_id, mode, user_id, client_ip_hash, status, byond_ckey, byond_display_key, error, created_at_ms, expires_at_ms)
     VALUES (?1, ?2, ?3, ?4, 'pending', NULL, NULL, NULL, ?5, ?6)`,
  )
    .bind(sessionId, mode, userId, ipHash, nowMs, expiresAtMs)
    .run();

  return authJson(
    {
      ok: true,
      session_id: sessionId,
      mode,
      byond_url: byondUrl,
      ...(byondUrlCn ? { byond_url_cn: byondUrlCn } : {}),
      expires_in: Math.floor(BYOND_SESSION_TTL_MS / 1000),
    },
    200,
  );
}

export async function handleByondComplete(request: Request, env: HubEnv): Promise<Response> {
  const expectedSecret = env.BYOND_VERIFIER_SECRET?.trim();
  if (!expectedSecret) {
    return authJson({ error: "byond_verifier_unconfigured" }, 503);
  }
  const providedSecret = extractBearerToken(request);
  if (!providedSecret || !(await constantTimeEqualString(providedSecret, expectedSecret))) {
    return authJson({ error: "unauthorized" }, 401);
  }

  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }
  if (body["hub_verified"] !== true) {
    return authJson({ error: "hub_verification_required" }, 400);
  }

  const identity = validateByondIdentity(body["byond_key"], body["byond_ckey"]);
  if (!identity) {
    return authJson({ error: "invalid_byond_identity" }, 400);
  }

  const rawPeerIp = typeof body["peer_ip"] === "string" ? body["peer_ip"].trim() : "";
  if (!rawPeerIp) {
    return authJson({ error: "invalid_peer_ip" }, 400);
  }
  const normPeerIp = normalizeClientIp(rawPeerIp);
  if (!normPeerIp || normPeerIp === "unknown") {
    return authJson({ error: "invalid_peer_ip" }, 400);
  }

  const nowMs = getNowMs(env);
  const peerIpHash = await hashByondIp(normPeerIp);

  await env.DB.prepare("DELETE FROM byond_auth_tickets WHERE expires_at_ms <= ?1")
    .bind(nowMs)
    .run();
  await env.DB.prepare("DELETE FROM byond_auth_sessions WHERE expires_at_ms <= ?1")
    .bind(nowMs)
    .run();

  const ticket = generateByondFallbackTicket();
  const ticketHash = await sha256Hex(`byond-ticket:${ticket.raw8}`);
  await env.DB.prepare(
    `INSERT OR REPLACE INTO byond_auth_tickets
       (code_hash, byond_ckey, byond_display_key, used, created_at_ms, expires_at_ms)
     VALUES (?1, ?2, ?3, 0, ?4, ?5)`,
  )
    .bind(ticketHash, identity.byondCkey, identity.byondKey, nowMs, nowMs + BYOND_TICKET_TTL_MS)
    .run();

  // Guard against shared-IP (CGNAT / NAT / VPN) session hijacking: only auto-match when
  // strictly ONE fresh pending session exists for this IP hash. When multiple concurrent
  // pending sessions share an egress IP, abort auto-matching and require the 8-char fallback code.
  const pendingResult = await env.DB.prepare(
    `SELECT session_id, mode, user_id, created_at_ms
     FROM byond_auth_sessions
     WHERE client_ip_hash = ?1 AND status = 'pending' AND expires_at_ms > ?2
     ORDER BY created_at_ms DESC, rowid DESC
     LIMIT 2`,
  )
    .bind(peerIpHash, nowMs)
    .all<{ session_id: string; mode: ByondAuthMode; user_id: string | null; created_at_ms: number }>();

  const pendingRows = pendingResult.results;
  const ambiguous = pendingRows.length > 1;
  const candidate = !ambiguous && pendingRows.length === 1 ? pendingRows[0]! : null;
  const pendingSession =
    candidate && nowMs - Number(candidate.created_at_ms) <= BYOND_AUTO_MATCH_WINDOW_MS
      ? candidate
      : null;

  let matched = false;
  let conflict = false;

  if (pendingSession) {
    if (pendingSession.mode === "link") {
      const owner = await env.DB.prepare(
        "SELECT id FROM users WHERE byond_ckey = ?1 AND id <> ?2",
      )
        .bind(identity.byondCkey, pendingSession.user_id ?? "")
        .first<{ id: string }>();

      if (owner) {
        await env.DB.prepare(
          `UPDATE byond_auth_sessions
           SET status = 'error', error = 'byond_ckey_taken'
           WHERE session_id = ?1 AND status = 'pending'`,
        )
          .bind(pendingSession.session_id)
          .run();
        conflict = true;
      } else {
        const res = await env.DB.prepare(
          `UPDATE byond_auth_sessions
           SET status = 'verified', byond_ckey = ?1, byond_display_key = ?2
           WHERE session_id = ?3 AND status = 'pending'`,
        )
          .bind(identity.byondCkey, identity.byondKey, pendingSession.session_id)
          .run();
        matched = (res.meta?.changes ?? 0) === 1;
      }
    } else {
      const res = await env.DB.prepare(
        `UPDATE byond_auth_sessions
         SET status = 'verified', byond_ckey = ?1, byond_display_key = ?2
         WHERE session_id = ?3 AND status = 'pending'`,
      )
        .bind(identity.byondCkey, identity.byondKey, pendingSession.session_id)
        .run();
      matched = (res.meta?.changes ?? 0) === 1;
    }
  }

  let message: string;
  if (conflict) {
    message = `该 BYOND 账号 (${identity.byondKey}) 已绑定到其他 DMRun 账号，无法重复绑定。 / BYOND account (${identity.byondKey}) is already linked to another DMRun account.`;
  } else if (ambiguous) {
    message = `检测到当前出口 IP 存在多个并发 BYOND 登录会话，为保障账号安全已暂停自动匹配。请在 DMRun 启动器手动输入一次性备用口令：${ticket.formatted}（10 分钟内有效）。 / Multiple pending BYOND sessions share this egress IP; automatic IP matching was skipped for safety. Enter one-time code ${ticket.formatted} in DMRun Launcher (valid 10 min).`;
  } else if (matched) {
    message = `BYOND 验证成功！欢迎 ${identity.byondKey}，请返回 DMRun 启动器，登录将自动完成。（备用口令：${ticket.formatted}） / BYOND verified! Welcome ${identity.byondKey}, return to DMRun Launcher — sign-in will complete automatically. (Fallback code: ${ticket.formatted})`;
  } else {
    message = `BYOND 身份已验证 (${identity.byondKey})！未匹配到同 IP 浏览器会话（如使用代理或镜像站），请在 DMRun 启动器输入备用口令：${ticket.formatted}（10 分钟内有效）。 / BYOND identity verified (${identity.byondKey})! No active browser session found on this IP (VPN/proxy/mirror?). Enter fallback code ${ticket.formatted} in DMRun Launcher (valid 10 min).`;
  }

  return authJson(
    {
      ok: true,
      matched,
      conflict,
      ...(ambiguous ? { ambiguous: true } : {}),
      fallback_code: ticket.formatted,
      message,
    },
    200,
  );
}

export async function handleByondPoll(request: Request, env: HubEnv): Promise<Response> {
  const url = new URL(request.url);
  const rawSessionId = url.searchParams.get("session_id")?.trim() ?? "";
  if (!SESSION_ID_HEX_RE.test(rawSessionId)) {
    return authJson({ error: "invalid_session" }, 400);
  }
  const sessionId = rawSessionId.toLowerCase();
  const nowMs = getNowMs(env);

  const row = await env.DB.prepare(
    `SELECT session_id, mode, user_id, client_ip_hash, status, byond_ckey, byond_display_key, error, created_at_ms, expires_at_ms
     FROM byond_auth_sessions
     WHERE session_id = ?1`,
  )
    .bind(sessionId)
    .first<ByondAuthSessionRow>();

  if (!row || row.expires_at_ms <= nowMs || row.status === "consumed") {
    return authJson({ status: "expired" }, 200);
  }
  if (row.status === "pending") {
    return authJson({ status: "pending" }, 200);
  }
  if (row.status === "error") {
    return authJson({ status: "error", error: row.error || "byond_auth_failed" }, 200);
  }

  // status === "verified"
  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return authJson({ error: "signing_key_unconfigured" }, 503);
  }
  if (!row.byond_ckey || !row.byond_display_key) {
    return authJson({ status: "error", error: "byond_auth_failed" }, 200);
  }

  const consumeRes = await env.DB.prepare(
    `UPDATE byond_auth_sessions
     SET status = 'consumed'
     WHERE session_id = ?1 AND status = 'verified'`,
  )
    .bind(sessionId)
    .run();

  if ((consumeRes.meta?.changes ?? 0) !== 1) {
    return authJson({ status: "expired" }, 200);
  }

  const finalized = await finalizeByondIdentity(
    env,
    row.mode,
    row.user_id,
    row.byond_ckey,
    row.byond_display_key,
    nowMs,
  );
  if (!finalized.ok) {
    return authJson({ status: "error", error: finalized.error }, 200);
  }

  const user = buildAuthUser(finalized.user);
  const { passport, claims } = await issueUserPassport(env, user, nowMs);

  return authJson({ status: "verified", ok: true, passport, claims, user }, 200);
}

export async function handleByondRedeem(request: Request, env: HubEnv): Promise<Response> {
  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const rawMode = body["mode"];
  let mode: ByondAuthMode = "login";
  if (rawMode !== undefined) {
    if (rawMode !== "login" && rawMode !== "link") {
      return authJson({ error: "invalid_mode" }, 400);
    }
    mode = rawMode;
  }

  const nowMs = getNowMs(env);
  const clientIp = await resolveClientIp(request, env);
  const ipHash = await hashByondIp(clientIp);
  const rateLimit = await consumeAuthRateLimit(
    env,
    "byond_redeem",
    ipHash,
    nowMs,
    BYOND_REDEEM_MAX_PER_WINDOW,
    BYOND_RATE_WINDOW_MS,
  );
  if (!rateLimit.allowed) {
    return authJson(
      { error: "rate_limited", retry_after: rateLimit.retryAfterSecs },
      429,
      { "Retry-After": String(rateLimit.retryAfterSecs) },
    );
  }

  let userId: string | null = null;
  if (mode === "link") {
    const auth = await authenticatePassportBearer(request, env, nowMs);
    if (!auth.ok) {
      return auth.response;
    }
    userId = auth.claims.sub;
  }

  if (!env.HUB_SIGNING_KEY_PKCS8_B64?.trim()) {
    return authJson({ error: "signing_key_unconfigured" }, 503);
  }

  const raw8 = normalizeByondTicketCode(body["code"]);
  if (!raw8) {
    return authJson({ error: "invalid_code" }, 400);
  }
  const codeHash = await sha256Hex(`byond-ticket:${raw8}`);

  const ticket = await env.DB.prepare(
    `SELECT code_hash, byond_ckey, byond_display_key, used, created_at_ms, expires_at_ms
     FROM byond_auth_tickets
     WHERE code_hash = ?1`,
  )
    .bind(codeHash)
    .first<ByondAuthTicketRow>();

  if (!ticket || ticket.used !== 0 || ticket.expires_at_ms <= nowMs) {
    return authJson({ error: "invalid_code" }, 400);
  }

  const consumeRes = await env.DB.prepare(
    `UPDATE byond_auth_tickets
     SET used = 1
     WHERE code_hash = ?1 AND used = 0 AND expires_at_ms > ?2`,
  )
    .bind(codeHash, nowMs)
    .run();

  if ((consumeRes.meta?.changes ?? 0) !== 1) {
    return authJson({ error: "invalid_code" }, 400);
  }

  const finalized = await finalizeByondIdentity(
    env,
    mode,
    userId,
    ticket.byond_ckey,
    ticket.byond_display_key,
    nowMs,
  );
  if (!finalized.ok) {
    return authJson({ error: finalized.error }, finalized.status);
  }

  const user = buildAuthUser(finalized.user);
  const { passport, claims } = await issueUserPassport(env, user, nowMs);

  return authJson({ ok: true, passport, claims, user }, 200);
}

export async function handleByondBindDmrun(request: Request, env: HubEnv): Promise<Response> {
  const nowMs = getNowMs(env);
  const auth = await authenticatePassportBearer(request, env, nowMs);
  if (!auth.ok) {
    return auth.response;
  }

  const userRow = await env.DB.prepare(`SELECT ${USER_SELECT_COLS} FROM users WHERE id = ?1`)
    .bind(auth.claims.sub)
    .first<UserRow>();
  if (!userRow) {
    return authJson({ error: "invalid_passport" }, 401);
  }
  if (userRow.email !== null && Boolean(userRow.email_verified)) {
    return authJson({ error: "dmrun_already_bound" }, 409);
  }

  const body = await readBoundedAuthJson(request);
  if (!body) {
    return authJson({ error: "invalid_json" }, 400);
  }

  const email = normalizeEmail(body["email"]);
  if (!email) {
    return authJson({ error: "invalid_email" }, 400);
  }
  const rawPassword = body["password"];
  let passwordHash: string | null = null;
  if (rawPassword !== undefined && rawPassword !== null && rawPassword !== "") {
    const validatedPassword = validateNewPassword(rawPassword);
    if (!validatedPassword) {
      return authJson({ error: "weak_password" }, 400);
    }
    passwordHash = await hashPassword(validatedPassword);
  }

  const rawKey = body["key"];
  const keyInfo =
    rawKey === undefined ||
    rawKey === null ||
    (typeof rawKey === "string" && rawKey.trim().length === 0)
      ? normalizeRegisteredKey(userRow.byond_display_key ?? userRow.display_key)
      : normalizeRegisteredKey(rawKey);
  if (!keyInfo) {
    return authJson({ error: "invalid_key" }, 400);
  }

  let codeCheck = await verifyAndConsumeCode(env, email, "bind", body["code"], nowMs);
  if (!codeCheck.ok) {
    codeCheck = await verifyAndConsumeCode(env, email, "register", body["code"], nowMs);
  }
  if (!codeCheck.ok) {
    return authJson({ error: codeCheck.error }, 400);
  }

  const existingByEmail = await env.DB.prepare("SELECT id FROM users WHERE email = ?1 AND id <> ?2")
    .bind(email, userRow.id)
    .first<{ id: string }>();
  if (existingByEmail) {
    return authJson({ error: "email_taken" }, 409);
  }

  const existingByCkey = await env.DB.prepare("SELECT id FROM users WHERE ckey = ?1 AND id <> ?2")
    .bind(keyInfo.ckey, userRow.id)
    .first<{ id: string }>();
  if (existingByCkey) {
    return authJson({ error: "ckey_taken" }, 409);
  }

  const effectivePasswordHash = passwordHash ?? userRow.password_hash;
  const consumeRes = await env.DB.prepare(
    `UPDATE email_codes
     SET used = 1
     WHERE email = ?1 AND purpose = ?2 AND code_hash = ?3 AND used = 0 AND expires_at_ms > ?4`,
  )
    .bind(email, codeCheck.purpose, codeCheck.codeHash, nowMs)
    .run();

  if (consumeRes.meta?.changes === 0) {
    return authJson({ error: "invalid_code" }, 400);
  }

  try {
    await env.DB.prepare(
      `UPDATE users
       SET email = ?1, password_hash = COALESCE(?2, password_hash), email_verified = 1, ckey = ?3, display_key = ?4
       WHERE id = ?5`,
    )
      .bind(email, passwordHash, keyInfo.ckey, keyInfo.key, userRow.id)
      .run();
  } catch (error) {
    const msg = error instanceof Error ? error.message.toLowerCase() : String(error).toLowerCase();
    if (msg.includes("ckey")) {
      return authJson({ error: "ckey_taken" }, 409);
    }
    if (msg.includes("email") || msg.includes("unique")) {
      return authJson({ error: "email_taken" }, 409);
    }
    throw error;
  }

  const user = buildAuthUser({
    ...userRow,
    email,
    password_hash: effectivePasswordHash,
    email_verified: 1,
    ckey: keyInfo.ckey,
    display_key: keyInfo.key,
  });
  const { passport, claims } = await issueUserPassport(env, user, nowMs);

  return authJson({ ok: true, passport, claims, user }, 200);
}
