import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import {
  validateFederationConfig,
  probeFederationConfig,
  syncBootstrapMirrors,
} from "./validate-federation.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const realConfig = JSON.parse(readFileSync(resolve(here, "federation.json"), "utf8"));

test("checked-in hub/federation.json passes strict schema validation", () => {
  const errors = validateFederationConfig(realConfig);
  assert.deepEqual(errors, []);
});

test("rejects non-HTTPS URLs, raw IPs, credentials, trailing slashes, and duplicates", () => {
  const bad = {
    schema_version: 1,
    primary_hub: {
      id: "dmrun-global",
      name: "DMRun",
      url: "https://dmrun.org",
      pubkey_hex: "a".repeat(64),
      region: "GLOBAL",
      operator: "DMRun",
    },
    bootstrap_mirrors: [
      { id: "http-mirror", url: "http://mirror.example.org", operator: "Op", region: "EU" },
      { id: "ip-mirror", url: "https://203.0.113.10", operator: "Op", region: "US" },
      { id: "slash-mirror", url: "https://good.example.org/", operator: "Op", region: "CN" },
      { id: "cred-mirror", url: "https://user:pass@cred.example.org", operator: "Op", region: "JP" },
      { id: "dup-id", url: "https://one.example.org", operator: "Op", region: "EU" },
      { id: "dup-id", url: "https://one.example.org", operator: "Op", region: "EU" },
    ],
    federated_hubs: [
      { id: "bad-key", name: "Test Hub", url: "https://hub.example.org", operator: "Op", region: "NA", pubkey_hex: "not-hex" },
    ],
  };
  const errors = validateFederationConfig(bad);
  assert.ok(errors.some((e) => e.includes("must use https://")));
  assert.ok(errors.some((e) => e.includes("public domain name")));
  assert.ok(errors.some((e) => e.includes("trailing slash")));
  assert.ok(errors.some((e) => e.includes("embedded credentials")));
  assert.ok(errors.some((e) => e.includes("duplicate id")));
  assert.ok(errors.some((e) => e.includes("duplicate URL")));
  assert.ok(errors.some((e) => e.includes("64 lowercase hex")));
});

test("probeFederationConfig enforces Ed25519 pubkey parity for mirrors and validates federated hubs", async () => {
  const key = "b".repeat(64);
  const cfg = {
    schema_version: 1,
    primary_hub: { id: "dmrun-global", name: "DMRun", url: "https://dmrun.org", pubkey_hex: key, region: "GLOBAL", operator: "DMRun" },
    bootstrap_mirrors: [
      { id: "good-cn", url: "https://mirror.example.org", operator: "Op", region: "CN" },
      { id: "poison-mirror", url: "https://evil.example.org", operator: "Evil", region: "US" },
    ],
    federated_hubs: [
      { id: "eu-hub", name: "EU Community", url: "https://eu-hub.example.org", operator: "EU", region: "EU" },
    ],
  };

  const mockFetch = async (url) => {
    if (url === "https://dmrun.org/api/v1/pubkey" || url === "https://mirror.example.org/api/v1/pubkey") {
      return new Response(JSON.stringify({ pubkey_hex: key }), { status: 200 });
    }
    if (url === "https://evil.example.org/api/v1/pubkey") {
      return new Response(JSON.stringify({ pubkey_hex: "f".repeat(64) }), { status: 200 });
    }
    if (url.endsWith("/api/v1/servers")) {
      return new Response(JSON.stringify({ servers: [] }), { status: 200 });
    }
    return new Response("not found", { status: 404 });
  };

  const res = await probeFederationConfig(cfg, mockFetch);
  assert.equal(res.failures.length, 1);
  assert.match(res.failures[0], /poison-mirror.*cryptographic parity/);
  assert.ok(res.report.some((l) => l.includes("OK mirror good-cn")));
  assert.ok(res.report.some((l) => l.includes("OK federated_hub eu-hub")));
});

test("syncBootstrapMirrors verifies existing mirrors and registers new ones on 404", async () => {
  const cfg = {
    schema_version: 1,
    primary_hub: { id: "dmrun-global", name: "DMRun", url: "https://dmrun.org", pubkey_hex: "a".repeat(64), region: "GLOBAL", operator: "DMRun" },
    bootstrap_mirrors: [
      { id: "existing-cn", url: "https://m1.example.org", operator: "Op1", region: "CN", note: "M1" },
      { id: "new-eu", url: "https://m2.example.org", operator: "Op2", region: "EU", note: "M2" },
    ],
    federated_hubs: [],
  };

  const calls = [];
  const mockFetch = async (url, init) => {
    const body = JSON.parse(init.body);
    calls.push({ url, body });
    if (url.endsWith("/verify") && body.url === "https://m1.example.org") {
      return new Response(JSON.stringify({ ok: true }), { status: 200 });
    }
    if (url.endsWith("/verify") && body.url === "https://m2.example.org") {
      return new Response(JSON.stringify({ error: "not_found" }), { status: 404 });
    }
    if (url.endsWith("/register") && body.url === "https://m2.example.org") {
      return new Response(JSON.stringify({ ok: true }), { status: 201 });
    }
    return new Response("unexpected", { status: 500 });
  };

  const res = await syncBootstrapMirrors(cfg, { fetchImpl: mockFetch });
  assert.deepEqual(res.failures, []);
  assert.equal(calls.length, 3);
  assert.ok(res.report.some((l) => l.includes("SYNCED mirror existing-cn")));
  assert.ok(res.report.some((l) => l.includes("REGISTERED mirror new-eu")));
});
