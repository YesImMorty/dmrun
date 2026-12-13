<p align="center">
  <img src="client/brand/dmrun-mark.png" alt="DMRun logo" width="84" />
</p>

<h1 align="center">DMRun</h1>

<p align="center">
  <strong>An independent, high-performance Rust runtime and GPU client ecosystem for unmodified DreamMaker (BYOND) worlds.</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <a href="README_zh.md">简体中文</a> ·
  <a href="https://dmrun.org">Web Portal</a> ·
  <a href="docs/architecture.md">Architecture</a> ·
  <a href="docs/deployment.md">Deployment</a> ·
  <a href="docs/byond-compat.md">BYOND Interop</a>
</p>

---

DMRun compiles and executes unmodified `.dme` DreamMaker codebases (including large Space Station 13 codebases such as `/tg/station`, NovaSector, and Goonstation) on a standalone Rust server, with:

- **Built-in Web Client (`client/`)** — TypeScript client with WebGPU / WebGL2 / Canvas rendering, TGUI and `.dmf` skin windows, particle emitters, WebAudio + tracker music, and delta/binary view streaming.
- **Cross-Platform Native Desktop Client (`native-client/`)** — Rust + `wgpu` + OS-composited WebView (WebView2 / WebKitGTK) desktop client with built-in launcher, spatial audio, auto-updater with delta patches, and `dmrun://` protocol handling.
- **BYOND 516 Interoperability** — Connect browsers and stock `DreamSeeker` clients to the same DMRun server (`--byond-native`), bridge browsers to stock `DreamDaemon` servers (`dmrun bridge`), exchange `world.Export()` / `world.Topic()` packets, and read BYOND 516 binary savefiles.
- **Per-Player Runtime Localization** — Interpolated DM strings preserve their template and arguments until client output, keeping canonical DM semantics intact while rendering each player's chosen locale.
- **Complete Developer & Operator Ecosystem** — Built-in `dmrun-lsp` / `dmrun-dap`, VS Code extension, `.dmrunpkg` bundler, DMRun Studio web console (Operator / Developer / Atelier DMI-GAGS-DMM tools), hot reload, Prometheus metrics, and a Serverless Cloudflare Workers Hub (`services/cf-hub/`).

![DMRun Native Desktop Client running Space Station 13 with GPU 2D DDA Soft Ray Shadows and Display Settings](docs/showcase-native.png)

## Showcase

### Browser Web Client (Zero-Install WebGPU / WebGL2)

Join any DMRun world straight from a modern browser with GPU 2D DDA soft ray shadows, HDR bloom, ACES filmic tone mapping, surface specular highlights, full TGUI windows, and dark-mode chat/stat panels:

![DMRun Web Client running Space Station 13 in the browser with Soft Ray Shadows and Picture Effects](docs/showcase-web.png)

### Unified Launcher & DMRun Studio

Discover community stations across federated hubs, launch native or browser sessions with one click, and edit `.dmi` sprites, GAGS configs, and `.dmm` maps with live hot-reload in DMRun Studio:

![DMRun Unified Launcher and DMRun Studio side-by-side](docs/showcase-ecosystem.png)

## Quick Start

### Prerequisites

- **Rust** (stable)
- **Node.js 22+** and **npm**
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
- Compiled object trees and GAGS pixel caches are stored in `data/dmrun-cache/` (override with `DMRUN_CACHE_DIR`, disable with `--no-cache` or `DMRUN_CACHE=0`).
- Use `--hot-reload` (or `POST /admin/reload` / `SIGUSR1`) to reload modified DM procs, media, skins, and translations without restarting the round.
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
├── hub/byond-auth/         # Minimal DM world for BYOND one-click ckey verification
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
- **[Production Deployment](docs/deployment.md)** — Docker, systemd, reverse proxy, Prometheus/Grafana monitoring, hot reload, zero-downtime upgrades, auth, and federated Hub.
- **[Client & Server Packaging](docs/packaging.md)** — Building portable server bundles, Linux/Windows desktop installers, Nix packages, delta patches, and custom presets.
- **[Studio & Developer Toolchain](docs/studio-and-toolchain.md)** — DMRun Studio, `dmrun-lsp`, `dmrun-dap`, VS Code extension, and `dmrun-pack`.

## Testing

```sh
# Rust workspace unit & integration tests
cargo test --workspace

# Native desktop client headless unit tests
cargo test --manifest-path native-client/Cargo.toml --no-default-features --lib

# Web client TypeScript check & unit tests
(cd client && npm run typecheck && npm test)

# Studio, Serverless Hub, and VS Code extension tests
node --test studio/test/studio.test.mjs
node --test services/cf-hub/test/hub.test.mjs
(cd tools/vscode-dmrun && node test/extension.test.mjs)

# BYOND differential tests (requires DreamMaker & DreamDaemon 516)
DM=/path/to/DreamMaker DD=/path/to/DreamDaemon bash tests/difftest.sh
```

## Contributing & Security

- Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- Report security issues privately as described in [SECURITY.md](SECURITY.md).

## License

Licensed under the [MIT License](LICENSE).
