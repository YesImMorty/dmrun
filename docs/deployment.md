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

Alert rules and a Grafana dashboard are included in [`ops/prometheus/dmrun-alerts.yml`](../ops/prometheus/dmrun-alerts.yml) and [`ops/prometheus/grafana-dashboard.json`](../ops/prometheus/grafana-dashboard.json).

## 6. Hot Reload & Zero-Downtime Upgrades

- **Live DM / Asset Reload**: Run with `--hot-reload` or send `POST /admin/reload` (or `SIGUSR1`). Existing coroutines finish on the previous version while new calls use the updated proc code.
- **Browser Client Refresh**: Publish updated static assets with [`tools/publish-web.py`](../tools/publish-web.py) and optionally notify active browsers via `POST /admin/reload-client`.
- **Server Binary Upgrade**: Stage the new binary atomically with [`ops/dmrun-stage-bin.sh`](../ops/dmrun-stage-bin.sh) and call `POST /admin/arm-upgrade`; the server swaps into the new binary cleanly on the next `world.Reboot()`.

## 7. Authentication & Federated Hub

DMRun supports multiple authentication modes (`--auth-mode`):

- **Legacy token binding**: First browser to claim a key receives a locally stored secret token (`data/dmrun-accounts.json`).
- **Email + verification / password reset**: SQLite-backed accounts (`data/dmrun-auth.sqlite`) with Resend or SMTP delivery.
- **Federated Hub Ed25519 Passports (`dmrp1`)**: Configure `DMRUN_HUB_PUBLIC_KEY` (and optional `--hub https://dmrun.org --public-url https://play.example.org/`) so players sign in once at a Hub and authenticate offline on your server.
  - Pure Hub accounts join with an `@dmrun` suffix (e.g. `alice@dmrun`), while BYOND-verified accounts keep their bare BYOND ckey (`alice`).
- **Self-Hosted Serverless Hub**: Deploy your own community Hub on Cloudflare Workers + D1 using [`services/cf-hub/`](../services/cf-hub/README.md) and [`hub/byond-auth/`](../hub/byond-auth/README.md).
- **Joining the Federated Hub & Mirror Network**: Add long-term bootstrap mirrors or independent federated Hubs via PR to [`hub/federation.json`](../hub/federation.json) (CI validates HTTPS, `/api/v1/servers`, and Ed25519 pubkey parity, then syncs on merge), or register dynamic mirrors directly via `POST https://dmrun.org/api/v1/mirrors/register`. See [`hub/README.md`](../hub/README.md) for details.
