<p align="center">
  <img src="client/brand/dmrun-mark.png" alt="DMRun logo" width="84" />
</p>

<h1 align="center">DMRun</h1>

<p align="center">
  <strong>An independent, high-performance Rust runtime and GPU client ecosystem for unmodified DreamMaker (BYOND) worlds.</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <a href="https://dmrun.org"><img src="https://img.shields.io/badge/website-dmrun.org-f59e0b.svg" alt="Website: dmrun.org" /></a>
  <a href="README_zh.md">简体中文</a> ·
  <a href="https://dmrun.org">Official Website</a> ·
  <a href="docs/architecture.md">Architecture</a> ·
  <a href="docs/deployment.md">Deployment</a> ·
  <a href="docs/byond-compat.md">BYOND Interop</a>
</p>

---

DMRun runs unmodified DreamMaker (`.dme`) worlds — including full-scale Space Station 13 codebases like `/tg/station`, NovaSector, and Goonstation — on a modern 64-bit Rust server, with:

- **Fast 64-Bit Server (`server/`)** — Runs DM code ~9× faster than BYOND 516, with no 32-bit memory ceiling. Built to host **hundreds of players on one server**, with built-in `rust-g` and optional Cranelift JIT.
- **Live DM Code & Asset Hot Reload** — Patch DM procs, `.dmi` sprites/media, `.dmf` skins, and translations **while a round is live** (`--hot-reload`, `POST /admin/reload`, or `SIGUSR1`) without rebooting or kicking players. Changes compile off-thread and swap cleanly between ticks: in-flight coroutines finish on their existing frames while new calls immediately execute the updated DM code.
- **Live Server Map Editing & Real-Time Push (DMRun Studio Atelier)** — Edit `.dmm` station maps visually in the World Builder and **push tile changes live into a running server** with zero restart or player disconnect, pull live world state back for lossless `.dmm` saving, inspect and edit runtime atoms/vars with **Live VV**, snapshot & rewind world state, and preview changes side-by-side in an embedded **Split WebGPU Viewport**.
- **In-Memory Snapshot Boot & Few-Second Round Restarts** — Combines persistent `.dmrunc` compile caches (**0.15 s** warm parse), automatic `--fast-init` subsystem boot acceleration, and structured `.dmsnap` world-heap snapshots (`--save-snapshot` / `--load-snapshot`) that restore the pre-initialized world straight into memory — skipping `world/New()` and turning round changes into **just a few seconds**.
- **Ultra-Compact Deterministic Round Replays** — Records entire rounds into zlib-compressed `.dmreplay` binary archives (`--record-replay` / `--replay`) using the deterministic RNG seed, compact player input/session events, and periodic SHA-256 state checkpoints. A full round takes **very little disk space** compared to video or frame dumps, adds zero overhead when disabled, and enables exact playback and bug reproduction.
- **Zero-Install Web Client (`client/`)** — Play straight in a modern browser with hardware-accelerated graphics, optional soft shadows and lighting effects, full TGUI windows, dark mode, and audio.
- **Native Desktop Client (`native-client/`)** — Cross-platform Windows & Linux app with modern GPU acceleration (60–144+ FPS), a built-in server launcher, and spatial audio.
- **Federated Hub & Full Mirror Support** — No single point of failure: communities can self-host independent federated hubs, and everything — server listings, web portal, and client downloads — works seamlessly through regional mirrors with automatic failover.
- **Optional Modern Features (All Toggleable)** — Turn on **real-time lighting & shadows**, **free non-grid movement**, and **real object collision** whenever you want, or leave them off for 100% classic tile-based BYOND behavior.
- **BYOND 516 Interop** — Let browser players and stock `DreamSeeker` clients join the same server (`--byond-native`), bridge browsers to an existing `DreamDaemon` server (`dmrun bridge`), and read BYOND 516 savefiles.
- **Built-In Creator & Host Tools** — Per-player live localization, VS Code extension with LSP & debugger, `.dmrunpkg` packaging, and DMRun Studio (server manager + sprite/GAGS/map editor).

![DMRun Native Desktop Client running Space Station 13 with Soft Ray Shadows and Display Settings](docs/showcase-native.png)

## Performance vs. BYOND 516

Legacy 32-bit BYOND servers struggle with CPU bottlenecks, a ~3–4 GB memory ceiling, and heavy time dilation once population climbs past 100–150 players. DMRun replaces both the server runtime and the rendering/network stack so a single server can comfortably handle **hundreds of concurrent players**.

| Benchmark | Stock BYOND 516 / Baseline | DMRun | Difference |
| --- | --- | --- | --- |
| **DM script execution** ([`bench.dme`](examples/bench/bench.dme), 1M loop iterations) | ~3.5 s (`DreamDaemon 516.1688`) | **0.39 s** (even faster with optional JIT) | **~8.9× faster (-89% time)** |
| **Large SS13 codebase startup** (full 255×255 `/tg/station`-class `.dme`) | 25–60+ s typical full compile | **5.3 s** cold / **0.15 s** cached parse (**2.8 s** full boot) | **-97% warm parse time** |
| **300 active players moving at once** (`examples/hello/hello.dme`) | Legacy 32-bit single-threaded server | **300/300** joined in **0.1 s**, **0** tick overruns, **211 MB** RAM | Scales smoothly to **300+ players** |
| **200 concurrent connections on full 255×255 SS13** | 32-bit ~3–4 GB RAM ceiling; heavy lag above 100–150 players | **200/200** connected in **1.0 s**, **0.5 ms** steady p95 tick, **969 MB** RAM | Connection test on one map |
| **Movement network traffic** (27 frames) | 106 KB (uncompressed full snapshots) | **1.7 KB** (binary delta + compression) | **-98% bandwidth** |

*These historical measurements used a standard Linux x86_64 release build without the optional Cranelift JIT. The [script benchmark](examples/bench/bench.dme) is available for repeat runs. Measure connections, time to the first playable frame and sustained movement separately. Capacity depends on the world, map, hardware and player workload.*

## Showcase

### Browser Web Client (Play Without Installing)

Join any DMRun server right from your browser with smooth lighting, soft ray-cast shadows, full TGUI windows, and dark-mode chat and status panels:

![DMRun Web Client running Space Station 13 in the browser with Soft Ray Shadows and Picture Effects](docs/showcase-web.png)

### Unified Launcher & DMRun Studio

Browse servers, join via desktop or browser in one click, manage fleets, and edit `.dmi` sprites, GAGS assets, and `.dmm` maps — including **live map editing pushed directly into a running server** with side-by-side Split WebGPU preview and Live VV inspection:

![DMRun Unified Launcher and DMRun Studio side-by-side](docs/showcase-ecosystem.png)

## Optional Features (Toggle On or Off Anytime)

Every enhancement below is completely optional. Existing tile-based BYOND worlds run with classic behavior out of the box, and servers or players can switch these features on or off individually:

### 1. Real-Time Lighting & Shadows
Walls, pillars, windows, and airlocks can cast smooth, real-time line-of-sight shadows, paired with optional smooth lighting, subtle bloom, surface highlights, and filmic color grading. Players can toggle **Soft Ray Shadows** or any visual effect individually in Settings — or pick **Performance** (great for integrated GPUs) or **Crisp Pixel** for the classic BYOND look.

### 2. Free Non-Grid Movement (No Tile Snapping)
Break free from stiff tile-by-tile movement with smooth pixel-level movement (`step_x`, `step_y`, `step_size`) and fluid interpolation even over high-ping connections. Classic grid-based worlds remain completely unaffected unless they opt in. Hosts can disable it globally (`DMRUN_PIXEL_MOVEMENT=0`) or per world/mob, and players can toggle **Smooth Movement** and **Movement Prediction** directly in client settings.

### 3. Real Object Collision
Instead of treating every object as a rigid full tile, worlds can opt into true pixel-accurate bounding boxes (`bound_x`, `bound_y`, `bound_width`, `bound_height`), multi-tile oversized objects, and accurate hit/overlap checks (`bounds()`, `obounds()`, `bounds_dist()`). Only objects with custom bounds or pixel movement use this path — standard tile objects keep classic BYOND collision with zero extra overhead.

## Federated Hub & Mirrors

Communities can run a [Worker Hub](services/cf-hub/) or a [Rust Hub](docs/deployment.md#7-authentication--federated-hub). Both provide a read-only launcher directory. Registration and heartbeat APIs still differ. The desktop and Web launchers use the first available directory in mirror priority order. The registry and parallel merge utilities support independent Hubs, but the default launchers do not yet aggregate every issuer.

- **Add a Federated Hub or Bootstrap Mirror via PR**: Edit [`hub/federation.json`](hub/federation.json) and open a Pull Request. CI automatically verifies HTTPS, directory health, and cryptographic key parity, then syncs bootstrap mirrors to `dmrun.org` on merge.
- **Dynamic Mirror Self-Registration**: Mirrors can also register and refresh directly via `POST https://dmrun.org/api/v1/mirrors/register` with zero PR overhead. See [`hub/README.md`](hub/README.md).

## Communities on DMRun

- **TianGuan13** — [spacestation14cn.com](https://spacestation14cn.com)

Running a public community on DMRun? Feel free to register with the federated hub or open a PR to add your community here.

## Quick Start

### Prerequisites

- **Rust** (stable)
- **Node.js 22.13+** (Node.js 24 LTS recommended) and **npm**
- Linux/macOS/Windows (a Nix flake devShell is also provided via `nix develop`)

### Run the Demo World from Source

```sh
# Build server and browser client
cargo build --locked --release -p dmrun
(cd client && npm ci && npm run build)

# Start the sample bilingual world
./target/release/dmrun run examples/hello/hello.dme --http 8380
```

Open `http://127.0.0.1:8380/` in your browser. Join with two tabs using English and Simplified Chinese to observe live per-player localization.

### Run an Existing DM / SS13 World

```sh
# Example: /tg/station or NovaSector codebase
./target/release/dmrun run /path/to/tgstation.dme --lenient -D CBT --http 8390
```

- Pass `-D NAME[=VALUE]` for preprocessor defines (e.g. `-D CBT`), or declare defaults in `dmrun.toml` / `dmrun.json`.
- Compiled object trees and GAGS pixel caches are stored in `data/dmrun-cache/` (override with `DMRUN_CACHE_DIR`, pre-build via `dmrun prewarm`, or disable with `--no-cache` / `DMRUN_CACHE=0`).
- Use `--hot-reload` (or `POST /admin/reload` / `SIGUSR1`) to hot-patch modified DM procs, media, skins, and translations live without restarting the round.
- Use `--save-snapshot world.dmsnap` and `--load-snapshot world.dmsnap` to capture and restore a pre-initialized world heap straight into memory for few-second startups and round restarts (paired with automatic `--fast-init` empty-world boot acceleration).
- Use `--record-replay round.dmreplay` to record a full round in minimal storage, and `--replay round.dmreplay --replay-verify` (or `--replay-inspect`) for deterministic playback and checksum verification.
- For headless benchmarking or CI checks: `dmrun run world.dme --headless --fast --ticks 1000`.

### Production Build (Linux with jemalloc + Cranelift JIT)

```sh
CARGO_PROFILE_RELEASE_LTO=thin cargo build --locked --release --features jemalloc,jit -p dmrun
(cd client && npm ci && npm run build)
```

## Interoperability & Connectivity

| Mode | Command | Clients |
| --- | --- | --- |
| **DMRun Server (Web + Native)** | `dmrun run world.dme --http 8380` | Browser (`http://host:8380/`) & `dmrun-client` |
| **Mixed Browser + DreamSeeker** | `dmrun run world.dme --http 8380 --byond-native 8382 --byond-topic 8382` | Browser, `dmrun-client`, and stock BYOND `DreamSeeker` (`byond://host:8382`) |
| **Bridge to Stock DreamDaemon** | `dmrun bridge byond://host:port --guest --http 8384` | Browser via `http://127.0.0.1:8384/` (`--guest`, `--named`, `--auth`, `--auth-profiles`) |
| **Cross-World State Sync** | `DMRUN_SYNC_TOKEN=<secret> dmrun sync --http 8392` | Bidirectional JSON relay with `examples/sync/adapter.dm` |

See [docs/byond-compat.md](docs/byond-compat.md) for authentication modes, `rust-g` / FFI extension support, savefile migration, and compatibility boundaries.

## Repository Layout

```text
dmrun/
├── server/                 # DMRun server binary (`dmrun`), VM/JIT, GC, world, net, bridge
│   └── lang/               # Self-contained DreamMaker lexer, preprocessor, parser, DMI reader
├── crates/
│   ├── dmrun-core/         # Shared primitives, interner, persistence, HTTP/shutdown helpers
│   ├── dmrun-protocol/     # BYOND 516 wire codecs, resource protocol, .dmf skin engine
│   ├── dmrun-media/        # Built-in rust-g media, noise, cave, git, sound, and SQL backends
│   ├── dmrun-ops/          # Auth (email/SSO/Ed25519 passports), Hub client, sync, Prometheus metrics
│   ├── dmrun-client-core/  # Pure-Rust client algorithms shared across native & web
│   ├── dmrun-atelier/      # DMI sprite codec, GAGS previewer, DMM map inspector
│   └── dmrun-studio/       # DMRun Studio control plane API & fleet manager
├── client/                 # TypeScript browser client, native-shell, and launcher-web bundles
├── native-client/          # Cross-platform Rust desktop client (wgpu + egui + WebView + Rodio)
├── studio/                 # DMRun Studio web frontend
├── services/cf-hub/        # Serverless Community Hub & Release CDN (Cloudflare Workers + D1)
├── hub/                    # Federated Hub & mirror registry (federation.json) + BYOND auth world
├── tools/
│   ├── dm-lsp/             # DreamMaker Language Server (dmrun-lsp) & Debug Adapter (dmrun-dap)
│   ├── dm-pack/            # Portable .dmrunpkg bundler & .rsc inspector
│   ├── vscode-dmrun/       # VS Code extension for DM language, debugging & Studio
│   ├── byondapi/           # Out-of-process 32/64-bit BYONDAPI extension host
│   └── installers/         # Linux (.run/.deb/.rpm/AppImage) & Windows (NSIS) packaging
├── ops/                    # Dockerfile, docker-compose, systemd, Nginx mirror, Prometheus/Grafana
├── nix/                    # Nix package definition (`nix build .#dmrun-client`)
├── examples/               # Sample worlds (`hello`, `sync`, `bench`)
├── tests/                  # BYOND differential tests (`tests/diff/`), savefile, rust-g & integration tests
└── docs/                   # Architecture, BYOND interop, deployment, packaging & toolchain guides
```

## Documentation

- **[Architecture](docs/architecture.md)** — Workspace crates, DM compiler & bytecode/JIT VM, reference-counted GC, rendering pipelines, and shared client core.
- **[BYOND 516 Compatibility](docs/byond-compat.md)** — Native listener, `dmrun bridge`, Topic/Export, savefiles, built-in `rust-g`, FFI extension host, and known limits.
- **[Production Deployment](docs/deployment.md)** — Docker, systemd, reverse proxy, Prometheus/Grafana monitoring, hot reload, staged upgrades, auth, and federated Hub.
- **[Client & Server Packaging](docs/packaging.md)** — Building portable server bundles, Linux/Windows desktop installers, Nix packages, delta patches, and custom presets.
- **[Studio & Developer Toolchain](docs/studio-and-toolchain.md)** — DMRun Studio, World Builder, `dmrun-lsp`, `dmrun-dap`, VS Code extension, and `dmrun-pack`.
- **[DMM / TGM Editing API](docs/dmm-edit.md)** — Studio region read and byte-preserving `.dmm` export endpoints.
- **[Studio Recovery & Prewarming](docs/studio-recovery.md)** — Handling interrupted deployments, parser prewarming, Windows round handoffs, and storage locks.
- **[Per-Role Service Staging](docs/role-release.md)** — Isolated per-instance binary staging and rollback via `ops/dmrun-stage-bin.sh`.
- **[Release Qualification Checks](docs/release-gates.md)** — CI gates, offline browser asset verification, and desktop release publication checks.

## Testing

```sh
# Rust workspace unit & integration tests
cargo test --workspace --locked

# Native desktop client headless unit tests
cargo test --locked --manifest-path native-client/Cargo.toml --no-default-features --lib

# Web client TypeScript check & unit tests
(cd client && npm run typecheck && npm test)

# Studio, Serverless Hub, Federation Registry, and VS Code extension tests
node --test studio/test/*.test.mjs
node --test services/cf-hub/test/hub.test.mjs
node --test hub/federation.test.mjs && node hub/validate-federation.mjs
(cd tools/vscode-dmrun && node test/extension.test.mjs)

# Optional Chromium layout & renderer tests (requires local Chromium / Chrome)
DMRUN_CHROMIUM="$(command -v chromium)" npm --prefix client run test:layout
DMRUN_CHROMIUM="$(command -v chromium)" npm --prefix client run test:studio
DMRUN_CHROMIUM="$(command -v chromium)" node --test studio/test/world-renderer.mjs

# BYOND differential tests (requires DreamMaker & DreamDaemon 516)
DM=/path/to/DreamMaker DD=/path/to/DreamDaemon bash tests/difftest.sh
```

## Contributing & Security

- Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- Report security issues privately as described in [SECURITY.md](SECURITY.md).

## License

DMRun source code is licensed under the [MIT License](LICENSE).

Third-party exceptions:

- Example and differential-test sprite sheets in [`examples/hello/icons/`](examples/hello/icons/LICENSE.txt) and [`tests/diff/icons/`](tests/diff/icons/LICENSE.txt) are copied unmodified from `/tg/station` / NovaSector under [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/).
- Vendored crates and license notices under [`server/vendor/`](server/vendor/) (`tiny_http`, `dbpnoise`, and `RUST-G-LICENSE`) retain their original licenses (MIT / Apache-2.0).
