#!/usr/bin/env node
// Validate, probe, and sync hub/federation.json (Bootstrap Mirrors + Federated Hubs).
//
// Usage:
//   node hub/validate-federation.mjs                 # Offline schema & security validation
//   node hub/validate-federation.mjs --probe         # Also probe live HTTPS endpoints & Ed25519 pubkey parity
//   node hub/validate-federation.mjs --probe --sync  # Also register/verify bootstrap mirrors on primary_hub

import { readFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const ALLOWED_REGIONS = new Set([
  "GLOBAL",
  "CN",
  "HK",
  "TW",
  "JP",
  "KR",
  "SG",
  "AP",
  "US",
  "CA",
  "NA",
  "EU",
  "UK",
  "DE",
  "FR",
  "NL",
  "RU",
  "SA",
  "BR",
  "AU",
  "OC",
]);

const ID_RE = /^[a-z0-9][a-z0-9_-]{1,62}[a-z0-9]$/;
const HEX64_RE = /^[0-9a-f]{64}$/;

export function isDisallowedHost(hostname) {
  const h = hostname.toLowerCase().replace(/^\[|\]$/g, "");
  if (
    !h ||
    h === "localhost" ||
    h.endsWith(".localhost") ||
    h.endsWith(".local") ||
    h.endsWith(".internal") ||
    h === "::1" ||
    h.startsWith("fe80:") ||
    h.startsWith("fc") ||
    h.startsWith("fd")
  ) {
    return true;
  }
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(h);
  if (m) {
    // Reject all raw IPv4 addresses (mirrors and hubs must use HTTPS domains).
    return true;
  }
  return !h.includes(".");
}

export function validateHttpsOrigin(raw, fieldName, errors) {
  if (typeof raw !== "string" || !raw.trim()) {
    errors.push(`${fieldName}: must be a non-empty HTTPS URL string`);
    return null;
  }
  if (raw !== raw.trim()) {
    errors.push(`${fieldName}: must not have leading/trailing whitespace`);
    return null;
  }
  if (raw.endsWith("/")) {
    errors.push(`${fieldName}: must not have a trailing slash ("${raw}")`);
    return null;
  }
  let parsed;
  try {
    parsed = new URL(raw);
  } catch {
    errors.push(`${fieldName}: invalid URL "${raw}"`);
    return null;
  }
  if (parsed.protocol !== "https:") {
    errors.push(`${fieldName}: must use https:// ("${raw}")`);
    return null;
  }
  if (parsed.username || parsed.password) {
    errors.push(`${fieldName}: must not contain embedded credentials`);
    return null;
  }
  if (parsed.pathname !== "/" || parsed.search || parsed.hash) {
    errors.push(`${fieldName}: must be a bare origin without path, query, or hash ("${raw}")`);
    return null;
  }
  if (isDisallowedHost(parsed.hostname)) {
    errors.push(`${fieldName}: must use a public domain name (no localhost, private hosts, or raw IPs)`);
    return null;
  }
  return parsed.origin.toLowerCase();
}

export function validateFederationConfig(data) {
  const errors = [];
  if (!data || typeof data !== "object" || Array.isArray(data)) {
    return ["root: must be a JSON object"];
  }
  if (data.schema_version !== 1) {
    errors.push(`schema_version: expected 1, got ${JSON.stringify(data.schema_version)}`);
  }

  const seenIds = new Set();
  const seenUrls = new Set();

  // 1. primary_hub
  const primary = data.primary_hub;
  if (!primary || typeof primary !== "object" || Array.isArray(primary)) {
    errors.push("primary_hub: must be an object");
  } else {
    if (typeof primary.id !== "string" || !ID_RE.test(primary.id)) {
      errors.push("primary_hub.id: must match ^[a-z0-9][a-z0-9_-]{1,62}[a-z0-9]$");
    } else {
      seenIds.add(primary.id);
    }
    if (typeof primary.name !== "string" || !primary.name.trim() || primary.name.length > 80) {
      errors.push("primary_hub.name: must be 1–80 chars");
    }
    const primaryOrigin = validateHttpsOrigin(primary.url, "primary_hub.url", errors);
    if (primaryOrigin) seenUrls.add(primaryOrigin);
    if (typeof primary.pubkey_hex !== "string" || !HEX64_RE.test(primary.pubkey_hex)) {
      errors.push("primary_hub.pubkey_hex: must be 64 lowercase hex characters");
    }
    if (typeof primary.region !== "string" || !ALLOWED_REGIONS.has(primary.region)) {
      errors.push(`primary_hub.region: invalid region "${primary.region}"`);
    }
    if (typeof primary.operator !== "string" || !primary.operator.trim() || primary.operator.length > 64) {
      errors.push("primary_hub.operator: must be 1–64 chars");
    }
  }

  // 2. bootstrap_mirrors
  if (!Array.isArray(data.bootstrap_mirrors)) {
    errors.push("bootstrap_mirrors: must be an array");
  } else {
    if (data.bootstrap_mirrors.length > 32) {
      errors.push("bootstrap_mirrors: maximum 32 entries allowed");
    }
    data.bootstrap_mirrors.forEach((entry, idx) => {
      const p = `bootstrap_mirrors[${idx}]`;
      if (!entry || typeof entry !== "object" || Array.isArray(entry)) {
        errors.push(`${p}: must be an object`);
        return;
      }
      if (typeof entry.id !== "string" || !ID_RE.test(entry.id)) {
        errors.push(`${p}.id: must match ^[a-z0-9][a-z0-9_-]{1,62}[a-z0-9]$`);
      } else if (seenIds.has(entry.id)) {
        errors.push(`${p}.id: duplicate id "${entry.id}"`);
      } else {
        seenIds.add(entry.id);
      }
      const origin = validateHttpsOrigin(entry.url, `${p}.url`, errors);
      if (origin) {
        if (seenUrls.has(origin)) {
          errors.push(`${p}.url: duplicate URL "${origin}"`);
        } else {
          seenUrls.add(origin);
        }
      }
      if (typeof entry.operator !== "string" || !entry.operator.trim() || entry.operator.length > 64) {
        errors.push(`${p}.operator: must be 1–64 chars`);
      }
      if (typeof entry.region !== "string" || !ALLOWED_REGIONS.has(entry.region)) {
        errors.push(`${p}.region: invalid region "${entry.region}"`);
      }
      if (entry.note !== undefined && (typeof entry.note !== "string" || entry.note.length > 160)) {
        errors.push(`${p}.note: must be a string <= 160 chars`);
      }
    });
  }

  // 3. federated_hubs
  if (!Array.isArray(data.federated_hubs)) {
    errors.push("federated_hubs: must be an array");
  } else {
    if (data.federated_hubs.length > 64) {
      errors.push("federated_hubs: maximum 64 entries allowed");
    }
    data.federated_hubs.forEach((entry, idx) => {
      const p = `federated_hubs[${idx}]`;
      if (!entry || typeof entry !== "object" || Array.isArray(entry)) {
        errors.push(`${p}: must be an object`);
        return;
      }
      if (typeof entry.id !== "string" || !ID_RE.test(entry.id)) {
        errors.push(`${p}.id: must match ^[a-z0-9][a-z0-9_-]{1,62}[a-z0-9]$`);
      } else if (seenIds.has(entry.id)) {
        errors.push(`${p}.id: duplicate id "${entry.id}"`);
      } else {
        seenIds.add(entry.id);
      }
      if (typeof entry.name !== "string" || !entry.name.trim() || entry.name.length > 80) {
        errors.push(`${p}.name: must be 1–80 chars`);
      }
      const origin = validateHttpsOrigin(entry.url, `${p}.url`, errors);
      if (origin) {
        if (seenUrls.has(origin)) {
          errors.push(`${p}.url: duplicate URL "${origin}"`);
        } else {
          seenUrls.add(origin);
        }
      }
      if (typeof entry.operator !== "string" || !entry.operator.trim() || entry.operator.length > 64) {
        errors.push(`${p}.operator: must be 1–64 chars`);
      }
      if (typeof entry.region !== "string" || !ALLOWED_REGIONS.has(entry.region)) {
        errors.push(`${p}.region: invalid region "${entry.region}"`);
      }
      if (entry.pubkey_hex !== undefined && (typeof entry.pubkey_hex !== "string" || !HEX64_RE.test(entry.pubkey_hex))) {
        errors.push(`${p}.pubkey_hex: must be 64 lowercase hex characters when provided`);
      }
      if (entry.note !== undefined && (typeof entry.note !== "string" || entry.note.length > 160)) {
        errors.push(`${p}.note: must be a string <= 160 chars`);
      }
    });
  }

  return errors;
}

async function fetchJson(url, fetchImpl, timeoutMs = 10000, init = {}) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeoutMs);
  const t0 = performance.now();
  try {
    const res = await fetchImpl(url, {
      ...init,
      headers: {
        Accept: "application/json",
        "User-Agent": "dmrun-federation-validator/1",
        ...(init.headers || {}),
      },
      signal: ctrl.signal,
    });
    const text = await res.text();
    let json = null;
    try {
      json = JSON.parse(text);
    } catch {
      // handled by callers
    }
    return { ok: res.ok, status: res.status, json, text, ms: Math.round(performance.now() - t0) };
  } finally {
    clearTimeout(timer);
  }
}

export async function probeFederationConfig(data, fetchImpl = fetch) {
  const failures = [];
  const report = [];
  const expectedPrimaryKey = data.primary_hub.pubkey_hex;

  // Probe primary_hub /api/v1/pubkey
  try {
    const r = await fetchJson(`${data.primary_hub.url}/api/v1/pubkey`, fetchImpl);
    if (!r.ok || !r.json || r.json.pubkey_hex !== expectedPrimaryKey) {
      failures.push(`primary_hub (${data.primary_hub.url}): /api/v1/pubkey mismatch or HTTP ${r.status}`);
    } else {
      report.push(`OK primary_hub ${data.primary_hub.url} (${r.ms}ms, pubkey verified)`);
    }
  } catch (err) {
    failures.push(`primary_hub (${data.primary_hub.url}): unreachable (${err.message})`);
  }

  // Probe every bootstrap mirror: pubkey MUST match primary_hub.pubkey_hex + /api/v1/servers valid
  for (const m of data.bootstrap_mirrors) {
    try {
      const pk = await fetchJson(`${m.url}/api/v1/pubkey`, fetchImpl);
      if (!pk.ok || !pk.json || pk.json.pubkey_hex !== expectedPrimaryKey) {
        failures.push(
          `bootstrap_mirror ${m.id} (${m.url}): /api/v1/pubkey failed cryptographic parity (HTTP ${pk.status}, got=${pk.json?.pubkey_hex ?? "none"})`
        );
        continue;
      }
      const srv = await fetchJson(`${m.url}/api/v1/servers`, fetchImpl);
      if (!srv.ok || !srv.json || !Array.isArray(srv.json.servers)) {
        failures.push(`bootstrap_mirror ${m.id} (${m.url}): /api/v1/servers invalid (HTTP ${srv.status})`);
        continue;
      }
      report.push(`OK mirror ${m.id} ${m.url} [${m.region}] (${pk.ms}ms pubkey, ${srv.ms}ms dir, ${srv.json.servers.length} servers)`);
    } catch (err) {
      failures.push(`bootstrap_mirror ${m.id} (${m.url}): unreachable (${err.message})`);
    }
  }

  // Probe every independent federated hub: /api/v1/servers valid + optional pubkey check
  for (const h of data.federated_hubs) {
    try {
      const srv = await fetchJson(`${h.url}/api/v1/servers`, fetchImpl);
      if (!srv.ok || !srv.json || !Array.isArray(srv.json.servers)) {
        failures.push(`federated_hub ${h.id} (${h.url}): /api/v1/servers invalid (HTTP ${srv.status})`);
        continue;
      }
      if (h.pubkey_hex) {
        const pk = await fetchJson(`${h.url}/api/v1/pubkey`, fetchImpl);
        if (!pk.ok || !pk.json || pk.json.pubkey_hex !== h.pubkey_hex) {
          failures.push(`federated_hub ${h.id} (${h.url}): /api/v1/pubkey mismatch (HTTP ${pk.status})`);
          continue;
        }
      }
      report.push(`OK federated_hub ${h.id} ${h.url} [${h.region}] (${srv.ms}ms, ${srv.json.servers.length} servers)`);
    } catch (err) {
      failures.push(`federated_hub ${h.id} (${h.url}): unreachable (${err.message})`);
    }
  }

  return { failures, report };
}

export async function syncBootstrapMirrors(data, { fetchImpl = fetch, bearerToken = "" } = {}) {
  const failures = [];
  const report = [];
  const primaryUrl = data.primary_hub.url;
  const authHeaders = bearerToken ? { Authorization: `Bearer ${bearerToken}` } : {};

  for (const m of data.bootstrap_mirrors) {
    try {
      // First try lightweight re-verification if already registered on primary_hub.
      const verify = await fetchJson(`${primaryUrl}/api/v1/mirrors/verify`, fetchImpl, 12000, {
        method: "POST",
        headers: { "Content-Type": "application/json", ...authHeaders },
        body: JSON.stringify({ url: m.url }),
      });
      if (verify.ok) {
        // If bearer token is available, also sync metadata updates via register.
        if (bearerToken) {
          const upd = await fetchJson(`${primaryUrl}/api/v1/mirrors/register`, fetchImpl, 12000, {
            method: "POST",
            headers: { "Content-Type": "application/json", ...authHeaders },
            body: JSON.stringify({ url: m.url, operator: m.operator, region: m.region, note: m.note ?? "" }),
          });
          if (!upd.ok) {
            failures.push(`sync ${m.id} (${m.url}): metadata update HTTP ${upd.status} ${upd.text}`);
            continue;
          }
          report.push(`SYNCED mirror ${m.id} ${m.url} (verified + metadata updated)`);
        } else {
          report.push(`SYNCED mirror ${m.id} ${m.url} (re-verified on ${primaryUrl})`);
        }
        continue;
      }

      if (verify.status === 404) {
        const reg = await fetchJson(`${primaryUrl}/api/v1/mirrors/register`, fetchImpl, 12000, {
          method: "POST",
          headers: { "Content-Type": "application/json", ...authHeaders },
          body: JSON.stringify({ url: m.url, operator: m.operator, region: m.region, note: m.note ?? "" }),
        });
        if (!reg.ok) {
          failures.push(`sync ${m.id} (${m.url}): register HTTP ${reg.status} ${reg.text}`);
          continue;
        }
        report.push(`REGISTERED mirror ${m.id} ${m.url} on ${primaryUrl}`);
        continue;
      }

      failures.push(`sync ${m.id} (${m.url}): verify HTTP ${verify.status} ${verify.text}`);
    } catch (err) {
      failures.push(`sync ${m.id} (${m.url}): network error (${err.message})`);
    }
  }

  return { failures, report };
}

async function main() {
  const args = new Set(process.argv.slice(2));
  const doProbe = args.has("--probe");
  const doSync = args.has("--sync");
  const here = dirname(fileURLToPath(import.meta.url));
  const filePath = resolve(here, "federation.json");

  let data;
  try {
    data = JSON.parse(readFileSync(filePath, "utf8"));
  } catch (err) {
    console.error(`Failed to parse ${filePath}: ${err.message}`);
    process.exit(1);
  }

  const schemaErrors = validateFederationConfig(data);
  if (schemaErrors.length > 0) {
    console.error("Schema validation failed:");
    for (const e of schemaErrors) console.error(`  - ${e}`);
    process.exit(1);
  }
  console.log(
    `Schema OK: primary=${data.primary_hub.url}, bootstrap_mirrors=${data.bootstrap_mirrors.length}, federated_hubs=${data.federated_hubs.length}`
  );

  if (doProbe) {
    const { failures, report } = await probeFederationConfig(data);
    for (const line of report) console.log(`  ${line}`);
    if (failures.length > 0) {
      console.error("Live probe failed:");
      for (const f of failures) console.error(`  - ${f}`);
      process.exit(1);
    }
  }

  if (doSync) {
    const bearerToken = (process.env.DMRUN_HUB_HEARTBEAT_SECRET || "").trim();
    const { failures, report } = await syncBootstrapMirrors(data, { bearerToken });
    for (const line of report) console.log(`  ${line}`);
    if (failures.length > 0) {
      console.error("Sync failed:");
      for (const f of failures) console.error(`  - ${f}`);
      process.exit(1);
    }
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((err) => {
    console.error(err);
    process.exit(1);
  });
}
