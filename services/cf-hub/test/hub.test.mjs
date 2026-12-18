import assert from "node:assert/strict";
import nodeCrypto from "node:crypto";
import fs from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { describe, it } from "node:test";

import {
  base64UrlDecodeStrict,
  base64UrlEncode,
  buildCanonicalReleaseSigningInput,
  bytesToHex,
  generateEd25519KeyPair,
  hexToBytes,
  loadSigningKeyMaterial,
  sha256Hex,
  signPassport,
  signReleaseManifest,
  verifyPassport,
  verifyReleaseManifestSignature,
} from "../src/crypto.ts";
import { consumeWindow, readBoundedJson } from "../src/bounded.ts";
import { validateClaimAddress } from "../src/directory.ts";
import { validateMirrorUrl } from "../src/mirrors.ts";
import { stripPgpSignature } from "../src/releases.ts";
import worker from "../src/index.ts";
import { signExternalHandoffToken } from "../src/external-sso.ts";
import mirrorWorker, { normalizeMirrorPath } from "../src/mirror-worker.ts";

const SCHEMA_SQL = fs.readFileSync(new URL("../schema.sql", import.meta.url), "utf8");

/**
 * In-memory Cloudflare D1 mock backed by Node's built-in `node:sqlite`,
 * executing the real `schema.sql` and parameterized SQL queries offline.
 */
function createMockD1() {
  const sqlite = new DatabaseSync(":memory:");
  sqlite.exec(SCHEMA_SQL);

  function makeStatement(query, boundValues = []) {
    return {
      bind(...values) {
        return makeStatement(query, values);
      },
      async first(colName) {
        const stmt = sqlite.prepare(query);
        const row = stmt.get(...boundValues);
        if (!row) return null;
        const plain = { ...row };
        if (colName !== undefined) {
          return colName in plain ? plain[colName] : null;
        }
        return plain;
      },
      async all() {
        const stmt = sqlite.prepare(query);
        const rows = stmt.all(...boundValues).map((r) => ({ ...r }));
        return { results: rows, success: true, meta: { rows_read: rows.length } };
      },
      async run() {
        const stmt = sqlite.prepare(query);
        const info = stmt.run(...boundValues);
        return {
          results: [],
          success: true,
          meta: {
            changes: Number(info.changes ?? 0),
            last_row_id: Number(info.lastInsertRowid ?? 0),
          },
        };
      },
    };
  }

  return {
    sqlite,
    prepare(query) {
      return makeStatement(query);
    },
  };
}

function createTestContext() {
  const pending = [];
  return {
    waitUntil(promise) {
      pending.push(Promise.resolve(promise));
    },
    async flush() {
      await Promise.all(pending.splice(0, pending.length));
    },
  };
}

async function createTestHarness(overrides = {}) {
  const keypair = await generateEd25519KeyPair("dmrun-hub-1");
  const db = createMockD1();
  let currentNowMs = 1_796_733_000_000;
  const env = {
    DB: db,
    HUB_NAME: "DMRun Community Directory",
    HUB_ISSUER: "https://hub.dmrun.org",
    HUB_KEY_ID: "dmrun-hub-1",
    PASSPORT_TTL_SECS: "3600",
    SERVER_STALE_TTL_MS: "180000",
    ALLOW_DEV_CODES: "1",
    HUB_SIGNING_KEY_PKCS8_B64: keypair.pkcs8Base64,
    HEARTBEAT_SECRET: "super-secret-heartbeat-token-2026",
    now: () => currentNowMs,
    ...overrides,
  };
  const ctx = createTestContext();

  async function req(method, path, body, headers = {}) {
    const init = {
      method,
      headers: { ...headers },
    };
    if (body !== undefined) {
      init.body = JSON.stringify(body);
      init.headers["Content-Type"] = "application/json";
    }
    const request = new Request(`https://hub.dmrun.org${path}`, init);
    const response = await worker.fetch(request, env, ctx);
    await ctx.flush();
    const text = await response.text();
    const json = text ? JSON.parse(text) : null;
    return { status: response.status, headers: response.headers, json };
  }

  return {
    keypair,
    db,
    env,
    ctx,
    req,
    getNow: () => currentNowMs,
    advanceMs: (delta) => {
      currentNowMs += delta;
    },
  };
}

describe("1. Ed25519 Passport (dmrp1) crypto & public key endpoints", () => {
  it("generates Ed25519 keys, signs & verifies dmrp1 Passport offline, and rejects tampered/expired tokens", async () => {
    const generated = await generateEd25519KeyPair("dmrun-hub-1");
    const reloaded = await loadSigningKeyMaterial(generated.pkcs8Base64, "dmrun-hub-1");

    assert.equal(reloaded.pubkeyHex, generated.pubkeyHex);
    assert.equal(reloaded.pubkeyHex.length, 64);
    assert.equal(reloaded.pubkeyBase64Url, generated.pubkeyBase64Url);
    assert.deepEqual(reloaded.pubkeyBytes, generated.pubkeyBytes);

    const claims = {
      iss: "https://hub.dmrun.org",
      sub: "user-001",
      key: "Space_Chef",
      ckey: "spacechef",
      email: "chef@example.com",
      email_verified: true,
      iat: 1_796_733_000,
      exp: 1_796_736_600,
    };

    const token = await signPassport(claims, reloaded.privateKey);
    const parts = token.split(".");
    assert.equal(parts.length, 3);
    assert.equal(parts[0], "dmrp1");
    assert.ok(!parts[1].includes("="), "payload must be unpadded base64url");
    assert.ok(!parts[2].includes("="), "signature must be unpadded base64url");

    const sigBytes = base64UrlDecodeStrict(parts[2]);
    assert.equal(sigBytes.byteLength, 64, "Ed25519 signature must be 64 raw bytes");

    // Independent offline verification using raw Web Crypto Ed25519 verify on exact signing input.
    const signingInput = new TextEncoder().encode(`${parts[0]}.${parts[1]}`);
    const rawOk = await crypto.subtle.verify(
      { name: "Ed25519" },
      reloaded.publicKey,
      sigBytes,
      signingInput,
    );
    assert.equal(rawOk, true);

    // Cross-verify using Node OpenSSL raw SPKI DER (RFC 8410 prefix + 32-byte pubkey_hex),
    // matching Rust ed25519-dalek / ring raw 32-byte pubkey + 64-byte signature wire format.
    const spkiPrefix = Buffer.from("302a300506032b6570032100", "hex");
    const spkiDer = Buffer.concat([spkiPrefix, Buffer.from(reloaded.pubkeyHex, "hex")]);
    const opensslPubKey = nodeCrypto.createPublicKey({ key: spkiDer, format: "der", type: "spki" });
    assert.equal(
      nodeCrypto.verify(null, Buffer.from(signingInput), opensslPubKey, Buffer.from(sigBytes)),
      true,
    );

    // Helper offline verification using raw 64-hex pubkey (legacy token without optional namespace stays 100% valid).
    const verified = await verifyPassport(token, reloaded.pubkeyHex, {
      nowSecs: 1_796_733_010,
      expectedIssuer: "https://hub.dmrun.org",
    });
    assert.equal(verified.valid, true);
    assert.deepEqual(verified.claims, claims);

    // Passport with namespace provenance + optional BYOND linkage claims round-trips cleanly.
    const provenanceClaims = {
      ...claims,
      namespace: "dmrun",
      byond_ckey: "spacechef_byond",
      byond_display_key: "SpaceChef_Byond",
      byond_verified: true,
      has_dmrun_account: true,
    };
    const provenanceToken = await signPassport(provenanceClaims, reloaded.privateKey);
    const verifiedProv = await verifyPassport(provenanceToken, reloaded.pubkeyHex, {
      nowSecs: 1_796_733_010,
      expectedIssuer: "https://hub.dmrun.org",
    });
    assert.equal(verifiedProv.valid, true);
    assert.deepEqual(verifiedProv.claims, provenanceClaims);

    // Tampered payload rejected.
    const tamperedClaims = { ...claims, ckey: "admin" };
    const tamperedPayloadB64 = base64UrlEncode(
      new TextEncoder().encode(JSON.stringify(tamperedClaims)),
    );
    const tamperedToken = `dmrp1.${tamperedPayloadB64}.${parts[2]}`;
    const tamperedResult = await verifyPassport(tamperedToken, reloaded.publicKey, {
      nowSecs: 1_796_733_010,
    });
    assert.equal(tamperedResult.valid, false);
    assert.equal(tamperedResult.error, "invalid_signature");

    // Tampered signature rejected.
    const flippedSig = new Uint8Array(sigBytes);
    flippedSig[0] ^= 0x01;
    const badSigToken = `dmrp1.${parts[1]}.${base64UrlEncode(flippedSig)}`;
    const badSigResult = await verifyPassport(badSigToken, reloaded.publicKey, {
      nowSecs: 1_796_733_010,
    });
    assert.equal(badSigResult.valid, false);
    assert.equal(badSigResult.error, "invalid_signature");

    // Expired token rejected.
    const expiredResult = await verifyPassport(token, reloaded.publicKey, {
      nowSecs: claims.exp,
    });
    assert.equal(expiredResult.valid, false);
    assert.equal(expiredResult.error, "token_expired");
  });

  it("exposes matching JWKS, /api/v1/pubkey, /healthz, and CORS preflight", async () => {
    const h = await createTestHarness();

    const health = await h.req("GET", "/healthz");
    assert.equal(health.status, 200);
    assert.deepEqual(health.json, { status: "ok", service: "dmrun-cf-hub" });

    const preflight = await h.req("OPTIONS", "/api/v1/servers");
    assert.equal(preflight.status, 204);
    assert.equal(preflight.headers.get("Access-Control-Allow-Origin"), "*");
    assert.ok(preflight.headers.get("Access-Control-Allow-Methods")?.includes("DELETE"));

    const jwks = await h.req("GET", "/.well-known/jwks.json");
    assert.equal(jwks.status, 200);
    assert.equal(jwks.headers.get("Access-Control-Allow-Origin"), "*");
    assert.equal(jwks.json.keys.length, 1);
    assert.deepEqual(jwks.json.keys[0], {
      kty: "OKP",
      crv: "Ed25519",
      use: "sig",
      alg: "Ed25519",
      kid: "dmrun-hub-1",
      x: h.keypair.pubkeyBase64Url,
    });

    const pubkey = await h.req("GET", "/api/v1/pubkey");
    assert.equal(pubkey.status, 200);
    assert.deepEqual(pubkey.json, {
      alg: "Ed25519",
      issuer: "https://hub.dmrun.org",
      pubkey_hex: h.keypair.pubkeyHex,
      pubkey_b64url: h.keypair.pubkeyBase64Url,
    });

    // Exact byte-for-byte match between hex, b64url, and JWKS x.
    const fromHex = hexToBytes(pubkey.json.pubkey_hex);
    const fromB64Url = base64UrlDecodeStrict(pubkey.json.pubkey_b64url);
    const fromJwks = base64UrlDecodeStrict(jwks.json.keys[0].x);
    assert.equal(bytesToHex(fromHex), pubkey.json.pubkey_hex);
    assert.deepEqual(fromHex, fromB64Url);
    assert.deepEqual(fromB64Url, fromJwks);
  });
});

describe("2. Directory heartbeat auth, filtering, stale TTL pruning & /servers.json mirror", () => {
  it("removes an explicitly closed world from both listings, then accepts a legacy heartbeat", async () => {
    const h = await createTestHarness();
    const entry = { id: "managed-world", name: "Managed World", address: "https://managed.example.org/" };
    const headers = { Authorization: `Bearer ${h.env.HEARTBEAT_SECRET}` };
    for (const [status, visible] of [
      [{ admission_open: true }, true],
      [{ online: true, admission_open: false, admission_phase: "verifying" }, false],
      [{ admission_open: false }, false],
      [{ online: false, admission_open: true }, false],
      [{}, true],
    ]) {
      const updated = await h.req("POST", "/api/v1/servers/heartbeat", { ...entry, ...status }, headers);
      assert.equal(updated.status, 200);
      for (const endpoint of ["/api/v1/servers", "/servers.json"]) {
        const listing = await h.req("GET", endpoint);
        assert.deepEqual(listing.json.servers.map((row) => row.id), visible ? [entry.id] : []);
      }
    }
  });

  it("enforces Bearer auth, validates URLs, supports filters, prunes stale servers, and serves /servers.json", async () => {
    const h = await createTestHarness();

    const serverA = {
      id: "orbit-cn-dmrun",
      name: "[CN][MRP] Orbit-CN-Station",
      address: "https://station.example.org/play/",
      tagline: "中文中度角色扮演空间站",
      banner_url: null,
      codebase: "splurt",
      language: "zh-Hans",
      tags: ["MRP", "CN", "DMRun"],
      players: 28,
      max_players: 100,
      auth_mode: "email-verify",
      pubkey_auth: true,
      sso_label: "社区反馈中心",
    };

    const serverB = {
      id: "tg-us-east",
      name: "[EN][LRP] TGStation East",
      address: "https://east.example.org/play/",
      tagline: "Classic tgstation chaos",
      banner_url: "https://east.example.org/banner.png",
      codebase: "tg",
      language: "en",
      tags: ["LRP", "US", "DMRun"],
      players: 45,
      max_players: 120,
      auth_mode: "legacy",
      pubkey_auth: false,
      sso_label: null,
    };

    // Missing secret -> 401
    const noAuth = await h.req("POST", "/api/v1/servers/heartbeat", serverA);
    assert.equal(noAuth.status, 401);

    // Wrong secret -> 401
    const badAuth = await h.req("POST", "/api/v1/servers/heartbeat", serverA, {
      Authorization: "Bearer wrong-secret",
    });
    assert.equal(badAuth.status, 401);

    // Invalid URL protocol -> 400
    const badUrl = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      { ...serverA, address: "javascript:alert(1)" },
      { Authorization: `Bearer ${h.env.HEARTBEAT_SECRET}` },
    );
    assert.equal(badUrl.status, 400);
    assert.equal(badUrl.json.error, "invalid_address");

    // Valid heartbeats -> 200
    const hbA = await h.req("POST", "/api/v1/servers/heartbeat", serverA, {
      Authorization: `Bearer ${h.env.HEARTBEAT_SECRET}`,
    });
    assert.equal(hbA.status, 200);
    assert.equal(hbA.json.ok, true);

    const hbB = await h.req("POST", "/api/v1/servers/heartbeat", serverB, {
      Authorization: `Bearer ${h.env.HEARTBEAT_SECRET}`,
    });
    assert.equal(hbB.status, 200);

    // Per-server token authentication from D1 servers.token_hash.
    const perServerToken = "dedicated-token-for-server-c";
    const perServerHash = await sha256Hex(perServerToken);
    h.db.sqlite
      .prepare(
        `INSERT INTO servers (id, name, address, last_seen_ms, expires_at_ms, token_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)`,
      )
      .run("nova-cn", "Pending", "https://nova.example.cn/", 0, 0, perServerHash);

    const hbC = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "nova-cn",
        name: "[CN][HRP] Nova CN",
        address: "https://nova.example.cn/play/",
        tagline: "高RP社区服",
        codebase: "nova",
        language: "zh-Hans",
        tags: ["HRP", "CN"],
        players: 12,
        max_players: 80,
        auth_mode: "email-verify",
        pubkey_auth: true,
        sso_label: "Nova SSO",
      },
      { Authorization: `Bearer ${perServerToken}` },
    );
    assert.equal(hbC.status, 200);

    // Full directory listing & exact cache/CORS headers
    const listAll = await h.req("GET", "/api/v1/servers");
    assert.equal(listAll.status, 200);
    assert.equal(
      listAll.headers.get("Cache-Control"),
      "public, max-age=10, stale-while-revalidate=30",
    );
    assert.equal(listAll.headers.get("Access-Control-Allow-Origin"), "*");
    assert.equal(listAll.json.schema_version, 1);
    assert.equal(listAll.json.generated_at, h.getNow());
    assert.equal(listAll.json.hub_name, "DMRun Community Directory");
    assert.equal(listAll.json.pubkey_hex, h.keypair.pubkeyHex);
    assert.equal(listAll.json.servers.length, 3);
    // Ordered by players DESC
    assert.deepEqual(
      listAll.json.servers.map((s) => s.id),
      ["tg-us-east", "orbit-cn-dmrun", "nova-cn"],
    );

    // Frozen schema exact check on serverA entry
    const foundA = listAll.json.servers.find((s) => s.id === "orbit-cn-dmrun");
    assert.deepEqual(foundA, {
      ...serverA,
      web_url: serverA.address,
      online: true,
      last_seen_ms: h.getNow(),
    });

    // Query filters: lang, codebase, tag, q
    const byLang = await h.req("GET", "/api/v1/servers?lang=zh-Hans");
    assert.deepEqual(
      byLang.json.servers.map((s) => s.id),
      ["orbit-cn-dmrun", "nova-cn"],
    );

    const byCodebase = await h.req("GET", "/api/v1/servers?codebase=tg");
    assert.deepEqual(
      byCodebase.json.servers.map((s) => s.id),
      ["tg-us-east"],
    );

    const byTag = await h.req("GET", "/api/v1/servers?tag=MRP");
    assert.deepEqual(
      byTag.json.servers.map((s) => s.id),
      ["orbit-cn-dmrun"],
    );

    const bySearch = await h.req("GET", "/api/v1/servers?q=Orbit");
    assert.deepEqual(
      bySearch.json.servers.map((s) => s.id),
      ["orbit-cn-dmrun"],
    );

    // /servers.json mirror endpoint
    const mirror = await h.req("GET", "/servers.json");
    assert.equal(mirror.status, 200);
    assert.equal(
      mirror.headers.get("Cache-Control"),
      "public, max-age=10, stale-while-revalidate=30",
    );
    assert.equal(mirror.json.schema_version, 1);
    assert.equal(mirror.json.servers.length, 3);

    // Advance 100s, refresh serverA only, then advance another 90s (total 190s > 180s stale cutoff).
    h.advanceMs(100_000);
    const refreshA = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      { ...serverA, players: 31 },
      { Authorization: `Bearer ${h.env.HEARTBEAT_SECRET}` },
    );
    assert.equal(refreshA.status, 200);

    h.advanceMs(90_000);
    const afterExpiry = await h.req("GET", "/servers.json");
    assert.equal(afterExpiry.status, 200);
    assert.deepEqual(
      afterExpiry.json.servers.map((s) => s.id),
      ["orbit-cn-dmrun"],
    );
    assert.equal(afterExpiry.json.servers[0].players, 31);

    // Confirm expired dynamic row (tg-us-east) was pruned from D1 while token-pinned row (nova-cn) kept its token_hash.
    const tgRow = h.db.sqlite.prepare("SELECT id FROM servers WHERE id = ?1").get("tg-us-east");
    assert.equal(tgRow, undefined);
    const novaRow = h.db.sqlite
      .prepare("SELECT token_hash FROM servers WHERE id = ?1")
      .get("nova-cn");
    assert.equal(novaRow.token_hash, perServerHash);
  });
});

describe("3. Serverless Auth flow (send-code -> register -> login -> verify) & abuse guards", () => {
  it("completes full email auth flow, rejects duplicate ckey, enforces cooldown & invalid code", async () => {
    const h = await createTestHarness();

    // 1. Send code for registration
    const send1 = await h.req("POST", "/api/v1/auth/send-code", {
      email: "Captain@Example.COM",
      purpose: "register",
    });
    assert.equal(send1.status, 200);
    assert.equal(send1.json.ok, true);
    assert.match(send1.json.dev_code, /^[0-9]{6}$/);

    // 2. Immediate resend within 60s hits cooldown (429 + Retry-After)
    const sendCooldown = await h.req("POST", "/api/v1/auth/send-code", {
      email: "captain@example.com",
      purpose: "register",
    });
    assert.equal(sendCooldown.status, 429);
    assert.equal(sendCooldown.json.error, "rate_limited");
    assert.ok(Number(sendCooldown.headers.get("Retry-After")) >= 1);

    // 3. After 61s, resend succeeds with a new code
    h.advanceMs(61_000);
    const send2 = await h.req("POST", "/api/v1/auth/send-code", {
      email: "captain@example.com",
      purpose: "register",
    });
    assert.equal(send2.status, 200);
    const regCode = send2.json.dev_code;
    assert.match(regCode, /^[0-9]{6}$/);

    // 4. Invalid code rejected
    const badCode = await h.req("POST", "/api/v1/auth/register", {
      email: "captain@example.com",
      key: "Space_Captain",
      password: "StrongPassword!123",
      code: regCode === "000000" ? "999999" : "000000",
    });
    assert.equal(badCode.status, 400);
    assert.equal(badCode.json.error, "invalid_code");

    // 5. Weak password (<8 chars) rejected
    const weakPw = await h.req("POST", "/api/v1/auth/register", {
      email: "captain@example.com",
      key: "Space_Captain",
      password: "short",
      code: regCode,
    });
    assert.equal(weakPw.status, 400);
    assert.equal(weakPw.json.error, "weak_password");

    // 6. Valid registration succeeds and issues Ed25519 dmrp1 Passport
    const reg = await h.req("POST", "/api/v1/auth/register", {
      email: "captain@example.com",
      key: "Space_Captain",
      password: "StrongPassword!123",
      code: regCode,
    });
    assert.equal(reg.status, 201);
    assert.equal(reg.json.ok, true);
    assert.equal(reg.json.user.key, "Space_Captain");
    assert.equal(reg.json.user.ckey, "spacecaptain");
    assert.equal(reg.json.user.email, "captain@example.com");
    assert.equal(reg.json.user.email_verified, true);
    assert.equal(reg.json.claims.namespace, "dmrun");
    assert.ok(reg.json.passport.startsWith("dmrp1."));

    // Confirm PBKDF2-SHA256 100k hash stored in D1 (never plaintext!)
    const storedUser = h.db.sqlite
      .prepare("SELECT password_hash FROM users WHERE ckey = ?1")
      .get("spacecaptain");
    assert.ok(storedUser.password_hash.startsWith("pbkdf2_sha256$100000$"));
    assert.ok(!storedUser.password_hash.includes("StrongPassword!123"));

    // 7. Reusing the already-consumed code fails
    const replayCode = await h.req("POST", "/api/v1/auth/register", {
      email: "captain@example.com",
      key: "Other_Key",
      password: "StrongPassword!123",
      code: regCode,
    });
    assert.equal(replayCode.status, 400);
    assert.equal(replayCode.json.error, "invalid_code");

    // 8. Duplicate normalized ckey from another email is rejected (409 ckey_taken)
    const sendOther = await h.req("POST", "/api/v1/auth/send-code", {
      email: "impostor@example.com",
      purpose: "register",
    });
    assert.equal(sendOther.status, 200);
    const dupCkey = await h.req("POST", "/api/v1/auth/register", {
      email: "impostor@example.com",
      key: "space captain", // normalizes to "spacecaptain"
      password: "AnotherStrongPassword!456",
      code: sendOther.json.dev_code,
    });
    assert.equal(dupCkey.status, 409);
    assert.equal(dupCkey.json.error, "ckey_taken");

    // 9. Login fails on wrong password & unknown email
    const badLogin = await h.req("POST", "/api/v1/auth/login", {
      email: "captain@example.com",
      password: "WrongPassword!999",
    });
    assert.equal(badLogin.status, 401);
    assert.equal(badLogin.json.error, "invalid_credentials");

    const unknownLogin = await h.req("POST", "/api/v1/auth/login", {
      email: "nobody@example.com",
      password: "StrongPassword!123",
    });
    assert.equal(unknownLogin.status, 401);

    // 10. Login with valid password issues a fresh verified Passport (accepts both `email` and `login`)
    const login = await h.req("POST", "/api/v1/auth/login", {
      email: "captain@example.com",
      password: "StrongPassword!123",
    });
    assert.equal(login.status, 200);
    assert.equal(login.json.ok, true);
    assert.equal(login.json.claims.namespace, "dmrun");
    assert.ok(login.json.passport.startsWith("dmrp1."));

    const loginViaAlias = await h.req("POST", "/api/v1/auth/login", {
      login: "captain@example.com",
      password: "StrongPassword!123",
    });
    assert.equal(loginViaAlias.status, 200);
    assert.equal(loginViaAlias.json.ok, true);
    assert.equal(loginViaAlias.json.claims.namespace, "dmrun");
    assert.equal(loginViaAlias.json.user.ckey, "spacecaptain");
    assert.ok(loginViaAlias.json.passport.startsWith("dmrp1."));

    // 11. Online /api/v1/auth/verify confirms claims (including namespace provenance)
    const verified = await h.req("POST", "/api/v1/auth/verify", {
      passport: login.json.passport,
    });
    assert.equal(verified.status, 200);
    assert.equal(verified.json.valid, true);
    assert.deepEqual(verified.json.claims, {
      iss: "https://hub.dmrun.org",
      sub: reg.json.user.id,
      key: "Space_Captain",
      ckey: "spacecaptain",
      email: "captain@example.com",
      email_verified: true,
      iat: Math.floor(h.getNow() / 1000),
      exp: Math.floor(h.getNow() / 1000) + 3600,
      namespace: "dmrun",
      byond_verified: false,
      has_dmrun_account: true,
      has_password: true,
    });

    // 12. Verify rejects tampered Passport (flipped signature byte & non-canonical base64url)
    const [pPrefix, pPayload, pSig] = login.json.passport.split(".");
    const tamperedSig = `${pSig[0] === "A" ? "B" : "A"}${pSig.slice(1)}`;
    const verifyTampered = await h.req("POST", "/api/v1/auth/verify", {
      passport: `${pPrefix}.${pPayload}.${tamperedSig}`,
    });
    assert.equal(verifyTampered.status, 401);
    assert.equal(verifyTampered.json.valid, false);
    assert.equal(verifyTampered.json.error, "invalid_signature");

    // 13. Password reset flow works end-to-end
    const resetSend = await h.req("POST", "/api/v1/auth/send-code", {
      email: "captain@example.com",
      purpose: "reset",
    });
    assert.equal(resetSend.status, 200);

    const resetRes = await h.req("POST", "/api/v1/auth/reset-password", {
      email: "captain@example.com",
      code: resetSend.json.dev_code,
      new_password: "BrandNewPassword!789",
    });
    assert.equal(resetRes.status, 200);
    assert.equal(resetRes.json.ok, true);

    const oldPwLogin = await h.req("POST", "/api/v1/auth/login", {
      email: "captain@example.com",
      password: "StrongPassword!123",
    });
    assert.equal(oldPwLogin.status, 401);

    const newPwLogin = await h.req("POST", "/api/v1/auth/login", {
      email: "captain@example.com",
      password: "BrandNewPassword!789",
    });
    assert.equal(newPwLogin.status, 200);

    // 14. Advancing past exp causes /api/v1/auth/verify to reject expired Passport
    h.advanceMs(3601 * 1000);
    const verifyExpired = await h.req("POST", "/api/v1/auth/verify", {
      passport: login.json.passport,
    });
    assert.equal(verifyExpired.status, 401);
    assert.equal(verifyExpired.json.valid, false);
    assert.equal(verifyExpired.json.error, "token_expired");
  });

  it("enforces 15m code TTL, 5-attempt lockout, and Resend dispatch with failure rollback", async () => {
    const h = await createTestHarness();

    // 15-minute TTL expiry check
    const sendExp = await h.req("POST", "/api/v1/auth/send-code", {
      email: "ttl-user@example.com",
      purpose: "register",
    });
    assert.equal(sendExp.status, 200);
    h.advanceMs(15 * 60_000 + 1);
    const regExpired = await h.req("POST", "/api/v1/auth/register", {
      email: "ttl-user@example.com",
      key: "Ttl_User",
      password: "ValidPassword!123",
      code: sendExp.json.dev_code,
    });
    assert.equal(regExpired.status, 400);
    assert.equal(regExpired.json.error, "invalid_code");

    // 5-attempt brute-force lockout
    const sendLock = await h.req("POST", "/api/v1/auth/send-code", {
      email: "lock-user@example.com",
      purpose: "register",
    });
    assert.equal(sendLock.status, 200);
    const wrongCode = sendLock.json.dev_code === "111111" ? "222222" : "111111";
    for (let i = 0; i < 5; i++) {
      const attempt = await h.req("POST", "/api/v1/auth/register", {
        email: "lock-user@example.com",
        key: "Lock_User",
        password: "ValidPassword!123",
        code: wrongCode,
      });
      assert.equal(attempt.status, 400);
    }
    const lockedOut = await h.req("POST", "/api/v1/auth/register", {
      email: "lock-user@example.com",
      key: "Lock_User",
      password: "ValidPassword!123",
      code: sendLock.json.dev_code,
    });
    assert.equal(lockedOut.status, 400);
    assert.equal(lockedOut.json.error, "invalid_code");

    // Resend API dispatch (success hides dev_code; upstream failure rolls back stored code)
    const resendHarness = await createTestHarness({
      RESEND_API_KEY: "re_test_key_123",
      ALLOW_DEV_CODES: "0",
    });
    const originalFetch = globalThis.fetch;
    let capturedCall = null;
    try {
      globalThis.fetch = async (url, init) => {
        capturedCall = { url: String(url), init };
        return new Response(JSON.stringify({ id: "email_1" }), { status: 200 });
      };
      const okSend = await resendHarness.req("POST", "/api/v1/auth/send-code", {
        email: "resend@example.com",
        purpose: "register",
      });
      assert.equal(okSend.status, 200);
      assert.equal(okSend.json.ok, true);
      assert.equal("dev_code" in okSend.json, false);
      assert.equal(capturedCall.url, "https://api.resend.com/emails");
      assert.equal(capturedCall.init.headers.Authorization, "Bearer re_test_key_123");

      // Simulate Resend outage -> 503 and row rolled back so user isn't stuck in 60s cooldown
      globalThis.fetch = async () => new Response("upstream error", { status: 502 });
      const failSend = await resendHarness.req("POST", "/api/v1/auth/send-code", {
        email: "outage@example.com",
        purpose: "register",
      });
      assert.equal(failSend.status, 503);
      assert.equal(failSend.json.error, "mail_unavailable");
      const leftover = resendHarness.db.sqlite
        .prepare("SELECT email FROM email_codes WHERE email = ?1")
        .get("outage@example.com");
      assert.equal(leftover, undefined);
    } finally {
      globalThis.fetch = originalFetch;
    }
  });
});

describe("4. Voluntary Community Mirror Registry (Anti-Poisoning, SSRF & Lifecycle)", () => {
  it("registers verified community mirrors, embeds them in /api/v1/mirrors, /api/v1/servers and /servers.json, and enforces region sorting", async () => {
    const probedRequests = [];
    const h = await createTestHarness({
      fetchMirrorProbe: async (url, init) => {
        probedRequests.push({ url: String(url), redirect: init?.redirect, hasSignal: Boolean(init?.signal) });
        return new Response(
          JSON.stringify({
            alg: "Ed25519",
            issuer: "https://hub.dmrun.org",
            pubkey_hex: h.keypair.pubkeyHex,
            pubkey_b64url: h.keypair.pubkeyBase64Url,
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      },
    });

    // Register a US mirror first, then a CN subpath mirror (trailing slash stripped).
    const regUs = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      {
        url: "https://mirror-us.example.org/",
        operator: "US Community",
        region: "us",
        note: "East coast mirror",
      },
      { "CF-Connecting-IP": "198.51.100.10" },
    );
    assert.equal(regUs.status, 201);
    assert.equal(regUs.json.ok, true);
    assert.equal(regUs.json.mirror.url, "https://mirror-us.example.org");
    assert.equal(regUs.json.mirror.region, "US");
    assert.ok(typeof regUs.json.manage_token === "string" && regUs.json.manage_token.length > 20);

    h.advanceMs(5_000);

    const regCn = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      {
        url: "https://station.example.org/hub/",
        operator: "示例镜像社区",
        region: "cn",
        note: "国内生产服子路径镜像",
      },
      { "CF-Connecting-IP": "198.51.100.11" },
    );
    assert.equal(regCn.status, 201);
    assert.equal(regCn.json.ok, true);
    assert.equal(regCn.json.mirror.url, "https://station.example.org/hub");
    assert.equal(regCn.json.mirror.operator, "示例镜像社区");
    assert.equal(regCn.json.mirror.region, "CN");
    assert.equal(regCn.json.mirror.note, "国内生产服子路径镜像");
    assert.ok(typeof regCn.json.manage_token === "string" && regCn.json.manage_token.length > 20);

    // Verify active probe fetched <normalized_url>/api/v1/pubkey with redirect: "error" & AbortSignal.
    assert.equal(probedRequests.length, 2);
    assert.equal(probedRequests[0].url, "https://mirror-us.example.org/api/v1/pubkey");
    assert.equal(probedRequests[0].redirect, "error");
    assert.equal(probedRequests[0].hasSignal, true);
    assert.equal(probedRequests[1].url, "https://station.example.org/hub/api/v1/pubkey");

    // Verify manage_token is stored only as SHA-256 hash in D1, never plaintext.
    const storedMirror = h.db.sqlite
      .prepare("SELECT manage_token_hash FROM mirrors WHERE id = ?1")
      .get(regCn.json.mirror.id);
    assert.equal(storedMirror.manage_token_hash, await sha256Hex(regCn.json.manage_token));
    assert.notEqual(storedMirror.manage_token_hash, regCn.json.manage_token);

    // GET /api/v1/mirrors returns CN first, proper Cache-Control, and pubkey_hex.
    const listMirrors = await h.req("GET", "/api/v1/mirrors");
    assert.equal(listMirrors.status, 200);
    assert.equal(listMirrors.headers.get("Cache-Control"), "public, max-age=60, s-maxage=60");
    assert.equal(listMirrors.json.schema_version, 1);
    assert.equal(listMirrors.json.pubkey_hex, h.keypair.pubkeyHex);
    assert.deepEqual(
      listMirrors.json.mirrors.map((m) => m.url),
      ["https://station.example.org/hub", "https://mirror-us.example.org"],
    );

    // Region filter (?region=CN) returns only matching region.
    const cnOnly = await h.req("GET", "/api/v1/mirrors?region=cn");
    assert.equal(cnOnly.status, 200);
    assert.deepEqual(
      cnOnly.json.mirrors.map((m) => m.url),
      ["https://station.example.org/hub"],
    );

    // Embedded in GET /api/v1/servers and GET /servers.json!
    const serversApi = await h.req("GET", "/api/v1/servers");
    assert.equal(serversApi.status, 200);
    assert.deepEqual(
      serversApi.json.mirrors.map((m) => m.url),
      ["https://station.example.org/hub", "https://mirror-us.example.org"],
    );

    const serversStatic = await h.req("GET", "/servers.json");
    assert.equal(serversStatic.status, 200);
    assert.deepEqual(
      serversStatic.json.mirrors.map((m) => m.url),
      ["https://station.example.org/hub", "https://mirror-us.example.org"],
    );

    // Unauthenticated re-POST with unchanged operator acts as re-verification heartbeat (no manage_token returned).
    h.advanceMs(30_000);
    const heartbeat = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      { url: "https://station.example.org/hub/", operator: "示例镜像社区" },
      { "CF-Connecting-IP": "198.51.100.12" },
    );
    assert.equal(heartbeat.status, 200);
    assert.equal(heartbeat.json.ok, true);
    assert.equal("manage_token" in heartbeat.json, false);
    assert.equal(heartbeat.json.mirror.last_verified_ms, h.getNow());

    // Unauthenticated POST /api/v1/mirrors/verify also refreshes last_verified_ms.
    h.advanceMs(15_000);
    const verifyRes = await h.req(
      "POST",
      "/api/v1/mirrors/verify",
      { url: "https://station.example.org/hub" },
      { "CF-Connecting-IP": "198.51.100.12" },
    );
    assert.equal(verifyRes.status, 200);
    assert.equal(verifyRes.json.mirror.last_verified_ms, h.getNow());

    // Unauthenticated metadata change is rejected with 401; authenticated update with manage_token succeeds (200, no token leak).
    const unauthUpdate = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      { url: "https://station.example.org/hub", operator: "Hijacker" },
      { "CF-Connecting-IP": "198.51.100.13" },
    );
    assert.equal(unauthUpdate.status, 401);

    const authUpdate = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      {
        url: "https://station.example.org/hub",
        operator: "示例官方镜像",
        region: "CN",
        note: "高速华东节点",
      },
      {
        "CF-Connecting-IP": "198.51.100.13",
        Authorization: `Bearer ${regCn.json.manage_token}`,
      },
    );
    assert.equal(authUpdate.status, 200);
    assert.equal("manage_token" in authUpdate.json, false);
    assert.equal(authUpdate.json.mirror.operator, "示例官方镜像");
    assert.equal(authUpdate.json.mirror.note, "高速华东节点");

    // Mirrors stale past 7 days are excluded from public listings.
    h.advanceMs(7 * 24 * 60 * 60 * 1000 + 1);
    const afterStale = await h.req("GET", "/api/v1/mirrors");
    assert.equal(afterStale.status, 200);
    assert.deepEqual(afterStale.json.mirrors, []);
  });

  it("rejects spoofed mirrors returning mismatched pubkey_hex or non-200 probe responses with 422", async () => {
    const rogueKey = await generateEd25519KeyPair("rogue-hub");
    let probeMode = "wrong-key";

    const h = await createTestHarness({
      fetchMirrorProbe: async () => {
        if (probeMode === "wrong-key") {
          return new Response(
            JSON.stringify({
              alg: "Ed25519",
              issuer: "https://evil.example.com",
              pubkey_hex: rogueKey.pubkeyHex,
            }),
            { status: 200, headers: { "Content-Type": "application/json" } },
          );
        }
        if (probeMode === "non-200") {
          return new Response("Forbidden", { status: 403 });
        }
        throw new TypeError("redirect error");
      },
    });

    const spoofed = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      {
        url: "https://evil-mirror.example.com",
        operator: "Evil Spoofer",
        region: "CN",
      },
      { "CF-Connecting-IP": "203.0.113.1" },
    );
    assert.equal(spoofed.status, 422);
    assert.equal(spoofed.json.error, "mirror_verification_failed");
    assert.equal(spoofed.json.reason, "pubkey_mismatch");

    probeMode = "non-200";
    const non200 = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      {
        url: "https://broken-mirror.example.com",
        operator: "Broken Ops",
        region: "CN",
      },
      { "CF-Connecting-IP": "203.0.113.1" },
    );
    assert.equal(non200.status, 422);
    assert.equal(non200.json.error, "mirror_verification_failed");

    probeMode = "redirect";
    const redirected = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      {
        url: "https://redirect-mirror.example.com",
        operator: "Redirect Ops",
        region: "CN",
      },
      { "CF-Connecting-IP": "203.0.113.1" },
    );
    assert.equal(redirected.status, 422);
    assert.equal(redirected.json.error, "mirror_verification_failed");

    // Confirm zero spoofed mirrors leaked into the public directory.
    const listed = await h.req("GET", "/api/v1/mirrors");
    assert.deepEqual(listed.json.mirrors, []);
  });

  it("blocks SSRF targets, http://, credentials, query/hash, numeric IPs, IPv6, and *.workers.dev with 400", async () => {
    let probeCalled = false;
    const h = await createTestHarness({
      fetchMirrorProbe: async () => {
        probeCalled = true;
        return new Response(JSON.stringify({ pubkey_hex: h.keypair.pubkeyHex }), { status: 200 });
      },
    });

    const blockedUrls = [
      "http://127.0.0.1",
      "https://127.0.0.1",
      "https://10.0.0.1",
      "https://192.168.1.10",
      "https://172.16.0.5",
      "https://169.254.169.254",
      "https://[::1]",
      "https://[fc00::1]",
      "https://localhost",
      "https://api.localhost",
      "https://foo.workers.dev",
      "https://bar.workers.dev/hub",
      "http://station.example.org/hub",
      "https://user:pass@station.example.org/hub",
      "https://station.example.org/hub?x=1",
      "https://station.example.org/hub#frag",
      "https://2130706433",
      "https://0x7f000001",
    ];

    for (const badUrl of blockedUrls) {
      assert.equal(validateMirrorUrl(badUrl), null, `validateMirrorUrl should reject ${badUrl}`);
      const res = await h.req("POST", "/api/v1/mirrors/register", {
        url: badUrl,
        operator: "SSRF Tester",
        region: "CN",
      });
      assert.equal(res.status, 400, `POST register should return 400 for ${badUrl}`);
      assert.equal(res.json.error, "invalid_mirror_url");
    }

    assert.equal(probeCalled, false, "SSRF URLs must never trigger an outbound probe");
  });

  it("supports community deregistration via manage_token, rejects unauthorized DELETE with 401, and enforces IP rate limits", async () => {
    const h = await createTestHarness({
      fetchMirrorProbe: async () =>
        new Response(JSON.stringify({ pubkey_hex: h.keypair.pubkeyHex }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
    });

    const reg = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      {
        url: "https://hub-mirror.example.org",
        operator: "OrbitCommunity",
        region: "CN",
      },
      { "CF-Connecting-IP": "198.51.100.55" },
    );
    assert.equal(reg.status, 201);
    const { id } = reg.json.mirror;
    const manageToken = reg.json.manage_token;

    // Missing Authorization -> 401
    const delNoAuth = await h.req("DELETE", `/api/v1/mirrors/${id}`);
    assert.equal(delNoAuth.status, 401);
    assert.equal(delNoAuth.json.error, "unauthorized");

    // Wrong Authorization -> 401
    const delWrongAuth = await h.req("DELETE", `/api/v1/mirrors/${id}`, undefined, {
      Authorization: "Bearer wrong-manage-token",
    });
    assert.equal(delWrongAuth.status, 401);
    assert.equal(delWrongAuth.json.error, "unauthorized");

    // Valid manage_token -> 200 and mirror removed from /api/v1/mirrors & /servers.json
    const delOk = await h.req("DELETE", `/api/v1/mirrors/${id}`, undefined, {
      Authorization: `Bearer ${manageToken}`,
    });
    assert.equal(delOk.status, 200);
    assert.equal(delOk.json.ok, true);

    const afterDel = await h.req("GET", "/api/v1/mirrors");
    assert.deepEqual(afterDel.json.mirrors, []);
    const serversAfterDel = await h.req("GET", "/servers.json");
    assert.deepEqual(serversAfterDel.json.mirrors, []);

    // Per-IP rate limit (10/hour): 10 attempts allowed, 11th returns 429 with Retry-After.
    const rateIp = "203.0.113.99";
    for (let i = 0; i < 10; i++) {
      const attempt = await h.req(
        "POST",
        "/api/v1/mirrors/register",
        {
          url: `https://mirror-${i}.example.org`,
          operator: `Community ${i}`,
          region: "CN",
        },
        { "CF-Connecting-IP": rateIp },
      );
      assert.equal(attempt.status, 201);
    }
    const eleventh = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      {
        url: "https://mirror-10.example.org",
        operator: "Community 10",
        region: "CN",
      },
      { "CF-Connecting-IP": rateIp },
    );
    assert.equal(eleventh.status, 429);
    assert.equal(eleventh.json.error, "rate_limited");
    assert.ok(Number(eleventh.headers.get("Retry-After")) >= 1);
  });
});

function createMockR2Bucket(entries = {}) {
  const store = new Map(
    Object.entries(entries).map(([k, v]) => [
      k,
      typeof v === "string" ? new TextEncoder().encode(v) : v,
    ]),
  );
  return {
    async head(key) {
      const bytes = store.get(key);
      if (!bytes) return null;
      return { key, size: bytes.byteLength, etag: `"etag-${key}"` };
    },
    async get(key, options) {
      const bytes = store.get(key);
      if (!bytes) return null;
      let slice = bytes;
      if (options?.range) {
        if (options.range.suffix !== undefined) {
          slice = bytes.subarray(Math.max(0, bytes.byteLength - options.range.suffix));
        } else {
          const offset = options.range.offset ?? 0;
          const length = options.range.length ?? bytes.byteLength - offset;
          slice = bytes.subarray(offset, offset + length);
        }
      }
      const stream = new ReadableStream({
        start(controller) {
          controller.enqueue(slice);
          controller.close();
        },
      });
      return {
        key,
        size: bytes.byteLength,
        etag: `"etag-${key}"`,
        body: stream,
        async text() {
          return new TextDecoder().decode(slice);
        },
      };
    },
  };
}

describe("5. Release Distribution (/api/v1/releases, R2 + Range, GitHub streaming proxy) & Web Launcher Assets", () => {
  it("serves default & R2 release manifests with Global and China Mirror URLs", async () => {
    const h = await createTestHarness({
      RELEASE_VERSION: "0.2.0",
      GLOBAL_DL_ORIGIN: "https://dl.dmrun.org",
      CN_DL_ORIGIN: "https://dl-mirror.example.org",
    });

    const defRes = await h.req("GET", "/api/v1/releases");
    assert.equal(defRes.status, 200);
    assert.equal(defRes.json.version, "0.2.0");
    assert.equal(defRes.json.default_mirror, "global");
    const winExe = defRes.json.artifacts.find((a) => a.filename === "DMRun-Client-Setup-x86_64.exe");
    assert.ok(winExe);
    assert.equal(winExe.url, "https://dl.dmrun.org/releases/DMRun-Client-Setup-x86_64.exe");
    assert.equal(winExe.urls.cn, "https://dl-mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe");

    const cnPref = await h.req("GET", "/releases/latest.json?prefer=cn");
    assert.equal(cnPref.status, 200);
    assert.equal(cnPref.json.default_mirror, "cn");
    assert.equal(
      cnPref.json.artifacts[0].url,
      "https://dl-mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe",
    );
  });

  it("preserves and rewrites incremental delta URLs across Global, China Mirror, R2, and GitHub Releases feeds", async () => {
    const winPatchName = "dmrun-client-windows-x86_64-0.1.2-to-0.1.3.dmrpatch";
    const linPatchName = "dmrun-client-linux-x86_64-0.1.2-to-0.1.3.dmrpatch";
    const fromWinSha = "1".repeat(64);
    const toWinSha = "2".repeat(64);
    const patchWinSha = "3".repeat(64);
    const fromLinSha = "4".repeat(64);
    const toLinSha = "5".repeat(64);
    const patchLinSha = "6".repeat(64);

    const rawLatestJson = {
      schema_version: 1,
      version: "0.1.3",
      published_at: "2026-12-10T00:00:00Z",
      release_notes: "Incremental binary delta updates",
      artifacts: [
        {
          id: "windows-setup-x86_64",
          platform: "windows",
          arch: "x86_64",
          format: "exe",
          label: "Windows Installer (.exe)",
          label_zh: "Windows 一键安装程序 (.exe)",
          filename: "DMRun-Client-Setup-x86_64.exe",
          sha256: "a".repeat(64),
          size_bytes: 21_500_000,
        },
        {
          id: "linux-installer-x86_64",
          platform: "linux",
          arch: "x86_64",
          format: "run",
          label: "Linux Universal Installer (.run)",
          label_zh: "Linux 通用一键安装程序 (.run)",
          filename: "dmrun-client-linux-x86_64-installer.run",
          sha256: "b".repeat(64),
          size_bytes: 28_000_000,
        },
      ],
      platforms: {
        "windows-x86_64": {
          deltas: [
            {
              from_version: "0.1.2",
              from_sha256: fromWinSha,
              to_sha256: toWinSha,
              patch_sha256: patchWinSha,
              size: 1_234_567,
              url: `https://upstream.example.com/old/${winPatchName}`,
              format: "dmrpatch-v1",
            },
          ],
        },
        "linux-x86_64": {
          deltas: [
            {
              from_version: "0.1.2",
              from_sha256: fromLinSha,
              to_sha256: toLinSha,
              patch_sha256: patchLinSha,
              size: 987_654,
              url: `https://upstream.example.com/old/${linPatchName}`,
              format: "dmrpatch-v1",
            },
          ],
        },
      },
    };

    const r2 = createMockR2Bucket({
      "releases/latest.json": new TextEncoder().encode(JSON.stringify(rawLatestJson)),
      [`releases/${winPatchName}`]: new TextEncoder().encode("DMRP0001-FAKE-PATCH"),
    });

    const h = await createTestHarness({
      RELEASES_BUCKET: r2,
      GLOBAL_DL_ORIGIN: "https://dl.dmrun.org",
      CN_DL_ORIGIN: "https://dl-mirror.example.org",
    });

    // 1. Global feed rewrites both platform delta URLs and preserves CN fallback URLs
    const globalRes = await h.req("GET", "/api/v1/releases");
    assert.equal(globalRes.status, 200);
    assert.equal(globalRes.json.version, "0.1.3");
    assert.equal(globalRes.json.artifacts.length, 2);
    const gWinDelta = globalRes.json.platforms["windows-x86_64"].deltas[0];
    assert.equal(gWinDelta.from_version, "0.1.2");
    assert.equal(gWinDelta.from_sha256, fromWinSha);
    assert.equal(gWinDelta.to_sha256, toWinSha);
    assert.equal(gWinDelta.patch_sha256, patchWinSha);
    assert.equal(gWinDelta.size, 1_234_567);
    assert.equal(gWinDelta.format, "dmrpatch-v1");
    assert.equal(gWinDelta.url, `https://dl.dmrun.org/releases/${winPatchName}`);
    assert.equal(gWinDelta.urls.global, `https://dl.dmrun.org/releases/${winPatchName}`);
    assert.equal(gWinDelta.urls.cn, `https://dl-mirror.example.org/releases/${winPatchName}`);

    // 2. China mirror preference rewrites primary delta URL to CN origin
    const cnRes = await h.req("GET", "/releases/latest.json?prefer=cn");
    assert.equal(cnRes.status, 200);
    const cnWinDelta = cnRes.json.platforms["windows-x86_64"].deltas[0];
    const cnLinDelta = cnRes.json.platforms["linux-x86_64"].deltas[0];
    assert.equal(cnWinDelta.url, `https://dl-mirror.example.org/releases/${winPatchName}`);
    assert.equal(cnLinDelta.url, `https://dl-mirror.example.org/releases/${linPatchName}`);
    assert.equal(cnLinDelta.urls.global, `https://dl.dmrun.org/releases/${linPatchName}`);

    // 3. Mirror worker rewrites upstream Hub deltas to CN mirror origin seamlessly
    const mirrorCtx = createTestContext();
    const mirrorRes = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/api/v1/releases"),
      {
        UPSTREAM_HUB_ORIGIN: "https://dmrun.org",
        GLOBAL_DL_ORIGIN: "https://dmrun.org",
        CN_DL_ORIGIN: "https://mirror.example.org",
        fetchUpstream: async (url, init) => {
          const req = new Request(String(url), init);
          return worker.fetch(req, h.env, h.ctx);
        },
      },
      mirrorCtx,
    );
    assert.equal(mirrorRes.status, 200);
    const mirrorJson = await mirrorRes.json();
    assert.equal(
      mirrorJson.platforms["windows-x86_64"].deltas[0].url,
      `https://mirror.example.org/releases/${winPatchName}`,
    );
    assert.equal(
      mirrorJson.platforms["windows-x86_64"].deltas[0].urls.global,
      `https://dmrun.org/releases/${winPatchName}`,
    );

    // 4. Direct R2 streaming of `.dmrpatch` asset works with octet-stream attachment headers
    const patchResp = await worker.fetch(
      new Request(`https://dmrun.org/releases/${winPatchName}`),
      h.env,
      h.ctx,
    );
    assert.equal(patchResp.status, 200);
    assert.equal(patchResp.headers.get("Content-Type"), "application/octet-stream");
    assert.equal(await patchResp.text(), "DMRP0001-FAKE-PATCH");

    // 5. GitHub Releases API with `.dmrpatch` + `deltas.json` excludes patch from primary artifacts
    //    and populates `platforms["windows-x86_64"].deltas` with rewritten mirror URLs
    const ghHarness = await createTestHarness({
      GITHUB_RELEASES_REPO: "sernseek/dmrun",
      GLOBAL_DL_ORIGIN: "https://dl.dmrun.org",
      CN_DL_ORIGIN: "https://dl-mirror.example.org",
      fetchReleaseUpstream: async (url) => {
        const u = String(url);
        if (u.endsWith("/releases/latest")) {
          return new Response(
            JSON.stringify({
              tag_name: "v0.1.3",
              published_at: "2026-12-10T00:00:00Z",
              assets: [
                {
                  id: 1,
                  name: "DMRun-Client-Setup-x86_64.exe",
                  size: 21_500_000,
                  url: "https://api.github.com/repos/sernseek/dmrun/releases/assets/1",
                  browser_download_url: "https://github.com/sernseek/dmrun/releases/download/v0.1.3/DMRun-Client-Setup-x86_64.exe",
                  digest: `sha256:${"a".repeat(64)}`,
                },
                {
                  id: 2,
                  name: winPatchName,
                  size: 812_000,
                  url: "https://api.github.com/repos/sernseek/dmrun/releases/assets/2",
                  browser_download_url: `https://github.com/sernseek/dmrun/releases/download/v0.1.3/${winPatchName}`,
                },
                {
                  id: 3,
                  name: "deltas.json",
                  size: 320,
                  url: "https://api.github.com/repos/sernseek/dmrun/releases/assets/3",
                  browser_download_url: "https://github.com/sernseek/dmrun/releases/download/v0.1.3/deltas.json",
                },
              ],
            }),
            { status: 200, headers: { "Content-Type": "application/json" } },
          );
        }
        if (u.endsWith("/deltas.json")) {
          return new Response(
            JSON.stringify({
              deltas: [
                {
                  from_version: "0.1.2",
                  from_sha256: fromWinSha,
                  to_sha256: toWinSha,
                  patch_sha256: patchWinSha,
                  filename: winPatchName,
                  format: "dmrpatch-v1",
                },
              ],
            }),
            { status: 200, headers: { "Content-Type": "application/json" } },
          );
        }
        return new Response("DMRP0001-GH-STREAM", { status: 200 });
      },
    });
    const ghRes = await ghHarness.req("GET", "/api/v1/releases?prefer=cn");
    assert.equal(ghRes.status, 200);
    assert.equal(ghRes.json.artifacts.length, 1);
    assert.equal(ghRes.json.artifacts[0].filename, "DMRun-Client-Setup-x86_64.exe");
    const ghDelta = ghRes.json.platforms["windows-x86_64"].deltas[0];
    assert.equal(ghDelta.size, 812_000);
    assert.equal(ghDelta.url, `https://dl-mirror.example.org/releases/${winPatchName}`);
    assert.equal(ghDelta.urls.global, `https://dl.dmrun.org/releases/${winPatchName}`);
  });

  it("refreshes same-name installers after a release switch without trusting URL cache keys", async (t) => {
    const entries = new Map();
    const url = "https://dmrun.org/releases/setup.exe";
    const previous = Object.getOwnPropertyDescriptor(globalThis, "caches");
    t.after(() => {
      if (previous) Object.defineProperty(globalThis, "caches", previous);
      else delete globalThis.caches;
    });
    globalThis.caches = {
      default: {
        async match(key) { return entries.get(key.url)?.clone(); },
        async put(key, response) { entries.set(key.url, response); },
      },
    };

    let version = 1;
    let downloads = 0;
    const h = await createTestHarness({
      GITHUB_RELEASES_REPO: "sernseek/dmrun",
      fetchReleaseUpstream: async (input) => {
        const release = {
          tag_name: `v${version}.0.0`,
          assets: [{
            name: "setup.exe", id: version, size: 2,
            digest: `sha256:${String(version).repeat(64)}`,
            browser_download_url: `https://cdn.example.org/v${version}/setup.exe`,
          }],
        };
        if (input.endsWith("/releases/latest")) return Response.json(release);
        if (input.includes("/releases?per_page=")) return Response.json([release]);
        assert.equal(input, release.assets[0].browser_download_url);
        downloads++;
        return new Response(`v${version}`);
      },
    });
    async function download(path = url) {
      const response = await worker.fetch(new Request(path), h.env, h.ctx);
      await h.ctx.flush();
      assert.equal(response.status, 200);
      assert.equal(response.headers.get("Cache-Control"), "no-store");
      return response.text();
    }

    assert.equal(await download(), "v1");
    assert.equal(await download(), "v1");
    assert.equal(downloads, 1);
    entries.set(url, new Response("v1")); // Legacy cache from the previous Worker.
    version = 2;
    // Unauthenticated ?fresh=1 must NOT bypass the edge cache (prevents GitHub API quota DoS).
    const unauthFresh = await h.req("GET", "/api/v1/releases?fresh=1");
    assert.equal(unauthFresh.json.version, "1.0.0");
    // Authorized ?fresh=1 refreshes the cached release manifest immediately.
    const refreshed = await h.req("GET", "/api/v1/releases?fresh=1", undefined, {
      Authorization: `Bearer ${h.env.HEARTBEAT_SECRET}`,
    });
    assert.equal(refreshed.json.version, "2.0.0");
    assert.equal(await download(), "v2");
    assert.equal(await download("https://dmrun.org/dl/setup.exe?tag=v1.0.0&id=1"), "v2");
    assert.equal(downloads, 2);
  });

  it("streams binaries from R2 with Range 206 support and from GitHub Releases (public + private GITHUB_TOKEN 302 CDN streaming) with strict asset allowlist", async () => {
    const payloadBytes = new TextEncoder().encode("MZ-DMRUN-INSTALLER-PAYLOAD-0123456789");
    const r2 = createMockR2Bucket({
      "releases/DMRun-Client-Setup-x86_64.exe": payloadBytes,
    });
    const fakeReleaseApi = {
      tag_name: "v0.4.2",
      published_at: "2026-12-09T12:00:00Z",
      body: "### Highlights\n- One-click Hub self-claim\n- Private release streaming",
      assets: [
        {
          id: 1001,
          name: "DMRun-Client-Setup-x86_64.exe",
          size: 42_000_000,
          url: "https://api.github.com/repos/sernseek/dmrun/releases/assets/1001",
          browser_download_url:
            "https://github.com/sernseek/dmrun/releases/download/v0.4.2/DMRun-Client-Setup-x86_64.exe",
          digest: "sha256:" + "a".repeat(64),
        },
        {
          id: 1002,
          name: "dmrun-client-linux-x86_64.tar.gz",
          size: 15,
          url: "https://api.github.com/repos/sernseek/dmrun/releases/assets/1002",
          browser_download_url:
            "https://github.com/sernseek/dmrun/releases/download/v0.4.2/dmrun-client-linux-x86_64.tar.gz",
        },
        {
          id: 1003,
          name: "SHA256SUMS",
          size: 120,
          url: "https://api.github.com/repos/sernseek/dmrun/releases/assets/1003",
          browser_download_url:
            "https://github.com/sernseek/dmrun/releases/download/v0.4.2/SHA256SUMS",
        },
      ],
    };
    const sha256SumsBody = `${"b".repeat(64)}  dmrun-client-linux-x86_64.tar.gz\n`;

    const upstreamCalls = [];
    const h = await createTestHarness({
      RELEASES_BUCKET: r2,
      GITHUB_RELEASES_REPO: "sernseek/dmrun",
      fetchReleaseUpstream: async (url, init) => {
        const u = String(url);
        const hdrs = new Headers(init?.headers);
        upstreamCalls.push({ url: u, headers: hdrs, redirect: init?.redirect });
        if (u === "https://api.github.com/repos/sernseek/dmrun/releases/latest") {
          return new Response(JSON.stringify(fakeReleaseApi), {
            status: 200,
            headers: { "Content-Type": "application/json" },
          });
        }
        if (u.endsWith("/SHA256SUMS")) {
          return new Response(sha256SumsBody, { status: 200 });
        }
        const range = hdrs.get("Range");
        const stream = new ReadableStream({
          start(controller) {
            controller.enqueue(new TextEncoder().encode(range ? "PARTIAL" : "FULL-ZIP-STREAM"));
            controller.close();
          },
        });
        return new Response(stream, {
          status: range ? 206 : 200,
          headers: {
            "Content-Length": range ? "7" : "15",
            ...(range ? { "Content-Range": "bytes 0-6/15" } : {}),
            "Accept-Ranges": "bytes",
          },
        });
      },
    });

    // Dynamic GitHub release manifest with real version, tag, release_notes, sizes & sha256s
    const ghManifest = await h.req("GET", "/api/v1/releases");
    assert.equal(ghManifest.status, 200);
    assert.equal(ghManifest.json.version, "0.4.2");
    assert.equal(ghManifest.json.tag, "v0.4.2");
    assert.equal(ghManifest.json.published_at, "2026-12-09T12:00:00Z");
    assert.ok(ghManifest.json.release_notes.includes("One-click Hub self-claim"));
    const winArt = ghManifest.json.artifacts.find((a) => a.filename === "DMRun-Client-Setup-x86_64.exe");
    const linArt = ghManifest.json.artifacts.find((a) => a.filename === "dmrun-client-linux-x86_64.tar.gz");
    assert.equal(winArt.size_bytes, 42_000_000);
    assert.equal(winArt.sha256, "a".repeat(64));
    assert.equal(linArt.size_bytes, 15);
    assert.equal(linArt.sha256, "b".repeat(64));
    assert.equal(
      ghManifest.json.artifacts.some((a) => a.filename === "SHA256SUMS"),
      false,
      "auxiliary SHA256SUMS file should not clutter primary installer artifacts",
    );

    // R2 full stream
    const r2Full = await worker.fetch(
      new Request("https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe"),
      h.env,
      h.ctx,
    );
    assert.equal(r2Full.status, 200);
    assert.equal(r2Full.headers.get("X-DMRun-Release-Source"), "r2");
    assert.equal(r2Full.headers.get("Cache-Control"), "public, max-age=3600");
    assert.equal(
      r2Full.headers.get("Content-Disposition"),
      'attachment; filename="DMRun-Client-Setup-x86_64.exe"',
    );
    assert.equal(await r2Full.text(), "MZ-DMRUN-INSTALLER-PAYLOAD-0123456789");

    // R2 Range request -> 206 Partial Content
    const r2Range = await worker.fetch(
      new Request("https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe", {
        headers: { Range: "bytes=0-7" },
      }),
      h.env,
      h.ctx,
    );
    assert.equal(r2Range.status, 206);
    assert.equal(r2Range.headers.get("Content-Range"), `bytes 0-7/${payloadBytes.byteLength}`);
    assert.equal(await r2Range.text(), "MZ-DMRUN");

    // Invalid range -> 416
    const r2BadRange = await worker.fetch(
      new Request("https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe", {
        headers: { Range: "bytes=9999-10000" },
      }),
      h.env,
      h.ctx,
    );
    assert.equal(r2BadRange.status, 416);

    // Public GitHub fallback streaming proxy with Range passthrough
    upstreamCalls.length = 0;
    const ghRange = await worker.fetch(
      new Request("https://dmrun.org/dl/dmrun-client-linux-x86_64.tar.gz", {
        headers: { Range: "bytes=0-6" },
      }),
      h.env,
      h.ctx,
    );
    assert.equal(ghRange.status, 206);
    assert.equal(ghRange.headers.get("X-DMRun-Release-Source"), "github");
    assert.equal(ghRange.headers.get("Content-Type"), "application/octet-stream");
    assert.equal(ghRange.headers.get("Cache-Control"), "no-store");
    assert.equal(
      ghRange.headers.get("Content-Disposition"),
      'attachment; filename="dmrun-client-linux-x86_64.tar.gz"',
    );
    assert.equal(await ghRange.text(), "PARTIAL");
    assert.ok(
      upstreamCalls.some(
        (c) =>
          c.url ===
          "https://github.com/sernseek/dmrun/releases/download/v0.4.2/dmrun-client-linux-x86_64.tar.gz",
      ),
    );

    // Path traversal / invalid filename blocked with 400
    const badName = await h.req("GET", "/releases/..secret.exe");
    assert.equal(badName.status, 400);
    assert.equal(badName.json.error, "invalid_filename");

    // Unlisted filename rejected by strict release asset allowlist with 404 (no download fetch!)
    upstreamCalls.length = 0;
    const notFound = await h.req("GET", "/releases/missing.zip");
    assert.equal(notFound.status, 404);
    assert.equal(notFound.json.error, "release_not_found");
    assert.equal(
      upstreamCalls.some((c) => c.url.includes("missing.zip")),
      false,
      "unlisted asset filename must never trigger a download request",
    );

    // Private repo authenticated streaming (GITHUB_TOKEN -> asset API 302 -> signed CDN without Authorization!)
    const privCalls = [];
    const privHarness = await createTestHarness({
      GITHUB_RELEASES_REPO: "sernseek/dmrun",
      GITHUB_TOKEN: "ghp_private_release_secret_token",
      fetchReleaseUpstream: async (url, init) => {
        const u = String(url);
        const hdrs = new Headers(init?.headers);
        privCalls.push({
          url: u,
          auth: hdrs.get("Authorization"),
          accept: hdrs.get("Accept"),
          ua: hdrs.get("User-Agent"),
          range: hdrs.get("Range"),
          redirect: init?.redirect,
        });
        if (u === "https://api.github.com/repos/sernseek/dmrun/releases/latest") {
          assert.equal(hdrs.get("Authorization"), "Bearer ghp_private_release_secret_token");
          assert.equal(hdrs.get("Accept"), "application/vnd.github+json");
          assert.equal(hdrs.get("User-Agent"), "dmrun-cf-hub");
          return new Response(JSON.stringify(fakeReleaseApi), {
            status: 200,
            headers: { "Content-Type": "application/json" },
          });
        }
        if (u === "https://api.github.com/repos/sernseek/dmrun/releases/assets/1003") {
          assert.equal(init?.redirect, "manual");
          return new Response(null, {
            status: 302,
            headers: { Location: "https://objects.githubusercontent.com/signed-sums?sig=xyz" },
          });
        }
        if (u === "https://objects.githubusercontent.com/signed-sums?sig=xyz") {
          assert.equal(hdrs.get("Authorization"), null, "must strip Authorization on signed CDN");
          return new Response(sha256SumsBody, { status: 200 });
        }
        if (u === "https://api.github.com/repos/sernseek/dmrun/releases/assets/1002") {
          assert.equal(hdrs.get("Authorization"), "Bearer ghp_private_release_secret_token");
          assert.equal(hdrs.get("Accept"), "application/octet-stream");
          assert.equal(init?.redirect, "manual");
          return new Response(null, {
            status: 302,
            headers: { Location: "https://objects.githubusercontent.com/signed-tar?token=abc" },
          });
        }
        if (u === "https://objects.githubusercontent.com/signed-tar?token=abc") {
          assert.equal(
            hdrs.get("Authorization"),
            null,
            "signed CDN fetch MUST NOT carry GitHub Authorization header",
          );
          const range = hdrs.get("Range");
          const bodyStream = new ReadableStream({
            start(controller) {
              controller.enqueue(new TextEncoder().encode(range ? "PRIV-RANGE" : "PRIV-FULL-BODY"));
              controller.close();
            },
          });
          return new Response(bodyStream, {
            status: range ? 206 : 200,
            headers: {
              "Content-Length": range ? "10" : "14",
              ...(range ? { "Content-Range": "bytes 0-9/14" } : {}),
              "Accept-Ranges": "bytes",
            },
          });
        }
        return new Response("Unexpected URL " + u, { status: 500 });
      },
    });

    const privDl = await worker.fetch(
      new Request("https://dmrun.org/releases/dmrun-client-linux-x86_64.tar.gz", {
        headers: { Range: "bytes=0-9" },
      }),
      privHarness.env,
      privHarness.ctx,
    );
    assert.equal(privDl.status, 206);
    assert.equal(privDl.headers.get("X-DMRun-Release-Source"), "github-private");
    assert.equal(privDl.headers.get("Content-Type"), "application/octet-stream");
    assert.equal(
      privDl.headers.get("Content-Disposition"),
      'attachment; filename="dmrun-client-linux-x86_64.tar.gz"',
    );
    assert.equal(privDl.headers.get("Cache-Control"), "no-store");
    assert.equal(privDl.headers.get("Access-Control-Allow-Origin"), "*");
    assert.equal(privDl.headers.get("Content-Range"), "bytes 0-9/14");
    assert.equal(await privDl.text(), "PRIV-RANGE");

    const assetApiCall = privCalls.find(
      (c) => c.url === "https://api.github.com/repos/sernseek/dmrun/releases/assets/1002",
    );
    const cdnCall = privCalls.find(
      (c) => c.url === "https://objects.githubusercontent.com/signed-tar?token=abc",
    );
    assert.ok(assetApiCall);
    assert.equal(assetApiCall.redirect, "manual");
    assert.equal(assetApiCall.auth, "Bearer ghp_private_release_secret_token");
    assert.ok(cdnCall);
    assert.equal(cdnCall.auth, null);
    assert.equal(cdnCall.range, "bytes=0-9");
  });

  it("serves Web Launcher ASSETS on / and /assets/*, plus fallback HTML and /launcher-presets.json", async () => {
    // Without ASSETS -> fallback HTML on / and global presets JSON
    const bare = await createTestHarness();
    const landing = await worker.fetch(new Request("https://dmrun.org/"), bare.env, bare.ctx);
    assert.equal(landing.status, 200);
    assert.ok(landing.headers.get("Content-Type")?.includes("text/html"));
    assert.ok((await landing.text()).includes("/api/v1/servers"));

    const presets = await bare.req("GET", "/launcher-presets.json");
    assert.equal(presets.status, 200);
    assert.equal(presets.json.preset_id, "dmrun-global");
    assert.equal(presets.json.download_mirror, "global");
    assert.deepEqual(presets.json.directory_mirrors, [
      "https://dmrun.org/api/v1/servers",
    ]);
    assert.deepEqual(presets.json.download_origins, {
      global: "https://dmrun.org",
      cn: "https://dmrun.org",
    });

    // With ASSETS binding -> serves bundled Web Launcher HTML and assets
    const withAssets = await createTestHarness({
      ASSETS: {
        async fetch(request) {
          const p = new URL(request.url).pathname;
          if (p === "/") {
            return new Response("<html><title>DMRun Web Launcher</title></html>", {
              status: 200,
              headers: { "Content-Type": "text/html; charset=utf-8" },
            });
          }
          if (p === "/assets/launcher.js") {
            return new Response("console.log('dmrun');", {
              status: 200,
              headers: { "Content-Type": "application/javascript" },
            });
          }
          return new Response("Not Found", { status: 404 });
        },
      },
    });
    const rootResp = await worker.fetch(
      new Request("https://dmrun.org/"),
      withAssets.env,
      withAssets.ctx,
    );
    assert.equal(rootResp.status, 200);
    assert.ok((await rootResp.text()).includes("DMRun Web Launcher"));

    const jsResp = await worker.fetch(
      new Request("https://dmrun.org/assets/launcher.js"),
      withAssets.env,
      withAssets.ctx,
    );
    assert.equal(jsResp.status, 200);
    assert.equal(await jsResp.text(), "console.log('dmrun');");
  });
});

describe("6. China Edge Mirror Worker (dmrun-cn-mirror)", () => {
  it("strips /hub prefix, caches read-only Hub APIs, rewrites releases to mirror.example.org, and streams heartbeats, claims & downloads", async () => {
    assert.equal(normalizeMirrorPath("/hub/api/v1/servers"), "/api/v1/servers");
    assert.equal(normalizeMirrorPath("/api/v1/servers"), "/api/v1/servers");
    assert.equal(normalizeMirrorPath("/hub"), "/");

    const hubHarness = await createTestHarness({
      RELEASE_VERSION: "0.3.0",
      GLOBAL_DL_ORIGIN: "https://dmrun.org",
      CN_DL_ORIGIN: "https://mirror.example.org",
      fetchReleaseUpstream: async (url) => {
        if (String(url).includes("api.github.com")) {
          return new Response(
            JSON.stringify({
              tag_name: "v0.3.0",
              published_at: "2026-12-09T00:00:00Z",
              assets: [
                {
                  id: 1,
                  name: "DMRun-Client-Setup-x86_64.exe",
                  size: 22,
                  url: "https://api.github.com/repos/sernseek/dmrun/releases/assets/1",
                  browser_download_url:
                    "https://github.com/sernseek/dmrun/releases/download/v0.3.0/DMRun-Client-Setup-x86_64.exe",
                },
              ],
            }),
            { status: 200, headers: { "Content-Type": "application/json" } },
          );
        }
        return new Response("STREAMED-RELEASE-BYTES", {
          status: 200,
          headers: { "Content-Length": "22", "Accept-Ranges": "bytes" },
        });
      },
      fetchClaimProbe: async () =>
        new Response(JSON.stringify({ name: "Claimed CN Station", players: 0 }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
    });

    const mirrorCtx = createTestContext();
    const mirrorEnv = {
      UPSTREAM_HUB_ORIGIN: "https://dmrun.org",
      UPSTREAM_DL_ORIGIN: "https://dmrun.org",
      GLOBAL_DL_ORIGIN: "https://dmrun.org",
      CN_DL_ORIGIN: "https://mirror.example.org",
      RELEASE_VERSION: "0.3.0",
      fetchUpstream: async (url, init) => {
        if (String(url).endsWith("/releases/DMRun-Client-Setup-x86_64.exe")) {
          assert.equal(init.cache, "no-store");
          assert.equal(init.cf, undefined);
        }
        const req = new Request(String(url), init);
        const res = await worker.fetch(req, hubHarness.env, hubHarness.ctx);
        await hubHarness.ctx.flush();
        return res;
      },
    };

    // 1. Heartbeat transparently proxied through /hub/api/v1/servers/heartbeat to upstream Hub
    const hbResp = await mirrorWorker.fetch(
      new Request("https://hub-mirror.example.org/hub/api/v1/servers/heartbeat", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          Authorization: `Bearer ${hubHarness.env.HEARTBEAT_SECRET}`,
        },
        body: JSON.stringify({
          id: "cn-station-1",
          name: "CN Station 1",
          address: "https://play.station.example.org/",
          players: 33,
          max_players: 100,
        }),
      }),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(hbResp.status, 200);
    assert.equal(hbResp.headers.get("Cache-Control"), "no-store");
    assert.equal((await hbResp.json()).ok, true);

    // 2. Both /hub/api/v1/servers and /api/v1/servers return the registered server with edge SWR headers
    for (const p of ["/hub/api/v1/servers", "/api/v1/servers", "/servers.json"]) {
      const listResp = await mirrorWorker.fetch(
        new Request(`https://hub-mirror.example.org${p}`),
        mirrorEnv,
        mirrorCtx,
      );
      assert.equal(listResp.status, 200);
      assert.equal(listResp.headers.get("X-DMRun-Mirror"), "cn");
      assert.ok(listResp.headers.get("Cache-Control")?.includes("stale-while-revalidate"));
      const body = await listResp.json();
      assert.equal(body.servers.length, 1);
      assert.equal(body.servers[0].id, "cn-station-1");
    }

    // 3. /api/v1/releases rewrites default_mirror & primary artifact URL to mirror.example.org
    const relResp = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/api/v1/releases"),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(relResp.status, 200);
    const manifest = await relResp.json();
    assert.equal(manifest.version, "0.3.0");
    assert.equal(manifest.default_mirror, "cn");
    assert.ok(manifest.artifacts[0].url.startsWith("https://mirror.example.org/releases/"));
    assert.ok(manifest.artifacts[0].urls.global.startsWith("https://dmrun.org/releases/"));

    // 4. Streaming /dl/<file> & /releases/<file> proxy
    const dlResp = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/dl/DMRun-Client-Setup-x86_64.exe"),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(dlResp.status, 200);
    assert.equal(dlResp.headers.get("Cache-Control"), "no-store");
    assert.equal(await dlResp.text(), "STREAMED-RELEASE-BYTES");

    // 5. /launcher-presets.json returns China Mirror unified domain presets
    const presetResp = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/launcher-presets.json"),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(presetResp.status, 200);
    const presets = await presetResp.json();
    assert.equal(presets.preset_id, "dmrun-cn-mirror");
    assert.equal(presets.download_mirror, "cn");
    assert.deepEqual(presets.directory_mirrors, [
      "https://mirror.example.org/api/v1/servers",
      "https://dmrun.org/api/v1/servers",
    ]);

    // 5b. POST /api/v1/servers/claim transparently proxied uncached to upstream Hub
    const claimViaMirror = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/api/v1/servers/claim", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "CF-Connecting-IP": "198.51.100.77",
        },
        body: JSON.stringify({
          id: "claimed-via-cn-mirror",
          name: "Claimed CN Station",
          address: "https://station.example.cn/play/",
          max_players: 80,
        }),
      }),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(claimViaMirror.status, 201);
    assert.equal(claimViaMirror.headers.get("Cache-Control"), "no-store");
    const claimJson = await claimViaMirror.json();
    assert.equal(claimJson.ok, true);
    assert.equal(claimJson.server_id, "claimed-via-cn-mirror");
    assert.match(claimJson.server_token, /^[0-9a-f]{64}$/);

    // 6. Root serves fallback HTML when ASSETS not bound
    const rootResp = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/"),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(rootResp.status, 200);
    assert.ok(rootResp.headers.get("Content-Type")?.includes("text/html"));
  });
});

describe("7. One-Click Hub Self-Claim (POST /api/v1/servers/claim)", () => {
  it("verifies live /status, issues 32-byte hex server_token, allows heartbeats with it, and blocks hijack with 409", async () => {
    const probed = [];
    const h = await createTestHarness({
      fetchClaimProbe: async (url, init) => {
        probed.push({ url: String(url), redirect: init?.redirect, hasSignal: Boolean(init?.signal) });
        return new Response(JSON.stringify({ name: "Starlight Station", players: 3 }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      },
    });

    const claim = await h.req(
      "POST",
      "/api/v1/servers/claim",
      {
        id: "starlight-13",
        name: "Starlight Station",
        address: "https://starlight.example.org/play/",
        tagline: "Zero-config self-claimed server",
        codebase: "tg",
        language: "zh-Hans",
        tags: ["MRP", "CN"],
        max_players: 100,
      },
      { "CF-Connecting-IP": "198.51.100.20" },
    );
    assert.equal(claim.status, 201);
    assert.equal(claim.json.ok, true);
    assert.equal(claim.json.server_id, "starlight-13");
    assert.match(claim.json.server_token, /^[0-9a-f]{64}$/);
    assert.equal(claim.json.verified, true);
    assert.equal(claim.json.expires_at_ms, h.getNow() + 180_000);

    // Confirm probe called GET <address>/status with redirect: "error" & AbortSignal
    assert.equal(probed.length, 1);
    assert.equal(probed[0].url, "https://starlight.example.org/play/status");
    assert.equal(probed[0].redirect, "error");
    assert.equal(probed[0].hasSignal, true);

    // Confirm only SHA-256 hash stored in D1 (never plaintext token)
    const row = h.db.sqlite
      .prepare("SELECT token_hash FROM servers WHERE id = ?1")
      .get("starlight-13");
    assert.equal(row.token_hash, await sha256Hex(claim.json.server_token));
    assert.notEqual(row.token_hash, claim.json.server_token);

    // Immediately listed in /api/v1/servers
    const listed = await h.req("GET", "/api/v1/servers");
    assert.equal(listed.json.servers.length, 1);
    assert.equal(listed.json.servers[0].id, "starlight-13");

    // Subsequent heartbeat with the issued server_token succeeds (no HEARTBEAT_SECRET needed!)
    const hb = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "starlight-13",
        name: "Starlight Station",
        address: "https://starlight.example.org/play/",
        players: 42,
        max_players: 100,
      },
      { Authorization: `Bearer ${claim.json.server_token}` },
    );
    assert.equal(hb.status, 200);
    assert.equal(hb.json.server.players, 42);

    // Re-claiming an already-claimed server ID is rejected with 409 Conflict (hijack protection!)
    const hijack = await h.req(
      "POST",
      "/api/v1/servers/claim",
      {
        id: "starlight-13",
        name: "Hijacked Station",
        address: "https://attacker.example.org/",
      },
      { "CF-Connecting-IP": "198.51.100.21" },
    );
    assert.equal(hijack.status, 409);
    assert.equal(hijack.json.error, "server_id_claimed");
  });

  it("returns 422 server_unreachable when probe fails and supports SKIP_CLAIM_PROBE=1", async () => {
    let failMode = "status503";
    const h = await createTestHarness({
      fetchClaimProbe: async () => {
        if (failMode === "status503") return new Response("down", { status: 503 });
        if (failMode === "badjson") return new Response("<html>not json</html>", { status: 200 });
        if (failMode === "closed") {
          return Response.json({ players: 0, admission_open: false, admission_phase: "booting" });
        }
        throw new Error("connection refused");
      },
    });

    for (const mode of ["status503", "badjson", "network", "closed"]) {
      failMode = mode;
      const res = await h.req(
        "POST",
        "/api/v1/servers/claim",
        {
          id: `unreachable-${mode}`,
          name: "Offline Server",
          address: "https://offline.example.org/",
        },
        { "CF-Connecting-IP": "198.51.100.30" },
      );
      assert.equal(res.status, 422, `mode ${mode} should return 422`);
      assert.equal(res.json.error, "server_unreachable");
      assert.ok(typeof res.json.detail === "string" && res.json.detail.length > 0);
    }
    const listed = await h.req("GET", "/api/v1/servers");
    assert.equal(listed.json.servers.length, 0);

    // With SKIP_CLAIM_PROBE=1, claim succeeds without probing
    let probeRan = false;
    const skipped = await createTestHarness({
      SKIP_CLAIM_PROBE: "1",
      fetchClaimProbe: async () => {
        probeRan = true;
        throw new Error("should not probe");
      },
    });
    const res = await skipped.req("POST", "/api/v1/servers/claim", {
      id: "skip-probe-srv",
      name: "Dev Server",
      address: "http://203.0.113.10:8380/",
    });
    assert.equal(res.status, 201);
    assert.equal(res.json.verified, false);
    assert.equal(probeRan, false);
  });

  it("enforces SSRF address validation and per-IP rate limiting (10/hour)", async () => {
    let probeCalled = false;
    const h = await createTestHarness({
      SKIP_CLAIM_PROBE: "1",
      fetchClaimProbe: async () => {
        probeCalled = true;
        return new Response("{}", { status: 200 });
      },
    });

    const blockedAddresses = [
      "http://localhost:8380/",
      "https://api.localhost/",
      "http://127.0.0.1:8380/",
      "http://127.42.0.1/",
      "http://10.0.0.5:8380/",
      "http://172.16.0.1:8380/",
      "http://172.31.255.254/",
      "http://192.168.1.50:8380/",
      "http://169.254.169.254/latest/meta-data/",
      "http://[::1]:8380/",
      "http://[fc00::1]:8380/",
      "http://[fd12:3456::1]/",
      "http://[fe80::1]/",
      "http://[::ffff:127.0.0.1]/",
      "https://evil.workers.dev/",
      "https://user:pass@play.example.org/",
      "ftp://play.example.org/",
    ];

    for (const addr of blockedAddresses) {
      assert.equal(validateClaimAddress(addr), null, `validateClaimAddress must reject ${addr}`);
      const res = await h.req(
        "POST",
        "/api/v1/servers/claim",
        { id: "ssrf-test", name: "SSRF", address: addr },
        { "CF-Connecting-IP": "203.0.113.50" },
      );
      assert.equal(res.status, 400, `claim must reject ${addr} with 400`);
      assert.equal(res.json.error, "invalid_address");
    }
    assert.equal(probeCalled, false);

    // Public IPv4 and public domain accepted
    assert.ok(validateClaimAddress("http://203.0.113.10:8380/"));
    assert.ok(validateClaimAddress("https://play.station.example.org/play/"));

    // Rate limit: 10 claims/hour per IP allowed, 11th returns 429 + Retry-After
    const ip = "203.0.113.88";
    for (let i = 0; i < 10; i++) {
      const ok = await h.req(
        "POST",
        "/api/v1/servers/claim",
        {
          id: `rate-srv-${i}`,
          name: `Rate Server ${i}`,
          address: `https://srv-${i}.example.org/`,
        },
        { "CF-Connecting-IP": ip },
      );
      assert.equal(ok.status, 201);
    }
    const eleventh = await h.req(
      "POST",
      "/api/v1/servers/claim",
      {
        id: "rate-srv-10",
        name: "Rate Server 10",
        address: "https://srv-10.example.org/",
      },
      { "CF-Connecting-IP": ip },
    );
    assert.equal(eleventh.status, 429);
    assert.equal(eleventh.json.error, "rate_limited");
    assert.ok(Number(eleventh.headers.get("Retry-After")) >= 1);
  });
});

describe("8. Server web_url Declaration & Unmigrated D1 Schema Resilience", () => {
  it("resolves web_url across heartbeat, claim, /api/v1/servers, /servers.json, and byond://-only servers", async () => {
    const h = await createTestHarness({ SKIP_CLAIM_PROBE: "1" });
    const authHeaders = { Authorization: `Bearer ${h.env.HEARTBEAT_SECRET}` };

    // 1. HTTP(S) server without explicit web_url defaults web_url to address
    const hbDefault = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "http-default",
        name: "HTTP Default",
        address: "https://station.example.org/play/",
        players: 10,
      },
      authHeaders,
    );
    assert.equal(hbDefault.status, 200);
    assert.equal(hbDefault.json.server.web_url, "https://station.example.org/play/");

    // 2. HTTP(S) server with explicit custom web_url preserves it
    const hbCustom = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "http-custom-web",
        name: "HTTP Custom Web",
        address: "https://game.example.org/",
        web_url: "https://play.example.org/lobby/",
        players: 15,
      },
      authHeaders,
    );
    assert.equal(hbCustom.status, 200);
    assert.equal(hbCustom.json.server.web_url, "https://play.example.org/lobby/");

    // 3. byond://-only server without web_url returns web_url: null
    const hbByondOnly = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "byond-only",
        name: "Classic DreamDaemon",
        address: "byond://classic.example.org:8382",
        players: 20,
      },
      authHeaders,
    );
    assert.equal(hbByondOnly.status, 200);
    assert.equal(hbByondOnly.json.server.address, "byond://classic.example.org:8382");
    assert.equal(hbByondOnly.json.server.web_url, null);

    // 4. byond:// server WITH explicit web_url advertises its web play endpoint
    const hbByondWithWeb = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "byond-hybrid",
        name: "Hybrid Station",
        address: "byond://hybrid.example.org:8382",
        web_url: "https://hybrid.example.org/play/",
        players: 25,
      },
      authHeaders,
    );
    assert.equal(hbByondWithWeb.status, 200);
    assert.equal(hbByondWithWeb.json.server.web_url, "https://hybrid.example.org/play/");

    // 5. Claim accepts explicit web_url and rejects invalid web_url
    const badClaimWeb = await h.req("POST", "/api/v1/servers/claim", {
      id: "bad-web-claim",
      name: "Bad Web",
      address: "https://valid.example.org/",
      web_url: "javascript:alert(1)",
    });
    assert.equal(badClaimWeb.status, 400);
    assert.equal(badClaimWeb.json.error, "invalid_web_url");

    const badHbWeb = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "bad-web-hb",
        name: "Bad Web HB",
        address: "https://valid.example.org/",
        web_url: "byond://not-http.example.org:8382",
      },
      authHeaders,
    );
    assert.equal(badHbWeb.status, 400);
    assert.equal(badHbWeb.json.error, "invalid_web_url");

    const claimOk = await h.req("POST", "/api/v1/servers/claim", {
      id: "claimed-web-srv",
      name: "Claimed Web Station",
      address: "https://api.claimed.example.org/",
      web_url: "https://play.claimed.example.org/",
      players: 30,
    });
    assert.equal(claimOk.status, 201);
    assert.equal(claimOk.json.web_url, "https://play.claimed.example.org/");

    // Verify both /api/v1/servers and /servers.json return exact web_url values
    for (const path of ["/api/v1/servers", "/servers.json"]) {
      const resp = await h.req("GET", path);
      assert.equal(resp.status, 200);
      const byId = new Map(resp.json.servers.map((s) => [s.id, s]));
      assert.equal(byId.get("http-default").web_url, "https://station.example.org/play/");
      assert.equal(byId.get("http-custom-web").web_url, "https://play.example.org/lobby/");
      assert.equal(byId.get("byond-only").web_url, null);
      assert.equal(byId.get("byond-hybrid").web_url, "https://hybrid.example.org/play/");
      assert.equal(byId.get("claimed-web-srv").web_url, "https://play.claimed.example.org/");
    }
  });

  it("handles legacy D1 servers tables missing web_url gracefully without 500s", async () => {
    // Build a legacy SQLite DB whose `servers` table omits `web_url` (pre-migration D1 state).
    const legacySchema = SCHEMA_SQL.replace(/^\s*web_url TEXT,\r?\n/m, "");
    assert.ok(!legacySchema.includes("web_url TEXT,"), "legacy test schema must omit web_url column");

    function createLegacyD1(blockAlterTable) {
      const sqlite = new DatabaseSync(":memory:");
      sqlite.exec(legacySchema);
      function makeStatement(query, boundValues = []) {
        return {
          bind(...values) {
            return makeStatement(query, values);
          },
          async first(colName) {
            const row = sqlite.prepare(query).get(...boundValues);
            if (!row) return null;
            const plain = { ...row };
            return colName !== undefined ? (colName in plain ? plain[colName] : null) : plain;
          },
          async all() {
            const rows = sqlite.prepare(query).all(...boundValues).map((r) => ({ ...r }));
            return { results: rows, success: true, meta: { rows_read: rows.length } };
          },
          async run() {
            if (blockAlterTable && /^\s*ALTER\s+TABLE/i.test(query)) {
              throw new Error("ALTER TABLE blocked in restricted test DB");
            }
            const info = sqlite.prepare(query).run(...boundValues);
            return {
              results: [],
              success: true,
              meta: {
                changes: Number(info.changes ?? 0),
                last_row_id: Number(info.lastInsertRowid ?? 0),
              },
            };
          },
        };
      }
      return { sqlite, prepare: (q) => makeStatement(q) };
    }

    // Case A: Restricted DB where ALTER TABLE fails -> SELECT, heartbeat, and claim still succeed cleanly!
    const restrictedDb = createLegacyD1(true);
    const hRestricted = await createTestHarness({ DB: restrictedDb, SKIP_CLAIM_PROBE: "1" });
    const listEmpty = await hRestricted.req("GET", "/api/v1/servers");
    assert.equal(listEmpty.status, 200);
    assert.deepEqual(listEmpty.json.servers, []);

    const hbRestricted = await hRestricted.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "legacy-db-srv",
        name: "Legacy DB Server",
        address: "https://legacy.example.org/play/",
      },
      { Authorization: `Bearer ${hRestricted.env.HEARTBEAT_SECRET}` },
    );
    assert.equal(hbRestricted.status, 200);
    assert.equal(hbRestricted.json.server.web_url, "https://legacy.example.org/play/");

    const claimRestricted = await hRestricted.req("POST", "/api/v1/servers/claim", {
      id: "legacy-db-claim",
      name: "Legacy DB Claim",
      address: "https://legacy-claim.example.org/",
    });
    assert.equal(claimRestricted.status, 201);

    const listRestricted = await hRestricted.req("GET", "/api/v1/servers");
    assert.equal(listRestricted.status, 200);
    assert.equal(listRestricted.json.servers.length, 2);
    assert.equal(
      listRestricted.json.servers.find((s) => s.id === "legacy-db-srv").web_url,
      "https://legacy.example.org/play/",
    );

    // Case B: Standard D1 where lazy ALTER TABLE succeeds -> column is auto-added and explicit web_url persists!
    const autoMigrateDb = createLegacyD1(false);
    const hMigrate = await createTestHarness({ DB: autoMigrateDb, SKIP_CLAIM_PROBE: "1" });
    const hbMigrated = await hMigrate.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "migrated-srv",
        name: "Migrated Station",
        address: "byond://migrated.example.org:8382",
        web_url: "https://migrated.example.org/play/",
      },
      { Authorization: `Bearer ${hMigrate.env.HEARTBEAT_SECRET}` },
    );
    assert.equal(hbMigrated.status, 200);
    assert.equal(hbMigrated.json.server.web_url, "https://migrated.example.org/play/");

    const listMigrated = await hMigrate.req("GET", "/api/v1/servers");
    assert.equal(listMigrated.status, 200);
    assert.equal(listMigrated.json.servers[0].web_url, "https://migrated.example.org/play/");
  });
});

describe("9. Ed25519 Signed Release Manifests (dmrrel1) & Mirror Signature Preservation", () => {
  it("builds exact canonical dmrrel1 signing input with ASCII filename sorting and lowercased digests", () => {
    const winSha = "A".repeat(64);
    const linSha = "B".repeat(64);
    const fromSha = "1".repeat(64);
    const toSha = "2".repeat(64);
    const patchSha = "C".repeat(64);
    const delta2PatchSha = "D".repeat(64);

    // Intentionally unsorted input; uppercase 'D' precedes lowercase 'd' in ASCII code-point order!
    const canonical = buildCanonicalReleaseSigningInput({
      iss: "https://dmrun.org",
      version: "0.2.0",
      artifacts: [
        { filename: "dmrun-client-linux-x86_64.run", sha256: linSha, size_bytes: 28_000_000 },
        { filename: "DMRun-Client-Setup-x86_64.exe", sha256: winSha, size_bytes: 21_500_000 },
        { filename: "ignored-without-sha.zip", sha256: "", size_bytes: 123 },
      ],
      deltas: [
        {
          filename: "z-delta.dmrpatch",
          from_sha256: fromSha,
          to_sha256: toSha,
          patch_sha256: delta2PatchSha,
          size: 42_000,
        },
        {
          filename: "A-delta.dmrpatch",
          from_sha256: fromSha,
          to_sha256: toSha,
          patch_sha256: patchSha,
          size_bytes: 99_000,
        },
      ],
    });

    assert.equal(
      canonical,
      [
        "dmrrel1",
        "iss=https://dmrun.org",
        "version=0.2.0",
        `artifact=DMRun-Client-Setup-x86_64.exe|${"a".repeat(64)}|21500000`,
        `artifact=dmrun-client-linux-x86_64.run|${"b".repeat(64)}|28000000`,
        `delta=A-delta.dmrpatch|${fromSha}|${toSha}|${"c".repeat(64)}|99000`,
        `delta=z-delta.dmrpatch|${fromSha}|${toSha}|${"d".repeat(64)}|42000`,
      ].join("\n"),
    );
    assert.ok(!canonical.endsWith("\n"), "canonical input must not have trailing newline");
  });

  it("signs /api/v1/releases with Ed25519 dmrrel1, preserves signature across mirror URL rewrites, and rejects tampering", async () => {
    const winPatchName = "dmrun-client-windows-x86_64-0.1.2-to-0.1.3.dmrpatch";
    const winSha = "a".repeat(64);
    const linSha = "b".repeat(64);
    const fromSha = "1".repeat(64);
    const toSha = "2".repeat(64);
    const patchSha = "3".repeat(64);

    const rawLatestJson = {
      schema_version: 1,
      version: "0.1.3",
      published_at: "2026-12-10T00:00:00Z",
      artifacts: [
        {
          id: "linux-installer-x86_64",
          platform: "linux",
          arch: "x86_64",
          format: "run",
          label: "Linux Universal Installer (.run)",
          label_zh: "Linux 通用一键安装程序 (.run)",
          filename: "dmrun-client-linux-x86_64-installer.run",
          sha256: linSha,
          size_bytes: 28_000_000,
        },
        {
          id: "windows-setup-x86_64",
          platform: "windows",
          arch: "x86_64",
          format: "exe",
          label: "Windows Installer (.exe)",
          label_zh: "Windows 一键安装程序 (.exe)",
          filename: "DMRun-Client-Setup-x86_64.exe",
          sha256: winSha,
          size_bytes: 21_500_000,
        },
      ],
      platforms: {
        "windows-x86_64": {
          deltas: [
            {
              from_version: "0.1.2",
              from_sha256: fromSha,
              to_sha256: toSha,
              patch_sha256: patchSha,
              size: 1_234_567,
              filename: winPatchName,
              format: "dmrpatch-v1",
            },
          ],
        },
      },
    };

    const r2 = createMockR2Bucket({
      "releases/latest.json": new TextEncoder().encode(JSON.stringify(rawLatestJson)),
    });

    const h = await createTestHarness({
      RELEASES_BUCKET: r2,
      HUB_ISSUER: "https://dmrun.org",
      HUB_KEY_ID: "dmrun-hub-1",
      GLOBAL_DL_ORIGIN: "https://dmrun.org",
      CN_DL_ORIGIN: "https://mirror.example.org",
    });

    // 1. Hub signs manifest automatically when HUB_SIGNING_KEY_PKCS8_B64 is set and all artifacts have SHA-256 digests.
    const hubRes = await h.req("GET", "/api/v1/releases");
    assert.equal(hubRes.status, 200);
    const hubManifest = hubRes.json;
    assert.ok(hubManifest.signature, "signed manifest must include signature object");
    assert.equal(hubManifest.signature.alg, "Ed25519");
    assert.equal(hubManifest.signature.schema, "dmrrel1");
    assert.equal(hubManifest.signature.iss, "https://dmrun.org");
    assert.equal(hubManifest.signature.kid, "dmrun-hub-1");
    assert.equal(base64UrlDecodeStrict(hubManifest.signature.sig).byteLength, 64);

    // Verify with Web Crypto helper & cross-verify with Node OpenSSL Ed25519 (matching Rust ring/ed25519-dalek).
    const verifiedHub = await verifyReleaseManifestSignature(hubManifest, h.keypair.pubkeyHex, {
      expectedIssuer: "https://dmrun.org",
      expectedKid: "dmrun-hub-1",
    });
    assert.equal(verifiedHub.valid, true);
    const spkiPrefix = Buffer.from("302a300506032b6570032100", "hex");
    const spkiDer = Buffer.concat([spkiPrefix, Buffer.from(h.keypair.pubkeyHex, "hex")]);
    const opensslPubKey = nodeCrypto.createPublicKey({ key: spkiDer, format: "der", type: "spki" });
    assert.equal(
      nodeCrypto.verify(
        null,
        Buffer.from(verifiedHub.signingInput, "utf8"),
        opensslPubKey,
        Buffer.from(base64UrlDecodeStrict(hubManifest.signature.sig)),
      ),
      true,
    );

    // 2. Placeholder default catalog (empty sha256) is NOT signed.
    const bareHarness = await createTestHarness({
      HUB_ISSUER: "https://dmrun.org",
      RELEASE_VERSION: "0.9.0",
    });
    const bareRes = await bareHarness.req("GET", "/api/v1/releases");
    assert.equal(bareRes.status, 200);
    assert.equal(bareRes.json.signature, undefined);

    // 3. China Mirror Worker rewrites URLs to mirror origin while preserving exact dmrun.org signature,
    //    and signature verification STILL passes!
    const mirrorCtx = createTestContext();
    const mirrorRes = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/api/v1/releases"),
      {
        UPSTREAM_HUB_ORIGIN: "https://dmrun.org",
        GLOBAL_DL_ORIGIN: "https://dmrun.org",
        CN_DL_ORIGIN: "https://mirror.example.org",
        fetchUpstream: async (url, init) => worker.fetch(new Request(String(url), init), h.env, h.ctx),
      },
      mirrorCtx,
    );
    assert.equal(mirrorRes.status, 200);
    const mirrorManifest = await mirrorRes.json();
    assert.equal(mirrorManifest.default_mirror, "cn");
    assert.equal(
      mirrorManifest.artifacts.find((a) => a.filename === "DMRun-Client-Setup-x86_64.exe").url,
      "https://mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe",
    );
    assert.equal(
      mirrorManifest.platforms["windows-x86_64"].deltas[0].url,
      `https://mirror.example.org/releases/${winPatchName}`,
    );
    assert.deepEqual(mirrorManifest.signature, hubManifest.signature);

    const verifiedMirror = await verifyReleaseManifestSignature(mirrorManifest, h.keypair.publicKey, {
      expectedIssuer: "https://dmrun.org",
    });
    assert.equal(verifiedMirror.valid, true);

    // 4. Community mirror without explicit CN_DL_ORIGIN rewrites URLs to its own request origin
    //    and STILL preserves the valid dmrun.org signature!
    const communityRes = await mirrorWorker.fetch(
      new Request("https://mirror.community-ss13.cn/api/v1/releases"),
      {
        UPSTREAM_HUB_ORIGIN: "https://dmrun.org",
        GLOBAL_DL_ORIGIN: "https://dmrun.org",
        fetchUpstream: async (url, init) => worker.fetch(new Request(String(url), init), h.env, h.ctx),
      },
      createTestContext(),
    );
    assert.equal(communityRes.status, 200);
    const communityManifest = await communityRes.json();
    assert.equal(
      communityManifest.artifacts.find((a) => a.filename === "DMRun-Client-Setup-x86_64.exe").url,
      "https://mirror.community-ss13.cn/releases/DMRun-Client-Setup-x86_64.exe",
    );
    assert.equal(communityManifest.mirrors.cn.baseUrl, "https://mirror.community-ss13.cn");
    assert.deepEqual(communityManifest.signature, hubManifest.signature);
    const verifiedCommunity = await verifyReleaseManifestSignature(
      communityManifest,
      h.keypair.pubkeyBase64Url,
    );
    assert.equal(verifiedCommunity.valid, true);

    // 5. Tampering with artifact sha256, size_bytes, delta patch_sha256, or version fails verification!
    const tamperedSha = structuredClone(mirrorManifest);
    tamperedSha.artifacts[0].sha256 = "f".repeat(64);
    const resTamperedSha = await verifyReleaseManifestSignature(tamperedSha, h.keypair.pubkeyHex);
    assert.equal(resTamperedSha.valid, false);
    assert.equal(resTamperedSha.error, "invalid_signature");

    const tamperedVersion = structuredClone(mirrorManifest);
    tamperedVersion.version = "0.1.4";
    const resTamperedVersion = await verifyReleaseManifestSignature(
      tamperedVersion,
      h.keypair.pubkeyHex,
    );
    assert.equal(resTamperedVersion.valid, false);
    assert.equal(resTamperedVersion.error, "invalid_signature");

    const tamperedDelta = structuredClone(mirrorManifest);
    tamperedDelta.deltas[0].patch_sha256 = "e".repeat(64);
    tamperedDelta.platforms["windows-x86_64"].deltas[0].patch_sha256 = "e".repeat(64);
    const resTamperedDelta = await verifyReleaseManifestSignature(
      tamperedDelta,
      h.keypair.pubkeyHex,
    );
    assert.equal(resTamperedDelta.valid, false);
    assert.equal(resTamperedDelta.error, "invalid_signature");

    // Wrong key & issuer mismatch rejected.
    const otherKey = await generateEd25519KeyPair("other-key");
    const wrongKeyRes = await verifyReleaseManifestSignature(mirrorManifest, otherKey.pubkeyHex);
    assert.equal(wrongKeyRes.valid, false);
    assert.equal(wrongKeyRes.error, "invalid_signature");

    const wrongIssRes = await verifyReleaseManifestSignature(mirrorManifest, h.keypair.pubkeyHex, {
      expectedIssuer: "https://evil.example.org",
    });
    assert.equal(wrongIssRes.valid, false);
    assert.equal(wrongIssRes.error, "issuer_mismatch");

    // 6. Pre-signed R2 manifest keeps its original signature unchanged even when Hub has a different key.
    const preSig = await signReleaseManifest(
      {
        version: rawLatestJson.version,
        artifacts: rawLatestJson.artifacts,
        platforms: rawLatestJson.platforms,
      },
      otherKey.privateKey,
      { iss: "https://dmrun.org", kid: "release-ci-1" },
    );
    const preSignedR2 = createMockR2Bucket({
      "releases/latest.json": new TextEncoder().encode(
        JSON.stringify({ ...rawLatestJson, signature: preSig }),
      ),
    });
    const preSignedHarness = await createTestHarness({
      RELEASES_BUCKET: preSignedR2,
      HUB_ISSUER: "https://dmrun.org",
      HUB_KEY_ID: "dmrun-hub-1",
    });
    const preSignedRes = await preSignedHarness.req("GET", "/api/v1/releases");
    assert.equal(preSignedRes.status, 200);
    assert.deepEqual(preSignedRes.json.signature, preSig);
    assert.equal(
      (await verifyReleaseManifestSignature(preSignedRes.json, otherKey.pubkeyHex)).valid,
      true,
    );
  });
});

describe("10. BYOND One-Click Login, Fallback Code Redeem, Account Claim/Link & Bind DMRun", () => {
  const BYOND_AUTH_URL = "byond://auth.dmrun.org:8382";
  const BYOND_VERIFIER_SECRET = "byond-verifier-secret-2026";
  const MIRROR_FORWARD_SECRET = "trusted-cn-mirror-forward-secret-2026";

  async function registerEmailUser(h, email, key, password = "StrongPassword!123") {
    const send = await h.req("POST", "/api/v1/auth/send-code", { email, purpose: "register" });
    assert.equal(send.status, 200);
    const reg = await h.req("POST", "/api/v1/auth/register", {
      email,
      key,
      password,
      code: send.json.dev_code,
    });
    assert.equal(reg.status, 201);
    return reg.json;
  }

  it("exposes GET /api/v1/auth/config and gates BYOND endpoints when unconfigured", async () => {
    const hDisabled = await createTestHarness({
      ALLOW_DEV_CODES: "0",
    });
    const cfgDisabled = await hDisabled.req("GET", "/api/v1/auth/config");
    assert.equal(cfgDisabled.status, 200);
    assert.equal(cfgDisabled.headers.get("Cache-Control"), "no-store");
    assert.deepEqual(cfgDisabled.json, {
      issuer: "https://hub.dmrun.org",
      ckey_namespace_suffix: "@dmrun",
      byond_one_click_enabled: false,
      byond_url: null,
      mail_enabled: false,
      external_providers: [],
    });

    const startUnavailable = await hDisabled.req("POST", "/api/v1/auth/byond/start", {});
    assert.equal(startUnavailable.status, 503);
    assert.equal(startUnavailable.json.error, "byond_auth_unavailable");

    const completeUnconfigured = await hDisabled.req("POST", "/api/v1/auth/byond/complete", {
      byond_key: "Alice",
      byond_ckey: "alice",
      peer_ip: "203.0.113.42",
      hub_verified: true,
    });
    assert.equal(completeUnconfigured.status, 503);
    assert.equal(completeUnconfigured.json.error, "byond_verifier_unconfigured");

    const hEnabled = await createTestHarness({
      BYOND_AUTH_URL,
      BYOND_VERIFIER_SECRET,
      ALLOW_DEV_CODES: "1",
    });
    const cfgEnabled = await hEnabled.req("GET", "/api/v1/auth/config");
    assert.equal(cfgEnabled.status, 200);
    assert.deepEqual(cfgEnabled.json, {
      issuer: "https://hub.dmrun.org",
      ckey_namespace_suffix: "@dmrun",
      byond_one_click_enabled: true,
      byond_url: BYOND_AUTH_URL,
      mail_enabled: true,
      external_providers: [],
    });

    const wrongSecret = await hEnabled.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "Alice",
        byond_ckey: "alice",
        peer_ip: "203.0.113.42",
        hub_verified: true,
      },
      { Authorization: "Bearer wrong-secret" },
    );
    assert.equal(wrongSecret.status, 401);
    assert.equal(wrongSecret.json.error, "unauthorized");
  });

  it("completes full BYOND One-Click Login (start -> complete -> poll) with IPv4-mapped IPv6 matching and single consumption", async () => {
    const h = await createTestHarness({
      BYOND_AUTH_URL,
      BYOND_VERIFIER_SECRET,
    });

    // Empty body defaults to mode="login".
    const startReq = new Request("https://hub.dmrun.org/api/v1/auth/byond/start", {
      method: "POST",
      headers: { "CF-Connecting-IP": "203.0.113.42" },
    });
    const startResp = await worker.fetch(startReq, h.env, h.ctx);
    assert.equal(startResp.status, 200);
    const startJson = await startResp.json();
    assert.equal(startJson.ok, true);
    assert.equal(startJson.mode, "login");
    assert.equal(startJson.byond_url, BYOND_AUTH_URL);
    assert.equal(startJson.expires_in, 300);
    assert.match(startJson.session_id, /^[0-9a-f]{32}$/);

    // Invalid session_id format -> 400
    const badPoll = await h.req("GET", "/api/v1/auth/byond/poll?session_id=not-hex");
    assert.equal(badPoll.status, 400);
    assert.equal(badPoll.json.error, "invalid_session");

    // Pending before DreamSeeker connects
    const pendingPoll = await h.req("GET", `/api/v1/auth/byond/poll?session_id=${startJson.session_id}`);
    assert.equal(pendingPoll.status, 200);
    assert.deepEqual(pendingPoll.json, { status: "pending" });

    // Reject unverified or invalid BYOND identities on /complete
    const unverified = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "Alice",
        byond_ckey: "alice",
        peer_ip: "::ffff:203.0.113.42",
        hub_verified: false,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(unverified.status, 400);

    const guestIdentity = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "Guest-999",
        byond_ckey: "guest999",
        peer_ip: "::ffff:203.0.113.42",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(guestIdentity.status, 400);

    // Complete with IPv4-mapped IPv6 matching browser IPv4
    const complete = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "Alice",
        byond_ckey: "alice",
        peer_ip: "::ffff:203.0.113.42",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(complete.status, 200);
    assert.equal(complete.json.ok, true);
    assert.equal(complete.json.matched, true);
    assert.equal(complete.json.conflict, false);
    assert.match(complete.json.fallback_code, /^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{4}-[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{4}$/);
    assert.ok(complete.json.message.includes("Alice"));

    // Poll consumes verified session and returns signed dmrp1 Passport
    const verifiedPoll = await h.req("GET", `/api/v1/auth/byond/poll?session_id=${startJson.session_id}`);
    assert.equal(verifiedPoll.status, 200);
    assert.equal(verifiedPoll.json.status, "verified");
    assert.equal(verifiedPoll.json.ok, true);
    assert.ok(verifiedPoll.json.passport.startsWith("dmrp1."));
    assert.equal(verifiedPoll.json.user.key, "Alice");
    assert.equal(verifiedPoll.json.user.ckey, "alice");
    assert.equal(verifiedPoll.json.user.email, null);
    assert.equal(verifiedPoll.json.user.email_verified, false);
    assert.equal(verifiedPoll.json.user.byond_verified, true);
    assert.equal(verifiedPoll.json.user.byond_ckey, "alice");
    assert.equal(verifiedPoll.json.user.byond_display_key, "Alice");
    assert.equal(verifiedPoll.json.user.has_dmrun_account, false);
    assert.equal(verifiedPoll.json.claims.byond_verified, true);
    assert.equal(verifiedPoll.json.claims.byond_ckey, "alice");
    assert.equal(verifiedPoll.json.claims.byond_display_key, "Alice");
    assert.equal(verifiedPoll.json.claims.has_dmrun_account, false);
    assert.equal(verifiedPoll.json.claims.namespace, "dmrun");

    // Offline & online verification succeed with preserved claims
    const offline = await verifyPassport(verifiedPoll.json.passport, h.keypair.pubkeyHex, {
      nowSecs: Math.floor(h.getNow() / 1000),
      expectedIssuer: "https://hub.dmrun.org",
    });
    assert.equal(offline.valid, true);
    assert.equal(offline.claims.byond_verified, true);
    assert.equal(offline.claims.byond_display_key, "Alice");
    assert.equal(offline.claims.has_dmrun_account, false);

    const online = await h.req("POST", "/api/v1/auth/verify", {
      passport: verifiedPoll.json.passport,
    });
    assert.equal(online.status, 200);
    assert.equal(online.json.valid, true);
    assert.deepEqual(online.json.claims, verifiedPoll.json.claims);

    // Re-polling consumed session returns { status: "expired" }
    const replayPoll = await h.req("GET", `/api/v1/auth/byond/poll?session_id=${startJson.session_id}`);
    assert.equal(replayPoll.status, 200);
    assert.deepEqual(replayPoll.json, { status: "expired" });

    // Second BYOND login reuses the exact same user id
    h.advanceMs(5_000);
    const start2 = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      { "CF-Connecting-IP": "203.0.113.42" },
    );
    assert.equal(start2.status, 200);
    const complete2 = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "ALICE",
        byond_ckey: "alice",
        peer_ip: "203.0.113.42",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(complete2.status, 200);
    const poll2 = await h.req("GET", `/api/v1/auth/byond/poll?session_id=${start2.json.session_id}`);
    assert.equal(poll2.status, 200);
    assert.equal(poll2.json.user.id, verifiedPoll.json.user.id);
    assert.equal(poll2.json.user.byond_display_key, "ALICE");

    // Pending session expires after 300s
    const startExp = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      { "CF-Connecting-IP": "203.0.113.42" },
    );
    assert.equal(startExp.status, 200);
    h.advanceMs(300_001);
    const expiredPoll = await h.req(
      "GET",
      `/api/v1/auth/byond/poll?session_id=${startExp.json.session_id}`,
    );
    assert.equal(expiredPoll.status, 200);
    assert.deepEqual(expiredPoll.json, { status: "expired" });
  });

  it("allows pure DMRun 'Alice' and BYOND 'Alice' to coexist cleanly, and lets BYOND 'Alice' bind a DMRun account with distinct handle", async () => {
    const h = await createTestHarness({
      BYOND_AUTH_URL,
      BYOND_VERIFIER_SECRET,
    });

    // 1. Pure DMRun account claims handle "Alice" (ckey = "alice")
    const dmrunAlice = await registerEmailUser(h, "alice-dmrun@example.com", "Alice");
    assert.equal(dmrunAlice.user.ckey, "alice");
    assert.equal(dmrunAlice.user.has_dmrun_account, true);
    assert.equal(dmrunAlice.user.byond_verified, false);
    assert.equal(dmrunAlice.user.byond_ckey, undefined);

    // 2. Separate BYOND player "Alice" (byond_ckey = "alice") logs in with ZERO collision!
    const start = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      { "CF-Connecting-IP": "198.51.100.20" },
    );
    assert.equal(start.status, 200);
    const comp = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "Alice",
        byond_ckey: "alice",
        peer_ip: "198.51.100.20",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(comp.status, 200);
    const polled = await h.req("GET", `/api/v1/auth/byond/poll?session_id=${start.json.session_id}`);
    assert.equal(polled.status, 200);
    assert.equal(polled.json.status, "verified");
    assert.notEqual(polled.json.user.id, dmrunAlice.user.id);
    assert.equal(polled.json.user.byond_ckey, "alice");
    assert.equal(polled.json.user.byond_verified, true);
    assert.equal(polled.json.user.has_dmrun_account, false);

    // Verify D1 row has ckey = NULL and password_hash = NULL for BYOND-only account
    const rawByondRow = h.db.sqlite
      .prepare("SELECT email, ckey, password_hash, byond_ckey FROM users WHERE id = ?1")
      .get(polled.json.user.id);
    assert.equal(rawByondRow.email, null);
    assert.equal(rawByondRow.ckey, null);
    assert.equal(rawByondRow.password_hash, null);
    assert.equal(rawByondRow.byond_ckey, "alice");

    // Nullable password_hash on a user row still fails password login cleanly with 401
    h.db.sqlite
      .prepare(
        `INSERT INTO users (id, email, ckey, display_key, password_hash, email_verified, byond_ckey, byond_display_key, created_at_ms)
         VALUES ('null-pw-user', 'nullpw@example.com', NULL, 'NullPw', NULL, 0, 'nullpwbyond', 'NullPw', ?1)`,
      )
      .run(h.getNow());
    const nullPwLogin = await h.req("POST", "/api/v1/auth/login", {
      email: "nullpw@example.com",
      password: "AnyPassword!123",
    });
    assert.equal(nullPwLogin.status, 401);
    assert.equal(nullPwLogin.json.error, "invalid_credentials");

    // 3. BYOND Alice sends a "bind" email verification code (also verify Resend subject template)
    const bindSend = await h.req("POST", "/api/v1/auth/send-code", {
      email: "alice-byond@example.com",
      purpose: "bind",
    });
    assert.equal(bindSend.status, 200);
    const bindCode = bindSend.json.dev_code;
    assert.match(bindCode, /^[0-9]{6}$/);

    // Trying to bind with default key ("Alice") hits 409 ckey_taken because pure DMRun Alice owns ckey="alice"
    const collideBind = await h.req(
      "POST",
      "/api/v1/auth/byond/bind-dmrun",
      {
        email: "alice-byond@example.com",
        code: bindCode,
        password: "ByondStrongPassword!123",
      },
      { Authorization: `Bearer ${polled.json.passport}` },
    );
    assert.equal(collideBind.status, 409);
    assert.equal(collideBind.json.error, "ckey_taken");

    // Retrying with a distinct DMRun handle "AliceCN" succeeds using the SAME unconsumed code,
    // while keeping byond_ckey="alice" and byond_verified=true!
    const okBind = await h.req(
      "POST",
      "/api/v1/auth/byond/bind-dmrun",
      {
        email: "alice-byond@example.com",
        code: bindCode,
        password: "ByondStrongPassword!123",
        key: "AliceCN",
      },
      { Authorization: `Bearer ${polled.json.passport}` },
    );
    assert.equal(okBind.status, 200);
    assert.equal(okBind.json.ok, true);
    assert.equal(okBind.json.user.id, polled.json.user.id);
    assert.equal(okBind.json.user.key, "AliceCN");
    assert.equal(okBind.json.user.ckey, "alicecn");
    assert.equal(okBind.json.user.email, "alice-byond@example.com");
    assert.equal(okBind.json.user.email_verified, true);
    assert.equal(okBind.json.user.has_dmrun_account, true);
    assert.equal(okBind.json.user.byond_verified, true);
    assert.equal(okBind.json.user.byond_ckey, "alice");
    assert.equal(okBind.json.user.byond_display_key, "Alice");
    assert.equal(okBind.json.claims.has_dmrun_account, true);
    assert.equal(okBind.json.claims.byond_verified, true);
    assert.equal(okBind.json.claims.byond_ckey, "alice");
    assert.equal(okBind.json.claims.byond_display_key, "Alice");

    // Re-binding already bound account returns 409 dmrun_already_bound
    const rebind = await h.req(
      "POST",
      "/api/v1/auth/byond/bind-dmrun",
      {
        email: "another@example.com",
        code: "123456",
        password: "AnotherPassword!123",
      },
      { Authorization: `Bearer ${okBind.json.passport}` },
    );
    assert.equal(rebind.status, 409);
    assert.equal(rebind.json.error, "dmrun_already_bound");

    // 4. Logging in via email/password STILL preserves byond_verified: true & byond_ckey: "alice"!
    const pwLogin = await h.req("POST", "/api/v1/auth/login", {
      email: "alice-byond@example.com",
      password: "ByondStrongPassword!123",
    });
    assert.equal(pwLogin.status, 200);
    assert.equal(pwLogin.json.user.ckey, "alicecn");
    assert.equal(pwLogin.json.user.has_dmrun_account, true);
    assert.equal(pwLogin.json.user.byond_verified, true);
    assert.equal(pwLogin.json.user.byond_ckey, "alice");
    assert.equal(pwLogin.json.user.byond_display_key, "Alice");
    assert.equal(pwLogin.json.claims.has_dmrun_account, true);
    assert.equal(pwLogin.json.claims.byond_verified, true);
    assert.equal(pwLogin.json.claims.byond_ckey, "alice");
    assert.equal(pwLogin.json.claims.byond_display_key, "Alice");

    // 5. Also verify Resend email dispatch uses the bilingual "bind" subject
    const resendH = await createTestHarness({
      RESEND_API_KEY: "re_bind_key",
      ALLOW_DEV_CODES: "0",
    });
    const origFetch = globalThis.fetch;
    let resendPayload = null;
    try {
      globalThis.fetch = async (_url, init) => {
        resendPayload = JSON.parse(String(init.body));
        return new Response(JSON.stringify({ id: "mail_bind_1" }), { status: 200 });
      };
      const sendResendBind = await resendH.req("POST", "/api/v1/auth/send-code", {
        email: "bind-mail@example.com",
        purpose: "bind",
      });
      assert.equal(sendResendBind.status, 200);
      assert.equal(
        resendPayload.subject,
        "DMRun 绑定账号验证码 · Account Binding Verification Code",
      );
    } finally {
      globalThis.fetch = origFetch;
    }

    // 6. Verify bind-dmrun also accepts fallback purpose="register" email code
    const compBob = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "Bob_Pilot",
        byond_ckey: "bobpilot",
        peer_ip: "198.51.100.21",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(compBob.status, 200);
    const redeemBob = await h.req("POST", "/api/v1/auth/byond/redeem", {
      code: compBob.json.fallback_code,
    });
    assert.equal(redeemBob.status, 200);
    const regCodeBob = await h.req("POST", "/api/v1/auth/send-code", {
      email: "bob@example.com",
      purpose: "register",
    });
    assert.equal(regCodeBob.status, 200);
    const bindBob = await h.req(
      "POST",
      "/api/v1/auth/byond/bind-dmrun",
      {
        email: "bob@example.com",
        code: regCodeBob.json.dev_code,
        password: "BobStrongPassword!123",
      },
      { Authorization: `Bearer ${redeemBob.json.passport}` },
    );
    assert.equal(bindBob.status, 200);
    assert.equal(bindBob.json.user.ckey, "bobpilot");
    assert.equal(bindBob.json.user.key, "Bob_Pilot");
    assert.equal(bindBob.json.user.has_dmrun_account, true);
    assert.equal(bindBob.json.user.byond_verified, true);
  });

  it("redeems 8-char fallback code when browser IP differs from DreamSeeker IP, blocks reuse/expiry, and enforces rate limit", async () => {
    const h = await createTestHarness({
      BYOND_AUTH_URL,
      BYOND_VERIFIER_SECRET,
    });

    // Browser starts session from IP A
    const start = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      { "CF-Connecting-IP": "198.51.100.5" },
    );
    assert.equal(start.status, 200);

    // DreamSeeker connects from VPN IP B -> does not match session, returns fallback_code
    const complete = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "Vpn_Explorer",
        byond_ckey: "vpnexplorer",
        peer_ip: "192.0.2.99",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(complete.status, 200);
    assert.equal(complete.json.matched, false);
    assert.equal(complete.json.conflict, false);
    const code = complete.json.fallback_code;
    assert.match(code, /^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{4}-[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{4}$/);

    // Original browser session is still pending
    const stillPending = await h.req("GET", `/api/v1/auth/byond/poll?session_id=${start.json.session_id}`);
    assert.deepEqual(stillPending.json, { status: "pending" });

    // Browser redeems fallback code (case/hyphen/whitespace insensitive)
    const messyCode = `  ${code.toLowerCase().replace("-", " ")}  `;
    const redeem = await h.req(
      "POST",
      "/api/v1/auth/byond/redeem",
      { code: messyCode },
      { "CF-Connecting-IP": "198.51.100.5" },
    );
    assert.equal(redeem.status, 200);
    assert.equal(redeem.json.ok, true);
    assert.equal(redeem.json.user.byond_ckey, "vpnexplorer");
    assert.equal(redeem.json.user.byond_display_key, "Vpn_Explorer");
    assert.equal(redeem.json.user.byond_verified, true);
    assert.equal(redeem.json.user.has_dmrun_account, false);
    assert.ok(redeem.json.passport.startsWith("dmrp1."));

    // Reusing the same code is rejected
    const replay = await h.req(
      "POST",
      "/api/v1/auth/byond/redeem",
      { code },
      { "CF-Connecting-IP": "198.51.100.5" },
    );
    assert.equal(replay.status, 400);
    assert.equal(replay.json.error, "invalid_code");

    // Expired ticket (> 10 minutes) is rejected
    const compExp = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "Late_User",
        byond_ckey: "lateuser",
        peer_ip: "192.0.2.100",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(compExp.status, 200);
    h.advanceMs(600_001);
    const expiredRedeem = await h.req(
      "POST",
      "/api/v1/auth/byond/redeem",
      { code: compExp.json.fallback_code },
      { "CF-Connecting-IP": "198.51.100.6" },
    );
    assert.equal(expiredRedeem.status, 400);
    assert.equal(expiredRedeem.json.error, "invalid_code");

    // Rate limit on byond/redeem (20 per 600s per IP)
    for (let i = 0; i < 20; i++) {
      const attempt = await h.req(
        "POST",
        "/api/v1/auth/byond/redeem",
        { code: "AAAA-BBBB" },
        { "CF-Connecting-IP": "198.51.100.77" },
      );
      assert.equal(attempt.status, 400);
    }
    const throttled = await h.req(
      "POST",
      "/api/v1/auth/byond/redeem",
      { code: "AAAA-BBBB" },
      { "CF-Connecting-IP": "198.51.100.77" },
    );
    assert.equal(throttled.status, 429);
    assert.equal(throttled.json.error, "rate_limited");
    assert.ok(Number(throttled.headers.get("Retry-After")) >= 1);
  });

  it("links an existing DMRun email account to a BYOND key (mode=link) and blocks duplicate ownership with byond_ckey_taken", async () => {
    const h = await createTestHarness({
      BYOND_AUTH_URL,
      BYOND_VERIFIER_SECRET,
    });

    const userA = await registerEmailUser(h, "cap-a@example.com", "CapA");
    const userB = await registerEmailUser(h, "cap-b@example.com", "CapB");

    // Link mode requires valid Passport Bearer auth
    const unauthLink = await h.req("POST", "/api/v1/auth/byond/start", { mode: "link" });
    assert.equal(unauthLink.status, 401);
    assert.equal(unauthLink.json.error, "invalid_passport");

    // User A links BYOND key "LegacyCap" via One-Click start -> complete -> poll
    const startA = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "link" },
      {
        Authorization: `Bearer ${userA.passport}`,
        "CF-Connecting-IP": "203.0.113.10",
      },
    );
    assert.equal(startA.status, 200);
    assert.equal(startA.json.mode, "link");

    const compA = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "LegacyCap",
        byond_ckey: "legacycap",
        peer_ip: "203.0.113.10",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(compA.status, 200);
    assert.equal(compA.json.matched, true);
    assert.equal(compA.json.conflict, false);

    const pollA = await h.req("GET", `/api/v1/auth/byond/poll?session_id=${startA.json.session_id}`);
    assert.equal(pollA.status, 200);
    assert.equal(pollA.json.status, "verified");
    assert.equal(pollA.json.user.id, userA.user.id);
    assert.equal(pollA.json.user.ckey, "capa");
    assert.equal(pollA.json.user.key, "CapA");
    assert.equal(pollA.json.user.byond_ckey, "legacycap");
    assert.equal(pollA.json.user.byond_display_key, "LegacyCap");
    assert.equal(pollA.json.user.byond_verified, true);
    assert.equal(pollA.json.user.has_dmrun_account, true);

    // User A cannot start another link session once already linked
    const relinkA = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "link" },
      {
        Authorization: `Bearer ${pollA.json.passport}`,
        "CF-Connecting-IP": "203.0.113.10",
      },
    );
    assert.equal(relinkA.status, 409);
    assert.equal(relinkA.json.error, "byond_already_linked");

    // User B tries to hijack User A's "LegacyCap" -> conflict on complete + error on poll
    const startB = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "link" },
      {
        Authorization: `Bearer ${userB.passport}`,
        "CF-Connecting-IP": "203.0.113.11",
      },
    );
    assert.equal(startB.status, 200);

    const compConflict = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "LegacyCap",
        byond_ckey: "legacycap",
        peer_ip: "203.0.113.11",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(compConflict.status, 200);
    assert.equal(compConflict.json.conflict, true);
    assert.equal(compConflict.json.matched, false);

    const pollConflict = await h.req(
      "GET",
      `/api/v1/auth/byond/poll?session_id=${startB.json.session_id}`,
    );
    assert.equal(pollConflict.status, 200);
    assert.deepEqual(pollConflict.json, { status: "error", error: "byond_ckey_taken" });

    // User B trying to redeem that fallback code with mode="link" ALSO hits 409 byond_ckey_taken
    const redeemConflict = await h.req(
      "POST",
      "/api/v1/auth/byond/redeem",
      { mode: "link", code: compConflict.json.fallback_code },
      {
        Authorization: `Bearer ${userB.passport}`,
        "CF-Connecting-IP": "203.0.113.11",
      },
    );
    assert.equal(redeemConflict.status, 409);
    assert.equal(redeemConflict.json.error, "byond_ckey_taken");

    // User B redeeming an unclaimed BYOND key via mode="link" succeeds cleanly
    const compB = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "LegacyCapB",
        byond_ckey: "legacycapb",
        peer_ip: "192.0.2.55",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(compB.status, 200);
    const redeemB = await h.req(
      "POST",
      "/api/v1/auth/byond/redeem",
      { mode: "link", code: compB.json.fallback_code },
      {
        Authorization: `Bearer ${userB.passport}`,
        "CF-Connecting-IP": "203.0.113.11",
      },
    );
    assert.equal(redeemB.status, 200);
    assert.equal(redeemB.json.user.id, userB.user.id);
    assert.equal(redeemB.json.user.ckey, "capb");
    assert.equal(redeemB.json.user.byond_ckey, "legacycapb");
    assert.equal(redeemB.json.user.byond_verified, true);
  });

  it("supports trusted mirror X-DMRun-Client-IP forwarding, ignores spoofed headers, enforces start rate limit, and passes through mirror-worker.ts uncached", async () => {
    const h = await createTestHarness({
      BYOND_AUTH_URL,
      BYOND_VERIFIER_SECRET,
      MIRROR_FORWARD_SECRET,
    });

    // 1. Spoofed X-DMRun-Client-IP with wrong secret is ignored (uses CF-Connecting-IP instead)
    const spoofStart = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      {
        "CF-Connecting-IP": "198.51.100.250",
        "X-DMRun-Mirror-Secret": "wrong-secret",
        "X-DMRun-Client-IP": "203.0.113.77",
      },
    );
    assert.equal(spoofStart.status, 200);

    const compSpoofCheck = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "SpoofTest",
        byond_ckey: "spooftest",
        peer_ip: "203.0.113.77",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(compSpoofCheck.status, 200);
    assert.equal(compSpoofCheck.json.matched, false);

    // 2. Valid X-DMRun-Mirror-Secret + X-DMRun-Client-IP matches real player IP
    const trustedStart = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      {
        "CF-Connecting-IP": "198.51.100.250",
        "X-DMRun-Mirror-Secret": MIRROR_FORWARD_SECRET,
        "X-DMRun-Client-IP": "203.0.113.77",
      },
    );
    assert.equal(trustedStart.status, 200);

    const compTrusted = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "MirrorPlayer",
        byond_ckey: "mirrorplayer",
        peer_ip: "203.0.113.77",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(compTrusted.status, 200);
    assert.equal(compTrusted.json.matched, true);

    const pollTrusted = await h.req(
      "GET",
      `/api/v1/auth/byond/poll?session_id=${trustedStart.json.session_id}`,
    );
    assert.equal(pollTrusted.status, 200);
    assert.equal(pollTrusted.json.status, "verified");
    assert.equal(pollTrusted.json.user.byond_ckey, "mirrorplayer");

    // 3. Full mirror-worker.ts pass-through for GET /api/v1/auth/config, POST /hub/api/v1/auth/byond/start,
    //    and GET /api/v1/auth/byond/poll (uncached with Cache-Control: no-store!)
    const mirrorEnv = {
      UPSTREAM_HUB_ORIGIN: "https://hub.dmrun.org",
      MIRROR_FORWARD_SECRET,
      fetchUpstream: async (url, init) => {
        // Simulate Cloudflare overwriting CF-Connecting-IP with mirror worker egress IP on worker-to-worker fetch
        const headers = new Headers(init?.headers);
        headers.set("CF-Connecting-IP", "198.51.100.254");
        return worker.fetch(
          new Request(String(url), { ...init, headers }),
          h.env,
          h.ctx,
        );
      },
    };
    const mirrorCtx = createTestContext();

    const mirrorCfg = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/api/v1/auth/config"),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(mirrorCfg.status, 200);
    assert.equal(mirrorCfg.headers.get("Cache-Control"), "no-store");
    const mirrorCfgJson = await mirrorCfg.json();
    assert.equal(mirrorCfgJson.byond_one_click_enabled, true);
    assert.equal(mirrorCfgJson.byond_url, BYOND_AUTH_URL);

    const mirrorStart = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/hub/api/v1/auth/byond/start", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "CF-Connecting-IP": "203.0.113.88",
        },
        body: JSON.stringify({ mode: "login" }),
      }),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(mirrorStart.status, 200);
    assert.equal(mirrorStart.headers.get("Cache-Control"), "no-store");
    const mirrorStartJson = await mirrorStart.json();
    assert.match(mirrorStartJson.session_id, /^[0-9a-f]{32}$/);

    // China mirror BYOND_AUTH_URL_CN overrides byond_url when X-DMRun-Mirror: cn is forwarded
    const cnByondUrl = "byond://mirror.example.org:8382";
    const cnMirrorEnv = {
      ...mirrorEnv,
      fetchUpstream: async (url, init) => {
        const headers = new Headers(init?.headers);
        headers.set("CF-Connecting-IP", "198.51.100.254");
        return worker.fetch(
          new Request(String(url), { ...init, headers }),
          { ...h.env, BYOND_AUTH_URL_CN: cnByondUrl },
          h.ctx,
        );
      },
    };
    const cnCfg = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/api/v1/auth/config"),
      cnMirrorEnv,
      mirrorCtx,
    );
    assert.equal(cnCfg.status, 200);
    const cnCfgJson = await cnCfg.json();
    assert.equal(cnCfgJson.byond_url, cnByondUrl);
    assert.equal(cnCfgJson.byond_url_cn, cnByondUrl);
    const cnStart = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/api/v1/auth/byond/start", {
        method: "POST",
        headers: { "Content-Type": "application/json", "CF-Connecting-IP": "203.0.113.89" },
        body: JSON.stringify({ mode: "login" }),
      }),
      cnMirrorEnv,
      mirrorCtx,
    );
    assert.equal(cnStart.status, 200);
    const cnStartJson = await cnStart.json();
    assert.equal(cnStartJson.byond_url, cnByondUrl);
    assert.equal(cnStartJson.byond_url_cn, cnByondUrl);

    // Complete from DreamSeeker with player's real IP 203.0.113.88
    const compMirror = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "CN_Station_Player",
        byond_ckey: "cnstationplayer",
        peer_ip: "203.0.113.88",
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(compMirror.status, 200);
    assert.equal(compMirror.json.matched, true);

    // Poll through mirror-worker.ts -> uncached no-store + verified Passport
    const mirrorPoll = await mirrorWorker.fetch(
      new Request(
        `https://mirror.example.org/api/v1/auth/byond/poll?session_id=${mirrorStartJson.session_id}`,
      ),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(mirrorPoll.status, 200);
    assert.equal(mirrorPoll.headers.get("Cache-Control"), "no-store");
    const mirrorPollJson = await mirrorPoll.json();
    assert.equal(mirrorPollJson.status, "verified");
    assert.equal(mirrorPollJson.user.byond_ckey, "cnstationplayer");
    assert.ok(mirrorPollJson.passport.startsWith("dmrp1."));

    // 4. Rate limit on byond/start (30 per 600s per IP)
    for (let i = 0; i < 30; i++) {
      const r = await h.req(
        "POST",
        "/api/v1/auth/byond/start",
        { mode: "login" },
        { "CF-Connecting-IP": "198.51.100.99" },
      );
      assert.equal(r.status, 200);
    }
    const startThrottled = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      { "CF-Connecting-IP": "198.51.100.99" },
    );
    assert.equal(startThrottled.status, 429);
    assert.equal(startThrottled.json.error, "rate_limited");
    assert.ok(Number(startThrottled.headers.get("Retry-After")) >= 1);
  });
});

describe("11. Recent-5 Release History Archive & Version-Scoped Downloads", () => {
  it("exposes latest 5 releases in /api/v1/releases & /api/v1/releases/history, preserves Ed25519 signature, streams /releases/<tag>/<file>, and blocks older tags", async () => {
    const makeRelease = (ver, shaChar, extra = {}) => ({
      tag_name: `v${ver}`,
      published_at: `2026-12-11T0${ver.split(".")[2] ?? "0"}:00:00Z`,
      body: `## DMRun v${ver}\nRelease notes for ${ver}`,
      draft: false,
      prerelease: false,
      assets: [
        {
          id: Number(ver.replace(/\D/g, "")) * 10 + 1,
          name: "DMRun-Client-Setup-x86_64.exe",
          size: 20_000_000 + Number(ver.replace(/\D/g, "")),
          url: `https://api.github.com/repos/sernseek/dmrun/releases/assets/${ver}-exe`,
          browser_download_url: `https://github.com/sernseek/dmrun/releases/download/v${ver}/DMRun-Client-Setup-x86_64.exe`,
          digest: `sha256:${shaChar.repeat(64)}`,
        },
      ],
      ...extra,
    });

    // 7 releases total: 1 draft (skipped), 6 published -> capped to newest 5 (0.1.11 .. 0.1.7); 0.1.6 excluded!
    const allReleases = [
      makeRelease("0.1.12", "f", { draft: true }),
      makeRelease("0.1.11", "a"),
      makeRelease("0.1.10", "b"),
      makeRelease("0.1.9", "c"),
      makeRelease("0.1.8", "d"),
      makeRelease("0.1.7", "e"),
      makeRelease("0.1.6", "9"),
    ];

    const h = await createTestHarness({
      HUB_ISSUER: "https://dmrun.org",
      HUB_KEY_ID: "dmrun-hub-1",
      GITHUB_RELEASES_REPO: "sernseek/dmrun",
      fetchReleaseUpstream: async (url) => {
        const u = String(url);
        if (u === "https://api.github.com/repos/sernseek/dmrun/releases/latest") {
          return new Response(JSON.stringify(allReleases[1]), {
            status: 200,
            headers: { "Content-Type": "application/json" },
          });
        }
        if (u.startsWith("https://api.github.com/repos/sernseek/dmrun/releases?per_page=")) {
          return new Response(JSON.stringify(allReleases), {
            status: 200,
            headers: { "Content-Type": "application/json" },
          });
        }
        if (u === "https://github.com/sernseek/dmrun/releases/download/v0.1.9/DMRun-Client-Setup-x86_64.exe") {
          return new Response("EXE-PAYLOAD-V019", {
            status: 200,
            headers: { "Content-Length": "16", "Accept-Ranges": "bytes" },
          });
        }
        return new Response("Not Found", { status: 404 });
      },
    });

    const relResp = await h.req("GET", "/api/v1/releases");
    assert.equal(relResp.status, 200);
    assert.equal(relResp.json.version, "0.1.11");
    assert.ok(relResp.json.signature, "Ed25519 signature must still be present");
    const sigOk = await verifyReleaseManifestSignature(relResp.json, h.keypair.pubkeyHex, {
      expectedIss: "https://dmrun.org",
    });
    assert.equal(sigOk.valid, true, "dmrrel1 signature must remain valid when history is present");

    assert.equal(relResp.json.history.length, 5, "history must keep exactly the newest 5 releases");
    assert.deepEqual(
      relResp.json.history.map((r) => r.version),
      ["0.1.11", "0.1.10", "0.1.9", "0.1.8", "0.1.7"],
    );
    assert.equal(relResp.json.history[0].is_latest, true);
    assert.equal(relResp.json.history[2].is_latest, false);
    assert.equal(
      relResp.json.history[2].artifacts[0].urls.global,
      "https://dmrun.org/releases/v0.1.9/DMRun-Client-Setup-x86_64.exe",
    );
    assert.equal(
      relResp.json.history[2].artifacts[0].urls.cn,
      "https://dmrun.org/releases/v0.1.9/DMRun-Client-Setup-x86_64.exe",
    );

    // /api/v1/releases/history endpoint mirrors the same 5 entries
    const histResp = await h.req("GET", "/api/v1/releases/history");
    assert.equal(histResp.status, 200);
    assert.equal(histResp.json.limit, 5);
    assert.equal(histResp.json.releases.length, 5);

    // Version-scoped download for v0.1.9 (within last 5) streams exact v0.1.9 binary!
    const dl019 = await worker.fetch(
      new Request("https://dmrun.org/releases/v0.1.9/DMRun-Client-Setup-x86_64.exe"),
      h.env,
      h.ctx,
    );
    assert.equal(dl019.status, 200);
    assert.equal(await dl019.text(), "EXE-PAYLOAD-V019");

    // Tag outside recent 5 (v0.1.6) returns 404; traversal tag returns 400
    const dl016 = await worker.fetch(
      new Request("https://dmrun.org/releases/v0.1.6/DMRun-Client-Setup-x86_64.exe"),
      h.env,
      h.ctx,
    );
    assert.equal(dl016.status, 404);
    const dlBad = await worker.fetch(
      new Request("https://dmrun.org/releases/..%2Fetc/DMRun-Client-Setup-x86_64.exe"),
      h.env,
      h.ctx,
    );
    assert.equal(dlBad.status, 400);

    // China mirror worker preserves history and rewrites primary URLs to CN origin
    const mirrorCtx = { waitUntil() {} };
    const mirrorEnv = {
      UPSTREAM_HUB_ORIGIN: "https://dmrun.org",
      GLOBAL_DL_ORIGIN: "https://dmrun.org",
      CN_DL_ORIGIN: "https://mirror.example.org",
      fetchUpstream: async (u, init) => worker.fetch(new Request(u, init), h.env, h.ctx),
    };
    const mRel = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/api/v1/releases"),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(mRel.status, 200);
    const mJson = await mRel.json();
    assert.equal(mJson.history.length, 5);
    assert.equal(
      mJson.history[2].artifacts[0].url,
      "https://mirror.example.org/releases/v0.1.9/DMRun-Client-Setup-x86_64.exe",
    );
    const mDl = await mirrorWorker.fetch(
      new Request("https://mirror.example.org/releases/v0.1.9/DMRun-Client-Setup-x86_64.exe"),
      mirrorEnv,
      mirrorCtx,
    );
    assert.equal(mDl.status, 200);
    assert.equal(await mDl.text(), "EXE-PAYLOAD-V019");
  });

  it("strips trailing PGP signature blocks from signed tag release notes", () => {
    const raw = [
      "DMRun v0.1.18",
      "",
      "- 修复斜俯视地图纵向深度排序问题",
      "-----BEGIN PGP SIGNATURE-----",
      "",
      "iHUEABYKAB0WIQROIw9YBivBRNv6QV7X9M1ZzHrtcAUCax2CxwAKCRDX9M1ZzHrt",
      "=l/Nt",
      "-----END PGP SIGNATURE-----",
      "",
    ].join("\n");
    assert.equal(
      stripPgpSignature(raw),
      "DMRun v0.1.18\n\n- 修复斜俯视地图纵向深度排序问题",
    );
  });
});

describe("12. Security Hardening Regressions (Claim Hijack, Shared-IP BYOND, Mirror Flood, Auth Rate Limits)", () => {
  it("blocks claiming active HEARTBEAT_SECRET servers, rejects ?/# probe bypasses, and constrains post-claim heartbeats", async () => {
    const h = await createTestHarness({
      fetchClaimProbe: async () => Response.json({ name: "Live", players: 1 }),
    });

    // Official server registered via shared HEARTBEAT_SECRET (token_hash IS NULL, expires_at_ms > now)
    const officialHb = await h.req(
      "POST",
      "/api/v1/servers/heartbeat",
      {
        id: "official-cn-1",
        name: "Official Station",
        address: "https://official.example.org/play/",
        players: 50,
      },
      { Authorization: `Bearer ${h.env.HEARTBEAT_SECRET}` },
    );
    assert.equal(officialHb.status, 200);

    // Attacker tries to claim the active HEARTBEAT_SECRET-managed ID -> 409 server_id_claimed
    const hijackOfficial = await h.req(
      "POST",
      "/api/v1/servers/claim",
      {
        id: "official-cn-1",
        name: "Hijacked Station",
        address: "https://attacker.example.org/",
      },
      { "CF-Connecting-IP": "198.51.100.70" },
    );
    assert.equal(hijackOfficial.status, 409);
    assert.equal(hijackOfficial.json.error, "server_id_claimed");

    // Query/fragment claim address bypasses (? / #) must be rejected with 400
    for (const badAddr of [
      "https://dmrun.org/healthz?",
      "https://dmrun.org/healthz?foo=1",
      "https://dmrun.org/healthz#frag",
    ]) {
      const bad = await h.req(
        "POST",
        "/api/v1/servers/claim",
        { id: "probe-bypass", name: "Bypass", address: badAddr },
        { "CF-Connecting-IP": "198.51.100.71" },
      );
      assert.equal(bad.status, 400);
      assert.equal(bad.json.error, "invalid_address");
    }

    // Legitimate claim succeeds, then per-server token cannot rewrite address to loopback, query URL, or byond://
    const claimed = await h.req(
      "POST",
      "/api/v1/servers/claim",
      {
        id: "community-ok",
        name: "Community Station",
        address: "https://community.example.org/play/",
      },
      { "CF-Connecting-IP": "198.51.100.72" },
    );
    assert.equal(claimed.status, 201);
    const tok = claimed.json.server_token;

    for (const badRewrite of [
      "http://127.0.0.1:8380/",
      "byond://evil.example.org:1337",
      "https://evil.example.org/?phish=1",
    ]) {
      const rw = await h.req(
        "POST",
        "/api/v1/servers/heartbeat",
        { id: "community-ok", name: "Community Station", address: badRewrite },
        { Authorization: `Bearer ${tok}` },
      );
      assert.equal(rw.status, 400);
      assert.equal(rw.json.error, "invalid_address");
    }
  });

  it("aborts BYOND IP auto-matching when multiple concurrent pending sessions share one egress IP", async () => {
    const BYOND_VERIFIER_SECRET = "byond-verifier-secret-shared-ip-test";
    const h = await createTestHarness({
      BYOND_AUTH_URL: "byond://auth.dmrun.org:8382",
      BYOND_VERIFIER_SECRET,
    });
    const sharedIp = "198.51.100.200";

    // Attacker pre-seeds a pending session on the shared CGNAT IP.
    const attackerStart = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      { "CF-Connecting-IP": sharedIp },
    );
    assert.equal(attackerStart.status, 200);

    // Victim starts a legitimate session from the same CGNAT IP.
    const victimStart = await h.req(
      "POST",
      "/api/v1/auth/byond/start",
      { mode: "login" },
      { "CF-Connecting-IP": sharedIp },
    );
    assert.equal(victimStart.status, 200);

    // Victim verifies in DreamSeeker -> must NOT auto-bind either session!
    const complete = await h.req(
      "POST",
      "/api/v1/auth/byond/complete",
      {
        byond_key: "StationAdmin",
        byond_ckey: "stationadmin",
        peer_ip: sharedIp,
        hub_verified: true,
      },
      { Authorization: `Bearer ${BYOND_VERIFIER_SECRET}` },
    );
    assert.equal(complete.status, 200);
    assert.equal(complete.json.matched, false);
    assert.equal(complete.json.ambiguous, true);
    assert.match(complete.json.fallback_code, /^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{4}-[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{4}$/);

    // Attacker polling their session gets pending (never the victim's identity!)
    const attackerPoll = await h.req(
      "GET",
      `/api/v1/auth/byond/poll?session_id=${attackerStart.json.session_id}`,
    );
    assert.equal(attackerPoll.json.status, "pending");

    // Victim can still safely complete sign-in via the one-time 8-char fallback code.
    const redeem = await h.req(
      "POST",
      "/api/v1/auth/byond/redeem",
      { mode: "login", code: complete.json.fallback_code },
      { "CF-Connecting-IP": sharedIp },
    );
    assert.equal(redeem.status, 200);
    assert.equal(redeem.json.user.byond_ckey, "stationadmin");
  });

  it("blocks single-hostname mirror subpath flooding and honors trusted mirror client IP headers", async () => {
    const h = await createTestHarness({
      MIRROR_FORWARD_SECRET: "trusted-mirror-secret-xyz",
      fetchMirrorProbe: async () =>
        Response.json({ pubkey_hex: h.keypair.pubkeyHex }),
    });

    const first = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      { url: "https://flood.example.org/m1", operator: "Flooder", region: "CN" },
      {
        "CF-Connecting-IP": "198.51.100.1",
        "X-DMRun-Mirror-Secret": "trusted-mirror-secret-xyz",
        "X-DMRun-Client-IP": "203.0.113.10",
      },
    );
    assert.equal(first.status, 201);

    // Same hostname with different subpath -> 409 mirror_host_registered
    const second = await h.req(
      "POST",
      "/api/v1/mirrors/register",
      { url: "https://flood.example.org/m2", operator: "Flooder", region: "CN" },
      { "CF-Connecting-IP": "203.0.113.11" },
    );
    assert.equal(second.status, 409);
    assert.equal(second.json.error, "mirror_host_registered");
  });

  it("rate-limits login brute force and send-code per IP", async () => {
    const h = await createTestHarness();
    const attackerIp = "203.0.113.222";

    // 10 login attempts against the same email hit per-email rate limit on attempt 11
    for (let i = 0; i < 10; i++) {
      const res = await h.req(
        "POST",
        "/api/v1/auth/login",
        { email: "victim@example.com", password: `wrong-password-${i}` },
        { "CF-Connecting-IP": `203.0.113.${i + 1}` },
      );
      assert.equal(res.status, 401);
    }
    const blockedEmail = await h.req(
      "POST",
      "/api/v1/auth/login",
      { email: "victim@example.com", password: "wrong-password-11" },
      { "CF-Connecting-IP": "203.0.113.50" },
    );
    assert.equal(blockedEmail.status, 429);
    assert.equal(blockedEmail.json.error, "rate_limited");

    // 10 send-code calls across distinct emails from one IP hit per-IP limit on attempt 11
    for (let i = 0; i < 10; i++) {
      const res = await h.req(
        "POST",
        "/api/v1/auth/send-code",
        { email: `spam-${i}@example.com`, purpose: "register" },
        { "CF-Connecting-IP": attackerIp },
      );
      assert.equal(res.status, 200);
    }
    const blockedSend = await h.req(
      "POST",
      "/api/v1/auth/send-code",
      { email: "spam-10@example.com", purpose: "register" },
      { "CF-Connecting-IP": attackerIp },
    );
    assert.equal(blockedSend.status, 429);
    assert.equal(blockedSend.json.error, "rate_limited");
  });
});

describe("13. Generic External Community SSO IdP (OAuth2 PKCE + Signed Handoff -> DMRun Passport)", () => {
  it("rejects signed handoffs with missing or inverted issuance bounds", async () => {
    const secret = "community-handoff-shared-secret-2026";
    const h = await createTestHarness({
      EXTERNAL_SSO_PROVIDERS_JSON: JSON.stringify([{
        id: "portal", label: "Portal", protocol: "signed_handoff",
        authorize_url: "https://portal.example/handoff",
      }]),
      EXTERNAL_SSO_SECRETS_JSON: JSON.stringify({ portal: secret }),
    });
    const now = Math.floor(h.getNow() / 1000);
    for (const times of [{ exp: now + 3600 }, { exp: now + 1, iat: now + 2 }]) {
      const start = await h.req("POST", "/api/v1/auth/external/portal/start", { mode: "login" });
      assert.equal(start.status, 200);
      const state = start.json.session_id;
      const token = await signExternalHandoffToken({ sub: "user", state, ...times }, secret);
      const url = new URL("https://hub.dmrun.org/api/v1/auth/external/portal/callback");
      url.search = new URLSearchParams({ state, token }).toString();
      const resp = await worker.fetch(new Request(url), h.env, h.ctx);
      assert.equal(resp.status, 400);
      assert.match(await resp.text(), /invalid_handoff_token/);
      assert.equal(resp.headers.get("Cache-Control"), "no-store");
    }
  });

  it("exposes public external_providers in /api/v1/auth/config and completes signed_handoff desktop + poll + unlink flows", async () => {
    const handoffSecret = "community-handoff-shared-secret-2026";
    const providers = [
      {
        id: "community-portal",
        label: "社区通行证",
        label_en: "Community Portal",
        protocol: "signed_handoff",
        authorize_url: "https://sso.community.example/handoff",
        trust_verified_ckey: true,
      },
    ];
    const h = await createTestHarness({
      EXTERNAL_SSO_PROVIDERS_JSON: JSON.stringify(providers),
      EXTERNAL_SSO_SECRETS_JSON: JSON.stringify({ "community-portal": handoffSecret }),
    });

    const cfg = await h.req("GET", "/api/v1/auth/config");
    assert.equal(cfg.status, 200);
    assert.equal(cfg.json.external_providers.length, 1);
    assert.deepEqual(cfg.json.external_providers[0], {
      id: "community-portal",
      label: "社区通行证",
      label_en: "Community Portal",
      protocol: "signed_handoff",
    });

    // 1. Desktop callback start
    const desktopState = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
    const start = await h.req("POST", "/api/v1/auth/external/community-portal/start", {
      mode: "login",
      return_mode: "desktop_callback",
      desktop_port: 43210,
      desktop_state: desktopState,
    });
    assert.equal(start.status, 200);
    assert.equal(start.json.ok, true);
    assert.equal(start.json.provider_id, "community-portal");
    const authUrl = new URL(start.json.authorize_url);
    assert.equal(authUrl.origin, "https://sso.community.example");
    assert.equal(authUrl.searchParams.get("state"), start.json.session_id);
    assert.equal(
      authUrl.searchParams.get("redirect_uri"),
      "https://hub.dmrun.org/api/v1/auth/external/community-portal/callback",
    );

    // 2. Callback with signed handoff token -> 302 redirect to localhost desktop callback with valid Ed25519 passport
    const nowSecs = Math.floor(h.getNow() / 1000);
    const handoffToken = await signExternalHandoffToken(
      {
        sub: "comm-user-77",
        ss13_ckey: "SpacePilot",
        ss13_ckey_verified: true,
        display_key: "SpacePilot",
        email: "pilot@community.example",
        email_verified: true,
        is_banned: false,
        state: start.json.session_id,
        iat: nowSecs,
        exp: nowSecs + 120,
      },
      handoffSecret,
    );

    const cbReq = new Request(
      `https://hub.dmrun.org/api/v1/auth/external/community-portal/callback?state=${encodeURIComponent(start.json.session_id)}&token=${encodeURIComponent(handoffToken)}`,
      { method: "GET" },
    );
    const cbResp = await worker.fetch(cbReq, h.env, h.ctx);
    assert.equal(cbResp.status, 302);
    const loc = new URL(cbResp.headers.get("Location"));
    assert.equal(loc.origin, "http://127.0.0.1:43210");
    assert.equal(loc.pathname, "/sso-callback");
    assert.equal(loc.searchParams.get("state"), desktopState);
    assert.equal(loc.searchParams.get("kind"), "hub_passport");
    assert.equal(loc.searchParams.get("provider"), "community-portal");
    const passport = loc.searchParams.get("passport");
    assert.ok(passport && passport.startsWith("dmrp1."));

    const verified = await verifyPassport(passport, h.keypair.publicKey, {
      nowSecs,
      expectedIssuer: "https://hub.dmrun.org",
    });
    assert.equal(verified.valid, true);
    assert.equal(verified.claims.byond_verified, true);
    assert.equal(verified.claims.byond_ckey, "spacepilot");
    assert.equal(verified.claims.byond_display_key, "SpacePilot");

    // 3. Fallback poll returns a fresh passport once, then expires on replay
    const poll1 = await h.req(
      "GET",
      `/api/v1/auth/external/poll?session_id=${encodeURIComponent(start.json.session_id)}`,
    );
    assert.equal(poll1.status, 200);
    assert.equal(poll1.json.status, "verified");
    assert.ok(poll1.json.passport.startsWith("dmrp1."));

    const poll2 = await h.req(
      "GET",
      `/api/v1/auth/external/poll?session_id=${encodeURIComponent(start.json.session_id)}`,
    );
    assert.equal(poll2.status, 200);
    assert.equal(poll2.json.status, "expired");

    // 4. Authenticated /links endpoint lists linked provider
    const links = await h.req("GET", "/api/v1/auth/external/links", undefined, {
      Authorization: `Bearer ${passport}`,
    });
    assert.equal(links.status, 200);
    assert.equal(links.json.links.length, 1);
    assert.equal(links.json.links[0].provider_id, "community-portal");
    assert.equal(links.json.links[0].external_sub, "comm-user-77");

    // 5. Server-to-server unlink removes identity & orphan user cleanly
    const badUnlink = await h.req(
      "POST",
      "/api/v1/auth/external/community-portal/unlink",
      { subject: "comm-user-77" },
      { Authorization: "Bearer wrong-secret" },
    );
    assert.equal(badUnlink.status, 401);

    const unlink = await h.req(
      "POST",
      "/api/v1/auth/external/community-portal/unlink",
      { subject: "comm-user-77" },
      { Authorization: `Bearer ${handoffSecret}` },
    );
    assert.equal(unlink.status, 200);
    assert.equal(unlink.json.unlinked, 1);
    assert.equal(unlink.json.cleared_orphan_users, 1);
  });

  it("supports OAuth2 PKCE S256 web_redirect, blocks open redirects, supports mode=link, and proxies 302 through mirror-worker", async () => {
    const clientSecret = "oauth2-client-secret-xyz";
    let capturedTokenParams = null;
    const providers = [
      {
        id: "station-oidc",
        label: "站点 OIDC",
        label_en: "Station OIDC",
        protocol: "oauth2",
        authorize_url: "https://oidc.example.org/authorize",
        token_url: "https://oidc.example.org/token",
        userinfo_url: "https://oidc.example.org/userinfo",
        client_id: "dmrun-hub-client",
      },
    ];
    const h = await createTestHarness({
      EXTERNAL_SSO_PROVIDERS_JSON: JSON.stringify(providers),
      EXTERNAL_SSO_SECRETS_JSON: JSON.stringify({ "station-oidc": clientSecret }),
      MIRROR_FORWARD_SECRET: "mirror-secret-42",
      CN_DL_ORIGIN: "https://mirror.example.org",
      fetchExternalSso: async (url, init) => {
        const u = String(url);
        if (u === "https://oidc.example.org/token") {
          capturedTokenParams = new URLSearchParams(String(init?.body ?? ""));
          return new Response(JSON.stringify({ access_token: "oidc-access-123" }), {
            status: 200,
            headers: { "Content-Type": "application/json" },
          });
        }
        if (u === "https://oidc.example.org/userinfo") {
          assert.equal(init?.headers?.Authorization ?? init?.headers?.["Authorization"], "Bearer oidc-access-123");
          return new Response(
            JSON.stringify({
              sub: "oidc-sub-9",
              name: "ChiefEngineer",
              email: "ce@example.org",
              email_verified: true,
            }),
            { status: 200, headers: { "Content-Type": "application/json" } },
          );
        }
        return new Response("not found", { status: 404 });
      },
    });

    // Reject open-redirect return_url outside allowed Hub/mirror origins
    const evilStart = await h.req("POST", "/api/v1/auth/external/station-oidc/start", {
      mode: "login",
      return_mode: "web_redirect",
      return_url: "https://evil.attacker.example/steal",
    });
    assert.equal(evilStart.status, 400);
    assert.equal(evilStart.json.error, "invalid_return_url");

    // Valid web_redirect to mirror origin
    const start = await h.req("POST", "/api/v1/auth/external/station-oidc/start", {
      mode: "login",
      return_mode: "web_redirect",
      return_url: "https://mirror.example.org/",
    });
    assert.equal(start.status, 200);
    const authUrl = new URL(start.json.authorize_url);
    assert.equal(authUrl.searchParams.get("code_challenge_method"), "S256");
    assert.ok(authUrl.searchParams.get("code_challenge"));

    // Proxy callback through mirror-worker.ts and verify 302 Location is preserved uncached
    const mirrorResp = await mirrorWorker.fetch(
      new Request(
        `https://mirror.example.org/api/v1/auth/external/station-oidc/callback?state=${encodeURIComponent(start.json.session_id)}&code=auth-code-999`,
        { method: "GET" },
      ),
      {
        UPSTREAM_HUB_ORIGIN: "https://hub.dmrun.org",
        MIRROR_FORWARD_SECRET: "mirror-secret-42",
        fetchUpstream: async (reqUrl, init) => {
          return worker.fetch(new Request(reqUrl, init), h.env, h.ctx);
        },
      },
      h.ctx,
    );
    assert.equal(mirrorResp.status, 302);
    assert.equal(capturedTokenParams.get("grant_type"), "authorization_code");
    assert.equal(capturedTokenParams.get("code"), "auth-code-999");
    assert.equal(capturedTokenParams.get("client_secret"), clientSecret);
    assert.ok(capturedTokenParams.get("code_verifier"));

    const loc = new URL(mirrorResp.headers.get("Location"));
    assert.equal(loc.origin, "https://mirror.example.org");
    const frag = new URLSearchParams(loc.hash.replace(/^#/, ""));
    const passport = frag.get("dmrun_passport");
    assert.ok(passport && passport.startsWith("dmrp1."));
    assert.equal(frag.get("dmrun_ext_provider"), "station-oidc");

    const verified = await verifyPassport(passport, h.keypair.publicKey, {
      nowSecs: Math.floor(h.getNow() / 1000),
      expectedIssuer: "https://hub.dmrun.org",
    });
    assert.equal(verified.valid, true);
    assert.equal(verified.claims.ckey, "chiefengineer");
    assert.equal(verified.claims.byond_verified, false);

    // Link mode: existing email user binds a distinct external account via Bearer passport
    const send = await h.req("POST", "/api/v1/auth/send-code", {
      email: "linker@example.org",
      purpose: "register",
    });
    assert.equal(send.status, 200);
    const reg = await h.req("POST", "/api/v1/auth/register", {
      email: "linker@example.org",
      key: "LinkerUser",
      password: "strong-password-123",
      code: send.json.dev_code,
    });
    assert.equal(reg.status, 201);

    const linkStart = await h.req(
      "POST",
      "/api/v1/auth/external/station-oidc/start",
      { mode: "link", return_mode: "poll" },
      { Authorization: `Bearer ${reg.json.passport}` },
    );
    assert.equal(linkStart.status, 200);
    // Re-running callback with same oidc-sub-9 already owned by ChiefEngineer must fail with external_account_taken
    const dupCb = await worker.fetch(
      new Request(
        `https://hub.dmrun.org/api/v1/auth/external/station-oidc/callback?state=${encodeURIComponent(linkStart.json.session_id)}&code=auth-code-dup`,
        { method: "GET" },
      ),
      h.env,
      h.ctx,
    );
    assert.equal(dupCb.status, 400);
    const dupPoll = await h.req(
      "GET",
      `/api/v1/auth/external/poll?session_id=${encodeURIComponent(linkStart.json.session_id)}`,
    );
    assert.equal(dupPoll.status, 200);
    assert.equal(dupPoll.json.status, "error");
    assert.equal(dupPoll.json.error, "external_account_taken");
  });
});

describe("Bounded Worker requests and mirror forwarding", () => {
  it("admits exactly the window quota under concurrency and resets at the boundary", async () => {
    const db = createMockD1();
    const attempt = (now) => consumeWindow(db, "test:ip", now, 3, 60_000);
    const burst = await Promise.all(Array.from({ length: 24 }, () => attempt(0)));
    assert.equal(burst.filter((r) => r.allowed).length, 3);
    assert.deepEqual(await attempt(59_999), { allowed: false, retryAfterSecs: 1 });
    assert.deepEqual(await attempt(60_000), { allowed: true });
    assert.equal(db.sqlite.prepare("SELECT count FROM rate_limits").get().count, 1);
    db.sqlite.close();
  });

  it("bounds fragmented UTF-8, ignores misleading lengths and cancels overflow", async () => {
    const bytes = new TextEncoder().encode('{"key":"汉字"}');
    let cancelled = false;
    const fragments = () => new Response(new ReadableStream({
      start(controller) {
        for (const b of bytes) controller.enqueue(Uint8Array.of(b));
        controller.close();
      },
      cancel() { cancelled = true; },
    }), { headers: { "Content-Length": "1" } });
    assert.deepEqual(await readBoundedJson(fragments(), bytes.length), { key: "汉字" });
    assert.equal(await readBoundedJson(fragments(), 4), null);
    assert.equal(cancelled, true);
    assert.equal(await readBoundedJson(new Response(Uint8Array.of(255)), 1), null);
    assert.deepEqual(await readBoundedJson(new Response(" "), 1, true), {});
  });

  it("does not sign caller IP hints or cache private upstream responses", async () => {
    const headers = { "X-DMRun-Client-IP": "192.0.2.2", "X-Forwarded-For": "192.0.2.3" };
    let forwarded;
    const env = {
      MIRROR_FORWARD_SECRET: "test-secret",
      fetchUpstream: async (_url, init) => {
        forwarded = new Headers(init.headers);
        return Response.json({}, { headers: { "Cache-Control": "private" } });
      },
    };
    for (const path of ["auth/config", "servers"]) {
      const result = await mirrorWorker.fetch(new Request("https://mirror.example/api/v1/" + path, { headers }), env);
      assert.equal(result.headers.get("Cache-Control"), "no-store");
      assert.equal(forwarded.has("X-DMRun-Client-IP"), false);
      assert.equal(forwarded.has("X-Forwarded-For"), false);
    }
  });

  it("matches regional routing hints by hostname only", async () => {
    const env = { CN_DL_ORIGIN: "https://cn.example", BYOND_AUTH_URL: "global", BYOND_AUTH_URL_CN: "cn" };
    for (const [origin, expected] of [["https://cn.example", "cn"], ["https://cn.example.invalid", "global"]]) {
      const resp = await worker.fetch(new Request("https://hub.example/api/v1/auth/config", {
        headers: { Origin: origin },
      }), env);
      assert.equal((await resp.json()).byond_url, expected);
      assert.equal(resp.headers.get("Cache-Control"), "no-store");
    }
  });
});

describe("14. Passwordless Email OTP Login+Register, Deferred Username & Optional Password", () => {
  it("supports new-user email OTP -> needs_username -> complete-profile without password -> later set-password -> password login", async () => {
    const h = await createTestHarness();

    // 1. Send OTP code (mapped onto DB 'register' purpose with zero D1 schema migration)
    const send1 = await h.req("POST", "/api/v1/auth/send-code", {
      email: "nova@example.com",
      purpose: "otp",
    });
    assert.equal(send1.status, 200);
    assert.match(send1.json.dev_code, /^[0-9]{6}$/);

    // 2. Verify OTP for brand-new email -> returns needs_username + dmrs1 setup_token (NO password needed!)
    const otp1 = await h.req("POST", "/api/v1/auth/email-otp", {
      email: "nova@example.com",
      code: send1.json.dev_code,
    });
    assert.equal(otp1.status, 200);
    assert.equal(otp1.json.ok, true);
    assert.equal(otp1.json.needs_username, true);
    assert.equal(otp1.json.email, "nova@example.com");
    assert.equal(otp1.json.has_password, false);
    assert.ok(otp1.json.setup_token.startsWith("dmrs1."));

    // Code cannot be replayed
    const replay = await h.req("POST", "/api/v1/auth/email-otp", {
      email: "nova@example.com",
      code: send1.json.dev_code,
    });
    assert.equal(replay.status, 400);
    assert.equal(replay.json.error, "invalid_code");

    // Pre-occupy ckey 'TakenName' so we verify retry with the SAME setup_token
    const ownerSend = await h.req("POST", "/api/v1/auth/send-code", {
      email: "owner@example.com",
      purpose: "register",
    });
    assert.equal(ownerSend.status, 200);
    const ownerReg = await h.req("POST", "/api/v1/auth/register", {
      email: "owner@example.com",
      key: "TakenName",
      password: "OwnerPassword!123",
      code: ownerSend.json.dev_code,
    });
    assert.equal(ownerReg.status, 201);

    const collision = await h.req("POST", "/api/v1/auth/complete-profile", {
      setup_token: otp1.json.setup_token,
      key: "TakenName",
    });
    assert.equal(collision.status, 409);
    assert.equal(collision.json.error, "ckey_taken");

    // 3. Complete profile with valid username and NO password -> full Ed25519 dmrp1 Passport!
    const done = await h.req("POST", "/api/v1/auth/complete-profile", {
      setup_token: otp1.json.setup_token,
      key: "NovaPilot",
      password: "",
    });
    assert.equal(done.status, 200);
    assert.equal(done.json.ok, true);
    assert.ok(done.json.passport.startsWith("dmrp1."));
    assert.equal(done.json.user.key, "NovaPilot");
    assert.equal(done.json.user.ckey, "novapilot");
    assert.equal(done.json.user.email, "nova@example.com");
    assert.equal(done.json.user.email_verified, true);
    assert.equal(done.json.user.has_dmrun_account, true);
    assert.equal(done.json.user.has_password, false);
    assert.equal(done.json.claims.has_dmrun_account, true);
    assert.equal(done.json.claims.has_password, false);

    // Offline verification succeeds on the issued passport
    const verified = await verifyPassport(done.json.passport, h.keypair.pubkeyHex, {
      nowSecs: Math.floor(h.getNow() / 1000),
      expectedIssuer: "https://hub.dmrun.org",
    });
    assert.equal(verified.valid, true);
    assert.equal(verified.claims.ckey, "novapilot");
    assert.equal(verified.claims.has_password, false);

    // Password login fails cleanly until user opts into setting a password
    const noPw = await h.req("POST", "/api/v1/auth/login", {
      email: "nova@example.com",
      password: "SomePassword!123",
    });
    assert.equal(noPw.status, 401);

    // 4. Existing user returning via email OTP signs in immediately in ONE step (needs_username: false)!
    h.advanceMs(65_000);
    const send2 = await h.req("POST", "/api/v1/auth/send-code", {
      email: "nova@example.com",
      purpose: "otp",
    });
    assert.equal(send2.status, 200);
    const otp2 = await h.req("POST", "/api/v1/auth/email-otp", {
      email: "nova@example.com",
      code: send2.json.dev_code,
    });
    assert.equal(otp2.status, 200);
    assert.equal(otp2.json.ok, true);
    assert.equal(otp2.json.needs_username, false);
    assert.ok(otp2.json.passport.startsWith("dmrp1."));
    assert.equal(otp2.json.user.ckey, "novapilot");
    assert.equal(otp2.json.user.has_password, false);

    // 5. User optionally sets a password later using authenticated Bearer Passport
    const weakPw = await h.req(
      "POST",
      "/api/v1/auth/set-password",
      { password: "short" },
      { Authorization: `Bearer ${otp2.json.passport}` },
    );
    assert.equal(weakPw.status, 400);
    assert.equal(weakPw.json.error, "weak_password");

    const setPw = await h.req(
      "POST",
      "/api/v1/auth/set-password",
      { password: "OptionalPassword!42" },
      { Authorization: `Bearer ${otp2.json.passport}` },
    );
    assert.equal(setPw.status, 200);
    assert.equal(setPw.json.ok, true);
    assert.equal(setPw.json.user.has_password, true);
    assert.equal(setPw.json.claims.has_password, true);
    assert.ok(setPw.json.passport.startsWith("dmrp1."));

    // 6. Now password login works!
    const pwLogin = await h.req("POST", "/api/v1/auth/login", {
      email: "nova@example.com",
      password: "OptionalPassword!42",
    });
    assert.equal(pwLogin.status, 200);
    assert.equal(pwLogin.json.user.ckey, "novapilot");
    assert.equal(pwLogin.json.user.has_password, true);
  });

  it("supports optional password directly during complete-profile and rejects tampered or expired setup_token", async () => {
    const h = await createTestHarness();
    const send = await h.req("POST", "/api/v1/auth/send-code", {
      email: "orbit@example.com",
      purpose: "login",
    });
    assert.equal(send.status, 200);
    const otp = await h.req("POST", "/api/v1/auth/email-otp", {
      email: "orbit@example.com",
      code: send.json.dev_code,
    });
    assert.equal(otp.status, 200);
    assert.equal(otp.json.needs_username, true);

    // Tampered setup_token rejected with 401
    const bad = await h.req("POST", "/api/v1/auth/complete-profile", {
      setup_token: otp.json.setup_token + "x",
      key: "OrbitCmd",
    });
    assert.equal(bad.status, 401);
    assert.equal(bad.json.error, "invalid_setup_token");

    // Completing profile WITH optional password immediately enables password login
    const done = await h.req("POST", "/api/v1/auth/complete-profile", {
      setup_token: otp.json.setup_token,
      key: "OrbitCmd",
      password: "OrbitPassword!99",
    });
    assert.equal(done.status, 200);
    assert.equal(done.json.user.ckey, "orbitcmd");
    assert.equal(done.json.user.has_password, true);

    // Trying to change ckey with the old setup_token is rejected with 409
    const renameAttempt = await h.req("POST", "/api/v1/auth/complete-profile", {
      setup_token: otp.json.setup_token,
      key: "OtherName",
    });
    assert.equal(renameAttempt.status, 409);
    assert.equal(renameAttempt.json.error, "profile_already_completed");

    // Password login works immediately
    const login = await h.req("POST", "/api/v1/auth/login", {
      email: "orbit@example.com",
      password: "OrbitPassword!99",
    });
    assert.equal(login.status, 200);
    assert.equal(login.json.user.ckey, "orbitcmd");
  });
});
