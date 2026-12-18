// Cryptographic primitives & shared Worker environment contracts for DMRun CF Hub.
// Pure Web Crypto API (compatible with Cloudflare Workers & Node 22+ ESM).

export interface D1MetaLike {
  changes?: number;
  duration?: number;
  last_row_id?: number;
  rows_read?: number;
  rows_written?: number;
}

export interface D1ResultLike<T = Record<string, unknown>> {
  results: T[];
  success: boolean;
  meta?: D1MetaLike;
}

export interface D1PreparedStatementLike {
  bind(...values: unknown[]): D1PreparedStatementLike;
  first<T = Record<string, unknown>>(colName?: string): Promise<T | null>;
  all<T = Record<string, unknown>>(): Promise<D1ResultLike<T>>;
  run<T = Record<string, unknown>>(): Promise<D1ResultLike<T>>;
}

export interface D1DatabaseLike {
  prepare(query: string): D1PreparedStatementLike;
}

export interface WorkerExecutionContextLike {
  waitUntil(promise: Promise<unknown>): void;
}

export interface AssetsFetcherLike {
  fetch(request: Request): Promise<Response>;
}

export interface R2HttpMetadataLike {
  contentType?: string;
  contentDisposition?: string;
  cacheControl?: string;
}

export interface R2ObjectLike {
  key: string;
  size: number;
  etag?: string;
  httpEtag?: string;
  httpMetadata?: R2HttpMetadataLike;
  body: ReadableStream<Uint8Array> | null;
  text(): Promise<string>;
}

export interface R2RangeOption {
  offset?: number;
  length?: number;
  suffix?: number;
}

export interface R2BucketLike {
  get(key: string, options?: { range?: R2RangeOption }): Promise<R2ObjectLike | null>;
  head?(key: string): Promise<Omit<R2ObjectLike, "body" | "text"> | null>;
}

export interface HubEnv {
  DB: D1DatabaseLike;
  // Optional Cloudflare Workers Static Assets & R2 bindings
  ASSETS?: AssetsFetcherLike;
  RELEASES_BUCKET?: R2BucketLike;
  // Non-secret config vars (wrangler.jsonc)
  HUB_NAME?: string;
  HUB_ISSUER?: string;
  HUB_KEY_ID?: string;
  PASSPORT_TTL_SECS?: string;
  SERVER_STALE_TTL_MS?: string;
  MAIL_FROM?: string;
  ALLOW_DEV_CODES?: string;
  BYOND_AUTH_URL?: string;
  BYOND_AUTH_URL_CN?: string;
  // Release distribution vars
  GITHUB_RELEASES_REPO?: string;
  GITHUB_RELEASE_TAG?: string;
  RELEASE_VERSION?: string;
  GLOBAL_DL_ORIGIN?: string;
  CN_DL_ORIGIN?: string;
  DEFAULT_DOWNLOAD_MIRROR?: string;
  RELEASES_MANIFEST_JSON?: string;
  SKIP_CLAIM_PROBE?: string;
  // Wrangler secrets (set via `wrangler secret put`)
  HUB_SIGNING_KEY_PKCS8_B64?: string;
  HEARTBEAT_SECRET?: string;
  RESEND_API_KEY?: string;
  GITHUB_TOKEN?: string;
  BYOND_VERIFIER_SECRET?: string;
  MIRROR_FORWARD_SECRET?: string;
  MIRROR_REGISTER_SECRET?: string;
  // Optional generic External Community SSO / OAuth2-OIDC IdP configuration (zero hardcoded brands):
  //   - EXTERNAL_SSO_PROVIDERS_JSON: non-secret JSON array of ExternalSsoProviderConfig
  //   - EXTERNAL_SSO_SECRETS_JSON: Wrangler secret JSON object mapping provider id -> secret
  EXTERNAL_SSO_PROVIDERS_JSON?: string;
  EXTERNAL_SSO_SECRETS_JSON?: string;
  // Optional test-only hooks (never set in production Workers)
  now?: () => number;
  fetchReleaseUpstream?: typeof fetch;
  fetchClaimProbe?: typeof fetch;
  fetchExternalSso?: typeof fetch;
}

export interface PassportClaims {
  iss: string;
  sub: string;
  key: string;
  ckey: string;
  email: string | null;
  email_verified: boolean;
  iat: number;
  exp: number;
  namespace?: "dmrun";
  byond_ckey?: string;
  byond_display_key?: string;
  byond_verified?: boolean;
  has_dmrun_account?: boolean;
  has_password?: boolean;
}

export interface SetupTokenClaims {
  iss: string;
  sub: string;
  email: string;
  purpose: "complete_profile";
  iat: number;
  exp: number;
}

export interface ReleaseManifestSignature {
  alg: "Ed25519";
  schema: "dmrrel1";
  iss: string;
  kid: string;
  sig: string; // unpadded base64url 64-byte Ed25519 signature
}

export interface CanonicalReleaseArtifactInput {
  filename: string;
  sha256: string;
  size_bytes: number;
}

export interface CanonicalReleaseDeltaInput {
  filename: string;
  from_sha256: string;
  to_sha256: string;
  patch_sha256: string;
  size_bytes?: number;
  size?: number;
}

export interface CanonicalReleaseSigningParams {
  iss: string;
  version: string;
  artifacts: ReadonlyArray<CanonicalReleaseArtifactInput>;
  deltas?: ReadonlyArray<CanonicalReleaseDeltaInput>;
}

export interface ReleaseManifestSignable {
  version: string;
  artifacts: ReadonlyArray<CanonicalReleaseArtifactInput>;
  deltas?: ReadonlyArray<CanonicalReleaseDeltaInput>;
  platforms?: Record<string, { deltas?: ReadonlyArray<CanonicalReleaseDeltaInput> }>;
  signature?: ReleaseManifestSignature;
}

export interface SignReleaseManifestOptions {
  iss: string;
  kid: string;
}

export interface VerifyReleaseManifestOptions {
  expectedIssuer?: string;
  expectedKid?: string;
}

export type ReleaseManifestVerifyResult =
  | { valid: true; signature: ReleaseManifestSignature; signingInput: string }
  | { valid: false; error: string };

export interface Ed25519Jwk {
  kty: "OKP";
  crv: "Ed25519";
  use: "sig";
  alg: "Ed25519";
  kid: string;
  x: string;
}

export interface SigningKeyMaterial {
  privateKey: CryptoKey;
  publicKey: CryptoKey;
  pubkeyBytes: Uint8Array;
  pubkeyHex: string;
  pubkeyBase64Url: string;
  kid: string;
  jwk: Ed25519Jwk;
}

export interface GeneratedEd25519KeyPair extends SigningKeyMaterial {
  pkcs8Base64: string;
}

export type PassportVerifyResult =
  | { valid: true; claims: PassportClaims }
  | { valid: false; error: string };

export type SetupTokenVerifyResult =
  | { valid: true; claims: SetupTokenClaims }
  | { valid: false; error: string };

export const PASSPORT_PREFIX = "dmrp1";
export const SETUP_TOKEN_PREFIX = "dmrs1";
export const RELEASE_MANIFEST_SIGNATURE_SCHEMA = "dmrrel1";
export const PBKDF2_ITERATIONS = 100_000;
const PBKDF2_SALT_BYTES = 16;
const PBKDF2_DERIVED_BYTES = 32;
const ED25519_ALGORITHM = { name: "Ed25519" } as const;
const TEXT_ENCODER = new TextEncoder();
const TEXT_DECODER_STRICT = new TextDecoder("utf-8", { fatal: true });
const BASE64URL_NOPAD_RE = /^[A-Za-z0-9_-]+$/;
const HEX_RE = /^[0-9a-fA-F]+$/;
const SHA256_HEX_RE = /^[0-9a-fA-F]{64}$/;

// Valid PBKDF2-SHA256 hash used on unknown-email login to equalize verification work.
export const DUMMY_PASSWORD_HASH =
  "pbkdf2_sha256$100000$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

interface SubtleCryptoWithTimingSafeEqual extends SubtleCrypto {
  timingSafeEqual?: (a: BufferSource, b: BufferSource) => boolean;
}

function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  const buf = new ArrayBuffer(bytes.byteLength);
  new Uint8Array(buf).set(bytes);
  return buf;
}

export function getNowMs(env: HubEnv): number {
  return typeof env.now === "function" ? env.now() : Date.now();
}

export function parsePositiveInt(raw: string | undefined, fallback: number): number {
  if (!raw) return fallback;
  const parsed = Number.parseInt(raw, 10);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : fallback;
}

export function base64Encode(bytes: Uint8Array): string {
  const chunkSize = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.byteLength; i += chunkSize) {
    const slice = bytes.subarray(i, Math.min(i + chunkSize, bytes.byteLength));
    let chunk = "";
    for (let j = 0; j < slice.byteLength; j++) {
      chunk += String.fromCharCode(slice[j]!);
    }
    binary += chunk;
  }
  return btoa(binary);
}

export function base64UrlEncode(bytes: Uint8Array): string {
  return base64Encode(bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

export function base64UrlDecodeStrict(input: string): Uint8Array {
  if (!input || !BASE64URL_NOPAD_RE.test(input) || input.length % 4 === 1) {
    throw new Error("Invalid unpadded base64url encoding");
  }
  const padLen = (4 - (input.length % 4)) % 4;
  const standard = input.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat(padLen);
  const binary = atob(standard);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  // Enforce canonical unpadded base64url (reject non-zero trailing pad bits, matching RFC 4648 §3.5).
  if (base64UrlEncode(out) !== input) {
    throw new Error("Non-canonical base64url encoding");
  }
  return out;
}

export function base64DecodeFlexible(input: string): Uint8Array {
  const stripped = input
    .replace(/-----BEGIN [A-Z0-9 ]+-----/g, "")
    .replace(/-----END [A-Z0-9 ]+-----/g, "")
    .replace(/\s+/g, "")
    .replace(/-/g, "+")
    .replace(/_/g, "/");
  if (!stripped || stripped.length % 4 === 1) {
    throw new Error("Invalid base64 input");
  }
  const padLen = (4 - (stripped.length % 4)) % 4;
  const padded = stripped.endsWith("=") ? stripped : stripped + "=".repeat(padLen);
  const binary = atob(padded);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

export function bytesToHex(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.byteLength; i++) {
    out += bytes[i]!.toString(16).padStart(2, "0");
  }
  return out;
}

export function hexToBytes(hex: string): Uint8Array {
  if (hex.length === 0 || hex.length % 2 !== 0 || !HEX_RE.test(hex)) {
    throw new Error("Invalid hex string");
  }
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.byteLength; i++) {
    out[i] = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

export async function sha256Bytes(input: Uint8Array | string): Promise<Uint8Array> {
  const bytes = typeof input === "string" ? TEXT_ENCODER.encode(input) : input;
  const digest = await crypto.subtle.digest("SHA-256", toArrayBuffer(bytes));
  return new Uint8Array(digest);
}

export async function sha256Hex(input: Uint8Array | string): Promise<string> {
  return bytesToHex(await sha256Bytes(input));
}

export function constantTimeEqualBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.byteLength !== b.byteLength) {
    return false;
  }
  const subtle = crypto.subtle as SubtleCryptoWithTimingSafeEqual;
  if (typeof subtle.timingSafeEqual === "function") {
    return subtle.timingSafeEqual(toArrayBuffer(a), toArrayBuffer(b));
  }
  let diff = 0;
  for (let i = 0; i < a.byteLength; i++) {
    diff |= a[i]! ^ b[i]!;
  }
  return diff === 0;
}

// Constant-time string comparison: hashes both inputs to fixed-size SHA-256 digests first
// so secret length is never leaked via timing side channels.
export async function constantTimeEqualString(provided: string, expected: string): Promise<boolean> {
  const [providedHash, expectedHash] = await Promise.all([
    sha256Bytes(provided),
    sha256Bytes(expected),
  ]);
  return constantTimeEqualBytes(providedHash, expectedHash);
}

export async function generateEd25519KeyPair(kid = "dmrun-hub-1"): Promise<GeneratedEd25519KeyPair> {
  const generated = (await crypto.subtle.generateKey(ED25519_ALGORITHM, true, [
    "sign",
    "verify",
  ])) as CryptoKeyPair;
  const pkcs8 = new Uint8Array(await crypto.subtle.exportKey("pkcs8", generated.privateKey));
  const rawPub = new Uint8Array(await crypto.subtle.exportKey("raw", generated.publicKey));
  if (rawPub.byteLength !== 32) {
    throw new Error("Unexpected Ed25519 public key length");
  }
  const pubkeyBase64Url = base64UrlEncode(rawPub);
  const pubkeyHex = bytesToHex(rawPub);
  return {
    privateKey: generated.privateKey,
    publicKey: generated.publicKey,
    pkcs8Base64: base64Encode(pkcs8),
    pubkeyBytes: rawPub,
    pubkeyHex,
    pubkeyBase64Url,
    kid,
    jwk: {
      kty: "OKP",
      crv: "Ed25519",
      use: "sig",
      alg: "Ed25519",
      kid,
      x: pubkeyBase64Url,
    },
  };
}

export async function loadSigningKeyMaterial(
  pkcs8Base64: string,
  kid = "dmrun-hub-1",
): Promise<SigningKeyMaterial> {
  const pkcs8Bytes = base64DecodeFlexible(pkcs8Base64);
  const privateKey = await crypto.subtle.importKey(
    "pkcs8",
    toArrayBuffer(pkcs8Bytes),
    ED25519_ALGORITHM,
    true,
    ["sign"],
  );
  const exportedJwk = await crypto.subtle.exportKey("jwk", privateKey);
  if (exportedJwk.kty !== "OKP" || exportedJwk.crv !== "Ed25519" || typeof exportedJwk.x !== "string") {
    throw new Error("Signing key is not a valid Ed25519 PKCS#8 private key");
  }
  const pubkeyBytes = base64UrlDecodeStrict(exportedJwk.x);
  if (pubkeyBytes.byteLength !== 32) {
    throw new Error("Derived Ed25519 public key must be exactly 32 bytes");
  }
  const publicKey = await crypto.subtle.importKey(
    "raw",
    toArrayBuffer(pubkeyBytes),
    ED25519_ALGORITHM,
    true,
    ["verify"],
  );
  const pubkeyBase64Url = base64UrlEncode(pubkeyBytes);
  const pubkeyHex = bytesToHex(pubkeyBytes);
  return {
    privateKey,
    publicKey,
    pubkeyBytes,
    pubkeyHex,
    pubkeyBase64Url,
    kid,
    jwk: {
      kty: "OKP",
      crv: "Ed25519",
      use: "sig",
      alg: "Ed25519",
      kid,
      x: pubkeyBase64Url,
    },
  };
}

export async function importEd25519PublicKey(rawOrHexOrB64Url: Uint8Array | string): Promise<CryptoKey> {
  let rawBytes: Uint8Array;
  if (rawOrHexOrB64Url instanceof Uint8Array) {
    rawBytes = rawOrHexOrB64Url;
  } else if (rawOrHexOrB64Url.length === 64 && HEX_RE.test(rawOrHexOrB64Url)) {
    rawBytes = hexToBytes(rawOrHexOrB64Url);
  } else {
    rawBytes = base64UrlDecodeStrict(rawOrHexOrB64Url);
  }
  if (rawBytes.byteLength !== 32) {
    throw new Error("Ed25519 public key must be 32 bytes");
  }
  return crypto.subtle.importKey("raw", toArrayBuffer(rawBytes), ED25519_ALGORITHM, true, ["verify"]);
}

export async function signPassport(claims: PassportClaims, privateKey: CryptoKey): Promise<string> {
  // Serialize with exact frozen contract key order.
  const ordered: PassportClaims = {
    iss: claims.iss,
    sub: claims.sub,
    key: claims.key,
    ckey: claims.ckey,
    email: claims.email,
    email_verified: claims.email_verified,
    iat: Math.trunc(claims.iat),
    exp: Math.trunc(claims.exp),
    ...(claims.namespace !== undefined ? { namespace: claims.namespace } : {}),
    ...(claims.byond_ckey !== undefined ? { byond_ckey: claims.byond_ckey } : {}),
    ...(claims.byond_display_key !== undefined
      ? { byond_display_key: claims.byond_display_key }
      : {}),
    ...(claims.byond_verified !== undefined ? { byond_verified: claims.byond_verified } : {}),
    ...(claims.has_dmrun_account !== undefined
      ? { has_dmrun_account: claims.has_dmrun_account }
      : {}),
    ...(claims.has_password !== undefined ? { has_password: claims.has_password } : {}),
  };
  const payloadJson = JSON.stringify(ordered);
  const payloadB64 = base64UrlEncode(TEXT_ENCODER.encode(payloadJson));
  const signingInput = `${PASSPORT_PREFIX}.${payloadB64}`;
  const sigBuffer = await crypto.subtle.sign(
    ED25519_ALGORITHM,
    privateKey,
    toArrayBuffer(TEXT_ENCODER.encode(signingInput)),
  );
  const sigBytes = new Uint8Array(sigBuffer);
  if (sigBytes.byteLength !== 64) {
    throw new Error("Ed25519 signature must be 64 bytes");
  }
  return `${signingInput}.${base64UrlEncode(sigBytes)}`;
}

function isValidClaimsObject(value: unknown): value is PassportClaims {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return false;
  }
  const obj = value as Record<string, unknown>;
  const validBase =
    typeof obj["iss"] === "string" &&
    obj["iss"].length > 0 &&
    typeof obj["sub"] === "string" &&
    obj["sub"].length > 0 &&
    typeof obj["key"] === "string" &&
    obj["key"].length > 0 &&
    typeof obj["ckey"] === "string" &&
    obj["ckey"].length > 0 &&
    (obj["email"] === null || typeof obj["email"] === "string") &&
    typeof obj["email_verified"] === "boolean" &&
    typeof obj["iat"] === "number" &&
    Number.isInteger(obj["iat"]) &&
    typeof obj["exp"] === "number" &&
    Number.isInteger(obj["exp"]);
  if (!validBase) {
    return false;
  }
  if (obj["namespace"] !== undefined && obj["namespace"] !== "dmrun") {
    return false;
  }
  if (
    obj["byond_ckey"] !== undefined &&
    (typeof obj["byond_ckey"] !== "string" || obj["byond_ckey"].length === 0)
  ) {
    return false;
  }
  if (
    obj["byond_display_key"] !== undefined &&
    (typeof obj["byond_display_key"] !== "string" || obj["byond_display_key"].length === 0)
  ) {
    return false;
  }
  if (obj["byond_verified"] !== undefined && typeof obj["byond_verified"] !== "boolean") {
    return false;
  }
  if (obj["has_dmrun_account"] !== undefined && typeof obj["has_dmrun_account"] !== "boolean") {
    return false;
  }
  if (obj["has_password"] !== undefined && typeof obj["has_password"] !== "boolean") {
    return false;
  }
  return true;
}

export interface VerifyPassportOptions {
  nowSecs?: number;
  expectedIssuer?: string;
  maxClockSkewSecs?: number;
}

export async function verifyPassport(
  token: string,
  publicKeyOrBytes: CryptoKey | Uint8Array | string,
  options: VerifyPassportOptions = {},
): Promise<PassportVerifyResult> {
  if (typeof token !== "string" || token.length === 0 || token.length > 8192) {
    return { valid: false, error: "malformed_token" };
  }
  const parts = token.split(".");
  if (parts.length !== 3) {
    return { valid: false, error: "malformed_token" };
  }
  const [prefix, payloadB64, sigB64] = parts;
  if (prefix !== PASSPORT_PREFIX || !payloadB64 || !sigB64) {
    return { valid: false, error: "malformed_token" };
  }

  let payloadBytes: Uint8Array;
  let sigBytes: Uint8Array;
  try {
    payloadBytes = base64UrlDecodeStrict(payloadB64);
    sigBytes = base64UrlDecodeStrict(sigB64);
  } catch {
    return { valid: false, error: "invalid_encoding" };
  }
  if (sigBytes.byteLength !== 64) {
    return { valid: false, error: "invalid_signature_length" };
  }

  let verifyKey: CryptoKey;
  try {
    verifyKey =
      publicKeyOrBytes instanceof CryptoKey
        ? publicKeyOrBytes
        : await importEd25519PublicKey(publicKeyOrBytes);
  } catch {
    return { valid: false, error: "invalid_public_key" };
  }

  const signingInput = `${prefix}.${payloadB64}`;
  const sigValid = await crypto.subtle.verify(
    ED25519_ALGORITHM,
    verifyKey,
    toArrayBuffer(sigBytes),
    toArrayBuffer(TEXT_ENCODER.encode(signingInput)),
  );
  if (!sigValid) {
    return { valid: false, error: "invalid_signature" };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(TEXT_DECODER_STRICT.decode(payloadBytes));
  } catch {
    return { valid: false, error: "invalid_payload" };
  }
  if (!isValidClaimsObject(parsed)) {
    return { valid: false, error: "invalid_claims" };
  }

  const claims: PassportClaims = {
    iss: parsed.iss,
    sub: parsed.sub,
    key: parsed.key,
    ckey: parsed.ckey,
    email: parsed.email,
    email_verified: parsed.email_verified,
    iat: parsed.iat,
    exp: parsed.exp,
    ...(parsed.namespace !== undefined ? { namespace: parsed.namespace } : {}),
    ...(parsed.byond_ckey !== undefined ? { byond_ckey: parsed.byond_ckey } : {}),
    ...(parsed.byond_display_key !== undefined
      ? { byond_display_key: parsed.byond_display_key }
      : {}),
    ...(parsed.byond_verified !== undefined ? { byond_verified: parsed.byond_verified } : {}),
    ...(parsed.has_dmrun_account !== undefined
      ? { has_dmrun_account: parsed.has_dmrun_account }
      : {}),
    ...(parsed.has_password !== undefined ? { has_password: parsed.has_password } : {}),
  };

  if (options.expectedIssuer && claims.iss !== options.expectedIssuer) {
    return { valid: false, error: "issuer_mismatch" };
  }

  const nowSecs = options.nowSecs ?? Math.floor(Date.now() / 1000);
  const maxSkew = options.maxClockSkewSecs ?? 60;
  if (nowSecs >= claims.exp) {
    return { valid: false, error: "token_expired" };
  }
  if (claims.iat > nowSecs + maxSkew) {
    return { valid: false, error: "token_not_yet_valid" };
  }

  return { valid: true, claims };
}

export async function signSetupToken(
  claims: SetupTokenClaims,
  privateKey: CryptoKey,
): Promise<string> {
  const ordered: SetupTokenClaims = {
    iss: claims.iss,
    sub: claims.sub,
    email: claims.email,
    purpose: "complete_profile",
    iat: Math.trunc(claims.iat),
    exp: Math.trunc(claims.exp),
  };
  const payloadJson = JSON.stringify(ordered);
  const payloadB64 = base64UrlEncode(TEXT_ENCODER.encode(payloadJson));
  const signingInput = `${SETUP_TOKEN_PREFIX}.${payloadB64}`;
  const sigBuffer = await crypto.subtle.sign(
    ED25519_ALGORITHM,
    privateKey,
    toArrayBuffer(TEXT_ENCODER.encode(signingInput)),
  );
  const sigBytes = new Uint8Array(sigBuffer);
  if (sigBytes.byteLength !== 64) {
    throw new Error("Ed25519 signature must be 64 bytes");
  }
  return `${signingInput}.${base64UrlEncode(sigBytes)}`;
}

export async function verifySetupToken(
  token: string,
  publicKeyOrBytes: CryptoKey | Uint8Array | string,
  options: VerifyPassportOptions = {},
): Promise<SetupTokenVerifyResult> {
  if (typeof token !== "string" || token.length === 0 || token.length > 4096) {
    return { valid: false, error: "malformed_token" };
  }
  const parts = token.split(".");
  if (parts.length !== 3) {
    return { valid: false, error: "malformed_token" };
  }
  const [prefix, payloadB64, sigB64] = parts;
  if (prefix !== SETUP_TOKEN_PREFIX || !payloadB64 || !sigB64) {
    return { valid: false, error: "malformed_token" };
  }

  let payloadBytes: Uint8Array;
  let sigBytes: Uint8Array;
  try {
    payloadBytes = base64UrlDecodeStrict(payloadB64);
    sigBytes = base64UrlDecodeStrict(sigB64);
  } catch {
    return { valid: false, error: "invalid_encoding" };
  }
  if (sigBytes.byteLength !== 64) {
    return { valid: false, error: "invalid_signature_length" };
  }

  let verifyKey: CryptoKey;
  try {
    verifyKey =
      publicKeyOrBytes instanceof CryptoKey
        ? publicKeyOrBytes
        : await importEd25519PublicKey(publicKeyOrBytes);
  } catch {
    return { valid: false, error: "invalid_public_key" };
  }

  const signingInput = `${prefix}.${payloadB64}`;
  const sigValid = await crypto.subtle.verify(
    ED25519_ALGORITHM,
    verifyKey,
    toArrayBuffer(sigBytes),
    toArrayBuffer(TEXT_ENCODER.encode(signingInput)),
  );
  if (!sigValid) {
    return { valid: false, error: "invalid_signature" };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(TEXT_DECODER_STRICT.decode(payloadBytes));
  } catch {
    return { valid: false, error: "invalid_payload" };
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return { valid: false, error: "invalid_claims" };
  }
  const obj = parsed as Record<string, unknown>;
  if (
    typeof obj["iss"] !== "string" ||
    obj["iss"].length === 0 ||
    typeof obj["sub"] !== "string" ||
    obj["sub"].length === 0 ||
    typeof obj["email"] !== "string" ||
    obj["email"].length === 0 ||
    obj["purpose"] !== "complete_profile" ||
    typeof obj["iat"] !== "number" ||
    !Number.isInteger(obj["iat"]) ||
    typeof obj["exp"] !== "number" ||
    !Number.isInteger(obj["exp"])
  ) {
    return { valid: false, error: "invalid_claims" };
  }

  const claims: SetupTokenClaims = {
    iss: obj["iss"],
    sub: obj["sub"],
    email: obj["email"],
    purpose: "complete_profile",
    iat: obj["iat"],
    exp: obj["exp"],
  };

  if (options.expectedIssuer && claims.iss !== options.expectedIssuer) {
    return { valid: false, error: "issuer_mismatch" };
  }
  const nowSecs = options.nowSecs ?? Math.floor(Date.now() / 1000);
  const maxSkew = options.maxClockSkewSecs ?? 60;
  if (nowSecs >= claims.exp) {
    return { valid: false, error: "token_expired" };
  }
  if (claims.iat > nowSecs + maxSkew) {
    return { valid: false, error: "token_not_yet_valid" };
  }
  return { valid: true, claims };
}

function asciiCompare(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

export function parseReleaseManifestSignature(value: unknown): ReleaseManifestSignature | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined;
  }
  const obj = value as Record<string, unknown>;
  if (obj["alg"] !== "Ed25519" || obj["schema"] !== RELEASE_MANIFEST_SIGNATURE_SCHEMA) {
    return undefined;
  }
  const iss = typeof obj["iss"] === "string" ? obj["iss"].trim() : "";
  const kid = typeof obj["kid"] === "string" ? obj["kid"].trim() : "";
  const sig = typeof obj["sig"] === "string" ? obj["sig"].trim() : "";
  if (!iss || !kid || !sig) {
    return undefined;
  }
  try {
    const rawSig = base64UrlDecodeStrict(sig);
    if (rawSig.byteLength !== 64) {
      return undefined;
    }
  } catch {
    return undefined;
  }
  return {
    alg: "Ed25519",
    schema: RELEASE_MANIFEST_SIGNATURE_SCHEMA,
    iss,
    kid,
    sig,
  };
}

function collectManifestDeltas(manifest: ReleaseManifestSignable): CanonicalReleaseDeltaInput[] {
  const collected: CanonicalReleaseDeltaInput[] = [];
  const seen = new Set<string>();
  const pushDelta = (d: CanonicalReleaseDeltaInput) => {
    const filename = d.filename.trim();
    const fromSha = d.from_sha256.trim().toLowerCase();
    const toSha = d.to_sha256.trim().toLowerCase();
    const patchSha = d.patch_sha256.trim().toLowerCase();
    const rawSize = d.size_bytes ?? d.size ?? 0;
    const sizeBytes =
      typeof rawSize === "number" && Number.isFinite(rawSize) && rawSize >= 0
        ? Math.trunc(rawSize)
        : 0;
    const dedupeKey = `${filename}|${fromSha}|${toSha}|${patchSha}|${sizeBytes}`;
    if (seen.has(dedupeKey)) return;
    seen.add(dedupeKey);
    collected.push(d);
  };

  if (Array.isArray(manifest.deltas)) {
    for (const d of manifest.deltas) {
      pushDelta(d);
    }
  }
  if (manifest.platforms && typeof manifest.platforms === "object") {
    for (const entry of Object.values(manifest.platforms)) {
      if (entry && Array.isArray(entry.deltas)) {
        for (const d of entry.deltas) {
          pushDelta(d);
        }
      }
    }
  }
  return collected;
}

/**
 * Build the exact canonical `dmrrel1` signing input for a release manifest.
 * Must match Rust `native-client/src/updater.rs` byte-for-byte.
 */
export function buildCanonicalReleaseSigningInput(params: CanonicalReleaseSigningParams): string {
  const lines: string[] = [
    RELEASE_MANIFEST_SIGNATURE_SCHEMA,
    `iss=${params.iss.trim()}`,
    `version=${params.version.trim()}`,
  ];

  const sortedArtifacts = params.artifacts
    .map((a) => ({
      filename: a.filename.trim(),
      sha256: a.sha256.trim().toLowerCase(),
      size_bytes:
        typeof a.size_bytes === "number" && Number.isFinite(a.size_bytes) && a.size_bytes >= 0
          ? Math.trunc(a.size_bytes)
          : 0,
    }))
    .filter((a) => a.filename.length > 0 && SHA256_HEX_RE.test(a.sha256))
    .sort((a, b) => asciiCompare(a.filename, b.filename));

  for (const a of sortedArtifacts) {
    lines.push(`artifact=${a.filename}|${a.sha256}|${a.size_bytes}`);
  }

  const seenDeltas = new Set<string>();
  const sortedDeltas = (params.deltas ?? [])
    .map((d) => {
      const rawSize = d.size_bytes ?? d.size ?? 0;
      return {
        filename: d.filename.trim(),
        from_sha256: d.from_sha256.trim().toLowerCase(),
        to_sha256: d.to_sha256.trim().toLowerCase(),
        patch_sha256: d.patch_sha256.trim().toLowerCase(),
        size_bytes:
          typeof rawSize === "number" && Number.isFinite(rawSize) && rawSize >= 0
            ? Math.trunc(rawSize)
            : 0,
      };
    })
    .filter((d) => {
      if (d.filename.length === 0 || !SHA256_HEX_RE.test(d.patch_sha256)) {
        return false;
      }
      const key = `${d.filename}|${d.from_sha256}|${d.to_sha256}|${d.patch_sha256}|${d.size_bytes}`;
      if (seenDeltas.has(key)) {
        return false;
      }
      seenDeltas.add(key);
      return true;
    })
    .sort((a, b) => asciiCompare(a.filename, b.filename));

  for (const d of sortedDeltas) {
    lines.push(
      `delta=${d.filename}|${d.from_sha256}|${d.to_sha256}|${d.patch_sha256}|${d.size_bytes}`,
    );
  }

  return lines.join("\n");
}

export async function signReleaseManifest(
  manifest: ReleaseManifestSignable,
  privateKey: CryptoKey,
  options: SignReleaseManifestOptions,
): Promise<ReleaseManifestSignature> {
  const iss = options.iss.trim();
  const kid = options.kid.trim();
  if (!iss || !kid) {
    throw new Error("Release manifest signing requires non-empty iss and kid");
  }
  const signingInput = buildCanonicalReleaseSigningInput({
    iss,
    version: manifest.version,
    artifacts: manifest.artifacts,
    deltas: collectManifestDeltas(manifest),
  });
  const sigBuffer = await crypto.subtle.sign(
    ED25519_ALGORITHM,
    privateKey,
    toArrayBuffer(TEXT_ENCODER.encode(signingInput)),
  );
  const sigBytes = new Uint8Array(sigBuffer);
  if (sigBytes.byteLength !== 64) {
    throw new Error("Ed25519 signature must be 64 bytes");
  }
  return {
    alg: "Ed25519",
    schema: RELEASE_MANIFEST_SIGNATURE_SCHEMA,
    iss,
    kid,
    sig: base64UrlEncode(sigBytes),
  };
}

export async function verifyReleaseManifestSignature(
  manifest: ReleaseManifestSignable,
  publicKeyOrBytes: CryptoKey | Uint8Array | string,
  options: VerifyReleaseManifestOptions = {},
): Promise<ReleaseManifestVerifyResult> {
  const rawSig = manifest.signature as unknown;
  if (rawSig === undefined || rawSig === null) {
    return { valid: false, error: "missing_signature" };
  }
  if (typeof rawSig !== "object" || Array.isArray(rawSig)) {
    return { valid: false, error: "invalid_signature_metadata" };
  }
  const obj = rawSig as Record<string, unknown>;
  if (obj["alg"] !== "Ed25519" || obj["schema"] !== RELEASE_MANIFEST_SIGNATURE_SCHEMA) {
    return { valid: false, error: "invalid_signature_metadata" };
  }
  const iss = typeof obj["iss"] === "string" ? obj["iss"].trim() : "";
  const kid = typeof obj["kid"] === "string" ? obj["kid"].trim() : "";
  const sig = typeof obj["sig"] === "string" ? obj["sig"].trim() : "";
  if (!iss || !kid || !sig) {
    return { valid: false, error: "invalid_signature_metadata" };
  }

  if (options.expectedIssuer && iss !== options.expectedIssuer) {
    return { valid: false, error: "issuer_mismatch" };
  }
  if (options.expectedKid && kid !== options.expectedKid) {
    return { valid: false, error: "kid_mismatch" };
  }

  let sigBytes: Uint8Array;
  try {
    sigBytes = base64UrlDecodeStrict(sig);
  } catch {
    return { valid: false, error: "invalid_encoding" };
  }
  if (sigBytes.byteLength !== 64) {
    return { valid: false, error: "invalid_signature_length" };
  }

  let verifyKey: CryptoKey;
  try {
    verifyKey =
      publicKeyOrBytes instanceof CryptoKey
        ? publicKeyOrBytes
        : await importEd25519PublicKey(publicKeyOrBytes);
  } catch {
    return { valid: false, error: "invalid_public_key" };
  }

  const signingInput = buildCanonicalReleaseSigningInput({
    iss,
    version: manifest.version,
    artifacts: manifest.artifacts,
    deltas: collectManifestDeltas(manifest),
  });
  const sigValid = await crypto.subtle.verify(
    ED25519_ALGORITHM,
    verifyKey,
    toArrayBuffer(sigBytes),
    toArrayBuffer(TEXT_ENCODER.encode(signingInput)),
  );
  if (!sigValid) {
    return { valid: false, error: "invalid_signature" };
  }

  return {
    valid: true,
    signature: {
      alg: "Ed25519",
      schema: RELEASE_MANIFEST_SIGNATURE_SCHEMA,
      iss,
      kid,
      sig,
    },
    signingInput,
  };
}

async function derivePbkdf2(
  password: string,
  salt: Uint8Array,
  iterations: number,
): Promise<Uint8Array> {
  const keyMaterial = await crypto.subtle.importKey(
    "raw",
    toArrayBuffer(TEXT_ENCODER.encode(password)),
    { name: "PBKDF2" },
    false,
    ["deriveBits"],
  );
  const bits = await crypto.subtle.deriveBits(
    {
      name: "PBKDF2",
      hash: "SHA-256",
      salt: toArrayBuffer(salt),
      iterations,
    },
    keyMaterial,
    PBKDF2_DERIVED_BYTES * 8,
  );
  return new Uint8Array(bits);
}

export async function hashPassword(password: string): Promise<string> {
  const salt = new Uint8Array(PBKDF2_SALT_BYTES);
  crypto.getRandomValues(salt);
  const derived = await derivePbkdf2(password, salt, PBKDF2_ITERATIONS);
  return `pbkdf2_sha256$${PBKDF2_ITERATIONS}$${base64UrlEncode(salt)}$${base64UrlEncode(derived)}`;
}

export async function verifyPassword(password: string, storedHash: string): Promise<boolean> {
  const parts = storedHash.split("$");
  if (parts.length !== 4 || parts[0] !== "pbkdf2_sha256") {
    return false;
  }
  const iterations = Number.parseInt(parts[1]!, 10);
  if (!Number.isInteger(iterations) || iterations < 10_000 || iterations > 600_000) {
    return false;
  }
  let salt: Uint8Array;
  let expected: Uint8Array;
  try {
    salt = base64UrlDecodeStrict(parts[2]!);
    expected = base64UrlDecodeStrict(parts[3]!);
  } catch {
    return false;
  }
  if (salt.byteLength < 8 || expected.byteLength !== PBKDF2_DERIVED_BYTES) {
    return false;
  }
  const actual = await derivePbkdf2(password, salt, iterations);
  return constantTimeEqualBytes(actual, expected);
}

// Cryptographically secure, rejection-sampled 6-digit numeric verification code.
export function generateSixDigitCode(): string {
  const maxUnbiased = Math.floor(0x1_0000_0000 / 1_000_000) * 1_000_000;
  const buf = new Uint32Array(1);
  while (true) {
    crypto.getRandomValues(buf);
    const value = buf[0]!;
    if (value < maxUnbiased) {
      return String(value % 1_000_000).padStart(6, "0");
    }
  }
}

export async function hashVerificationCode(code: string): Promise<string> {
  const salt = new Uint8Array(16);
  crypto.getRandomValues(salt);
  const saltHex = bytesToHex(salt);
  const digestHex = await sha256Hex(`${saltHex}:${code}`);
  return `sha256$${saltHex}$${digestHex}`;
}

export async function verifyVerificationCode(code: string, storedHash: string): Promise<boolean> {
  const parts = storedHash.split("$");
  if (parts.length !== 3 || parts[0] !== "sha256") {
    return false;
  }
  const saltHex = parts[1]!;
  const expectedHex = parts[2]!;
  if (!HEX_RE.test(saltHex) || expectedHex.length !== 64 || !HEX_RE.test(expectedHex)) {
    return false;
  }
  const actualDigest = await sha256Bytes(`${saltHex}:${code}`);
  const expectedDigest = hexToBytes(expectedHex);
  return constantTimeEqualBytes(actualDigest, expectedDigest);
}

export function normalizeClientIp(raw: string): string {
  let ip = raw.trim();
  if (ip.startsWith("[")) {
    const closeBracket = ip.indexOf("]");
    if (closeBracket > 1) {
      ip = ip.slice(1, closeBracket);
    }
  } else if (/^\d{1,3}(?:\.\d{1,3}){3}:\d+$/.test(ip)) {
    ip = ip.slice(0, ip.lastIndexOf(":"));
  }
  ip = ip.toLowerCase();
  const mappedV4 = /^(?:::ffff:|0:0:0:0:0:ffff:)(\d{1,3}(?:\.\d{1,3}){3})$/.exec(ip);
  if (mappedV4?.[1]) {
    return mappedV4[1];
  }
  const mappedHex = /^(?:::ffff:|0:0:0:0:0:ffff:)([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(ip);
  if (mappedHex?.[1] && mappedHex?.[2]) {
    const hi = Number.parseInt(mappedHex[1], 16);
    const lo = Number.parseInt(mappedHex[2], 16);
    return `${(hi >> 8) & 0xff}.${hi & 0xff}.${(lo >> 8) & 0xff}.${lo & 0xff}`;
  }
  return ip || "unknown";
}

export async function resolveClientIp(
  request: Request,
  env: Pick<HubEnv, "MIRROR_FORWARD_SECRET">,
): Promise<string> {
  const mirrorSecret = env.MIRROR_FORWARD_SECRET?.trim();
  if (mirrorSecret) {
    const providedSecret = request.headers.get("X-DMRun-Mirror-Secret")?.trim();
    const forwardedIp = request.headers.get("X-DMRun-Client-IP")?.split(",")[0]?.trim();
    if (
      providedSecret &&
      forwardedIp &&
      (await constantTimeEqualString(providedSecret, mirrorSecret))
    ) {
      return normalizeClientIp(forwardedIp);
    }
  }
  const cfIp = request.headers.get("CF-Connecting-IP")?.trim();
  if (cfIp) {
    return normalizeClientIp(cfIp);
  }
  const xff = request.headers.get("X-Forwarded-For")?.split(",")[0]?.trim();
  if (xff) {
    return normalizeClientIp(xff);
  }
  const realIp = request.headers.get("X-Real-IP")?.trim();
  if (realIp) {
    return normalizeClientIp(realIp);
  }
  return "unknown";
}
