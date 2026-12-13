# DMRun Federated Hub & Mirror Registry

DMRun uses a two-layer architecture so community mirrors stay fast and self-healing while federated hubs stay curated and resilient against single-point outages:

1. **GitHub Registry (`hub/federation.json`) — PR + CI**
   - Lists **long-term bootstrap mirrors** for `https://dmrun.org` and **independent federated community Hubs**.
   - Opening a Pull Request automatically triggers `.github/workflows/federation.yml` to verify HTTPS, JSON schema, `/api/v1/servers` health, and (for mirrors) Ed25519 `/api/v1/pubkey` parity with `dmrun.org`.
   - Once merged to `main`, GitHub Actions automatically registers/re-verifies every bootstrap mirror on `https://dmrun.org` and keeps them refreshed every 12 hours.
2. **Dynamic Mirror Self-Registration (`dmrun.org` API) — No PR Required**
   - Voluntary or temporary mirrors can register directly with `https://dmrun.org/api/v1/mirrors/register`.
   - `dmrun.org` actively probes `<mirror>/api/v1/pubkey` before listing it (preventing spoofed mirrors) and automatically removes mirrors that go offline past TTL.

---

## Option A: Add a Federated Hub or Bootstrap Mirror via Pull Request

1. Edit [`hub/federation.json`](federation.json):
   - Add a `dmrun.org` reverse-proxy/edge mirror under `bootstrap_mirrors` (must serve the exact same `/api/v1/pubkey` as `dmrun.org`, e.g. using [`ops/nginx-hub-mirror.conf`](../ops/nginx-hub-mirror.conf) or [`services/cf-hub/wrangler.mirror.example.jsonc`](../services/cf-hub/wrangler.mirror.example.jsonc)).
   - Or add an independent community Hub (self-hosted `services/cf-hub/` with its own server directory) under `federated_hubs`.
2. Verify locally before opening your PR:
   ```sh
   node hub/validate-federation.mjs --probe
   ```
3. Open a Pull Request. Once CI passes and the PR is merged, bootstrap mirrors sync to `dmrun.org` automatically.

### Entry Format

```json
{
  "id": "my-community-eu",
  "name": "My Community Hub",
  "url": "https://hub.example.org",
  "operator": "MyCommunity",
  "region": "EU",
  "note": "European community hub"
}
```

- `url`: Must be a bare `https://` origin on a public domain (no trailing slash, path, credentials, or raw IP).
- `region`: Standard region code (`GLOBAL`, `CN`, `US`, `EU`, `JP`, `KR`, `SG`, `AP`, `NA`, `UK`, `DE`, `RU`, `AU`, etc.).
- `pubkey_hex` (optional on `federated_hubs`): Include your 64-character hex Ed25519 public key if your Hub issues offline passports.

---

## Option B: Register a Dynamic Mirror Directly on `dmrun.org`

For fast, zero-PR mirror onboarding (or self-managed nodes that come and go):

```sh
# 1. Register your mirror (dmrun.org probes <url>/api/v1/pubkey immediately)
curl -X POST https://dmrun.org/api/v1/mirrors/register \
  -H 'Content-Type: application/json' \
  -d '{
    "url": "https://mirror.example.org",
    "operator": "MyCommunity",
    "region": "EU",
    "note": "Community edge mirror"
  }'

# 2. Periodic keep-alive (e.g. every 6-12 hours via cron/systemd)
curl -X POST https://dmrun.org/api/v1/mirrors/verify \
  -H 'Content-Type: application/json' \
  -d '{"url": "https://mirror.example.org"}'
```

Healthy registered mirrors appear immediately at `https://dmrun.org/api/v1/mirrors` and inside `https://dmrun.org/api/v1/servers`.

---

## Related Directories

- [`hub/byond-auth/`](byond-auth/README.md) — Minimal DM world for one-click BYOND ckey verification.
- [`services/cf-hub/`](../services/cf-hub/README.md) — Cloudflare Workers + D1 Hub & mirror server source.
- [`ops/nginx-hub-mirror.conf`](../ops/nginx-hub-mirror.conf) — Ready-to-use Nginx reverse-proxy mirror template.
