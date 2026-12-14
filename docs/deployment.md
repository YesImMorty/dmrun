# Production Deployment Guide

This guide covers running DMRun in production using Docker or `systemd`, configuring TLS reverse proxies, observability, hot reload, authentication, and federated Hub registration.

## 1. Quick Configuration (`dmrun.toml`)

Run `dmrun init` in your game directory to generate a declarative `dmrun.toml` (auto-detecting `.dme` files, ports, auth mode, and optional Hub publishing), or pass flags directly to `dmrun run`.

### Security Checklist Before Going Public

1. **Audit `config/admins.txt`**: Remove upstream default administrator entries before opening a server to the public.
2. **Set admin & metrics tokens**: Configure `DMRUN_ADMIN_TOKEN` and `DMRUN_METRICS_TOKEN`.
3. **Terminate TLS at a reverse proxy**: Run `dmrun` behind Nginx/Caddy with `--behind-proxy` so `X-Forwarded-For` client IPs are handled safely.
4. **Apply connection & player caps**: Pass `--max-players <N>` and `--max-conns-per-ip <M>`.

## 2. Docker Deployment

Production multi-stage container templates are provided in [`ops/Dockerfile`](../ops/Dockerfile) and [`ops/docker-compose.yml`](../ops/docker-compose.yml):

```sh
docker build -f ops/Dockerfile -t dmrun:latest .
docker compose -f ops/docker-compose.yml up -d
```

Mount your game checkout read-only and bind a writable `data/` volume for caches, logs, and auth databases.

## 3. Linux `systemd` Deployment

1. Build with ThinLTO, `jemalloc`, and optional `jit`:
   ```sh
   CARGO_PROFILE_RELEASE_LTO=thin cargo build --locked --release --features jemalloc,jit -p dmrun
   (cd client && npm ci && npm run build)
   ```
2. Install the hardened template unit and logrotate config:
   ```sh
   sudo install -m 0644 ops/systemd/dmrun@.service /etc/systemd/system/dmrun@.service
   sudo install -m 0644 ops/logrotate/dmrun /etc/logrotate.d/dmrun
   sudo systemctl daemon-reload
   ```
3. Create `/etc/dmrun/<instance>.env`:
   ```env
   DMRUN_DME=/srv/dmrun/myworld/tgstation.dme
   DMRUN_ARGS="--lenient -D CBT --http 8380 --behind-proxy --max-players 120 --max-conns-per-ip 32"
   DMRUN_ADMIN_TOKEN=<random-hex-token>
   DMRUN_METRICS_TOKEN=<random-hex-token>
   ```
4. Enable and start:
   ```sh
   sudo systemctl enable --now dmrun@myworld.service
   ```

## 4. Reverse Proxy (Nginx)

Forward both HTTP and WebSocket traffic to DMRun's single `--http` port (replace `play.example.org` and `/play/` as needed):

```nginx
location /play/ {
    proxy_pass http://127.0.0.1:8380/;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_read_timeout 3600s;
}
```

For operating a community Hub/Release cache mirror in front of `https://dmrun.org`, see [`ops/nginx-hub-mirror.conf`](../ops/nginx-hub-mirror.conf) and [`ops/sync-dmrun-releases.sh`](../ops/sync-dmrun-releases.sh).

## 5. Health Probes & Observability

- **Liveness**: `GET /healthz`
- **Readiness**: `GET /readyz`
- **Status JSON**: `GET /status`
- **Prometheus Metrics**: `GET /metrics` (protected by `Authorization: Bearer $DMRUN_METRICS_TOKEN` when set)

Track `dmrun_binary_savefile_warnings_total` for the first mutation of each loaded legacy binary save tree. A positive change calls for a persistence check. Repeated opens can count the same path again. The counter has no player or path labels. See [offline save validation](byond-compat.md#4-savefiles).

Alert rules and a Grafana dashboard are included in [`ops/prometheus/dmrun-alerts.yml`](../ops/prometheus/dmrun-alerts.yml) and [`ops/prometheus/grafana-dashboard.json`](../ops/prometheus/grafana-dashboard.json).

## 6. Hot Reload and Staged Upgrades

- **Live DM and asset reload**. Use `--hot-reload` or request a reload via `POST /admin/reload` or `SIGUSR1`. Check the reload report for changes that require a reboot. Existing coroutines finish on the previous version while new calls use updated proc code.
- **Browser client refresh**. Publish updated static assets with [`tools/publish-web.py`](../tools/publish-web.py). Schedule any client refresh notification for a suitable window.
- **Server binary upgrade**. Use [per-role staging](role-release.md) for explicitly managed Linux instances. [The launcher](../ops/dmrun-stage-bin.sh) now requires role and instance arguments and rejects the old two-positional-argument invocation. It never adopts a running service. Rehearse in a disposable loopback namespace. Verify the fallback binary and matching save generation separately. Existing services that follow a shared symlink may still select a changed binary at the next `world.Reboot()`. Keep their active link fixed until a planned migration.
- **Studio deployment**. Deploy prepares a separate checkout. After a controller failure consult [the recovery procedure](studio-recovery.md) before restarting anything. Unknown admission or storage state can block rollback.
- **Listener configuration**. `DMRUN_BIND` controls the game HTTP, separate WebSocket, BYOND Topic and native listeners together. An empty value or `*` still selects the IPv4 wildcard. Use an explicit IP or `localhost` for restricted interfaces and check all proxy and client paths. Studio's own `--bind` governs the control plane separately.
- **Optional idle update**. If a forced savefile flush returns an error, the runtime keeps serving and waits for another full idle interval. Legacy binary saves can still accept changes only in memory. Confirm persistence with a separate readback process before relying on automatic updates. See [Studio prewarming and round-end checks](studio-and-toolchain.md#prewarming-and-round-end-updates).

### A world that initializes after `world/New`

If the game continues loading its map after startup, set
`DMRUN_READY_WHEN` in the **instance's** environment. For example, many
`/tg/station`-derived codebases expose `Master.init_stage_completed=4`
once subsystem initialization finishes (verify the field and its stable
value in your codebase first). Other games can use any existing integer
global, such as `map_loaded=1`. Omitting the variable keeps ordinary
unsupervised startup behavior. A headless run does not use this gate.

The [reader](../server/src/readiness.rs) accepts one ASCII identifier or
`GLOBAL.MEMBER`, then `=` and a signed decimal integer from −16,777,216 to
16,777,216, with no spaces. It reads existing values at tick boundaries
without invoking DM code. Invalid syntax, an unknown global or a field
name that occurs on no type stops startup before `world/New`. If the
configured object never appears, its type lacks the field or the exact
number never occurs, the server keeps waiting. A standalone server has
no automatic timeout. Use the instance log, `/healthz` and `/readyz`
together. Do not restart a busy game on the basis of a 503 alone.

While waiting, the world ticks and health checks can succeed. Player
admission stays closed, `/readyz` reports HTTP 503 with `booting`, and
Hub heartbeats have not started. The condition latches once, so a later
controller reset cannot disconnect players. A supervised candidate
also waits for background startup work to finish and for Studio's
[explicit opening decision](studio-recovery.md#candidate-readiness-and-timeouts).
See the [loopback tests](../server/tests/round_start.rs) for listener
coverage. Rehearse login after the gate on a disposable world.

### Waiting rooms and round changes

While a world is starting, held for Studio verification or closing, its
`/status` returns `admission_open: false` and an `admission_phase` string from
the same gate sample. The values are `booting`, `verifying` and `shutting_down`.
During a hold, booting takes precedence until initialization completes.
Closing always takes precedence. Clients should fall back to the generic
closed message on a missing or unknown phase. Open worlds omit both fields
to preserve the old response shape. A missing field on an older server
carries no guarantee. Both game listeners still enforce admission at the
server. Player capacity is separate from this lifecycle signal.

The CF Hub claim probe declines a world whose status explicitly reports
`admission_open: false` even when HTTP succeeds. Authenticated heartbeats
with that value also hide a world from fresh listings. A retiring
heartbeat worker checks for shutdown before making its first claim or
sending an online update. Previously sent requests, cached directory
entries and server TTLs can still outlive the process.

A successful managed reboot first seals admission and sets `/readyz` to
HTTP 503. Existing clients then receive the reboot notice. A failed save
barrier leaves the current world serving. HTTP Hub workers use the existing
notice interval to send a best-effort offline update. The restart does not
wait for those network requests. A remote directory may therefore show an
earlier snapshot until a new heartbeat or expiry. The new round registers
only after startup and any verification hold have cleared.

The launcher offers a refresh for a reachable but closed station. Players
choose to join again after it opens. A game page already waiting to resume
a prior session polls status separately. Its auto-entry checkbox can pause
that request. See [`tests/deployment.mjs`](../tests/deployment.mjs) for
the full local reboot sequence.

## 7. Authentication & Federated Hub

The standalone Rust Hub exposes the read-only launcher directory at `GET /api/v1/servers` and the unfiltered live snapshot at `GET /servers.json`. Both report timestamps in milliseconds. Use an explicit directory URL when hosting under a path prefix. For a cross-origin Web launcher, configure allowed origins on those public read routes at your reverse proxy. Existing `/api/servers` and `/api/hub/servers` responses keep their original format and seconds-based timestamps. Registration and heartbeat APIs still differ between the Rust Hub and the Worker. A successful list request only verifies directory access.

DMRun supports multiple authentication modes (`--auth-mode`):

- **Legacy token binding**: First browser to claim a key receives a locally stored secret token (`data/dmrun-accounts.json`).
- **Email + verification / password reset**: SQLite-backed accounts (`data/dmrun-auth.sqlite`) with Resend or SMTP delivery.
- **Federated Hub Ed25519 Passports (`dmrp1`)**: Configure `DMRUN_HUB_PUBLIC_KEY` (and optional `--hub https://dmrun.org --public-url https://play.example.org/`) so players sign in once at a Hub and authenticate offline on your server.
  - Pure Hub accounts join with an `@dmrun` suffix (e.g. `alice@dmrun`), while BYOND-verified accounts keep their bare BYOND ckey (`alice`).
- **Self-Hosted Serverless Hub**: Deploy your own community Hub on Cloudflare Workers + D1 using [`services/cf-hub/`](../services/cf-hub/README.md) and [`hub/byond-auth/`](../hub/byond-auth/README.md).
- **Joining the Federated Hub & Mirror Network**: Add long-term bootstrap mirrors or independent federated Hubs via PR to [`hub/federation.json`](../hub/federation.json) (CI validates HTTPS, `/api/v1/servers`, and Ed25519 pubkey parity, then syncs on merge), or register dynamic mirrors directly via `POST https://dmrun.org/api/v1/mirrors/register`. See [`hub/README.md`](../hub/README.md) for details.
