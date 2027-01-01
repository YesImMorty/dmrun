<p align="center">
  <img src="client/brand/dmrun-mark.png" alt="DMRun logo" width="84" />
</p>

<h1 align="center">DMRun</h1>

<p align="center">
  <strong>A modern, fast, cross-platform engine and client for Space Station 13 &amp; DreamMaker worlds — no source rewrite required.</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <a href="https://dmrun.org"><img src="https://img.shields.io/badge/website-dmrun.org-f59e0b.svg" alt="Website: dmrun.org" /></a>
  <a href="https://marketplace.visualstudio.com/items?itemName=DMRun.vscode-dmrun"><img src="https://vsmarketplacebadges.dev/version-short/DMRun.vscode-dmrun.svg?color=2b67d5&amp;label=VS%20Code" alt="VS Code Marketplace" /></a>
  <a href="https://open-vsx.org/extension/dmrun/vscode-dmrun"><img src="https://img.shields.io/open-vsx/v/dmrun/vscode-dmrun?color=a60ee5&amp;label=Open%20VSX" alt="Open VSX Registry" /></a>
  <a href="https://www.npmjs.com/package/@dmrun/mcp"><img src="https://img.shields.io/npm/v/%40dmrun%2Fmcp?color=cb3837&amp;label=%40dmrun%2Fmcp" alt="npm: @dmrun/mcp" /></a>
</p>

<p align="center">
  <a href="README_zh.md">简体中文</a> ·
  <a href="https://dmrun.org">Download &amp; Hub</a> ·
  <a href="https://marketplace.visualstudio.com/items?itemName=DMRun.vscode-dmrun">VS Code Extension</a> ·
  <a href="docs/architecture.md">Architecture</a> ·
  <a href="docs/extensions.md">Extensions</a> ·
  <a href="docs/deployment.md">Deployment</a> ·
  <a href="docs/byond-compat.md">BYOND Interop</a> ·
  <a href="docs/ss14-hub.md">SS14 Hub</a>
</p>

---

DMRun runs unmodified DreamMaker (`.dme`) projects — including full-size Space Station 13 codebases like `/tg/station`, NovaSector, and Goonstation — on a 64-bit Rust server with modern browser and desktop clients.

![DMRun Native Desktop Client running Space Station 13 with Soft Ray Shadows and Display Settings](docs/showcase-native.png)

## Why DMRun?

### For Players
- **Play in your browser or on desktop** — Jump straight into a server from any modern browser with zero install, or use the Windows / Linux desktop app for smooth 60–144+ FPS GPU rendering, spatial audio, and direct play for both DMRun and BYOND Hub (`byond://`) servers.
- **Built-in replays** — Watch full-round server replays or save your own POV clips, scrub the timeline, follow any player, and view recorded chat and status panels.
- **Optional modern visuals** — Enjoy soft ray-cast shadows, smooth lighting, subtle bloom, and optional non-grid movement — or switch to **Crisp Pixel** / **Performance** anytime for the classic BYOND look and great performance on integrated GPUs.
- **Multi-language UI** — Switch interface language on the fly without leaving the game.

### For Server Hosts
- **Built for big rounds** — 64-bit Rust runtime with no 32-bit memory cap, up to **157× faster** than BYOND 516 on `bench.dme` with Cranelift JIT, built-in `rust-g`, so one server can smoothly hold hundreds of players.
- **Live hot-reload & fast round changes** — Update DM code, sprites, skins, and translations mid-round without kicking players; use pre-warmed memory standby and world snapshots to cut round restarts down to seconds.
- **Web Operator Console (DMRun Studio)** — Manage servers, branches, PR test-merges, hot configs, live players, and round replays from one browser dashboard with role-based tokens.
- **Works with BYOND 516** — Let browser, desktop, and classic `DreamSeeker` players play together on the same server, or bridge browsers to an existing `DreamDaemon` server.
- **SS14 Launcher & Hub support** — Let official Space Station 14 Launcher players join your DMRun SS13 server directly and optionally list your server on SS14 Hubs ([SS14 Hub guide](docs/ss14-hub.md)).
- **Community mirrors & federated hubs** — Communities can run their own hubs and regional download/directory mirrors with automatic failover.

### For Mappers & Developers
- **Edit live server maps in real time** — Open maps in DMRun Studio's World Builder, pull live regions (including random Lavaland/space ruins) straight from a running server, tweak tiles and push changes live with zero restart, inspect runtime variables with **Live VV**, and preview changes side-by-side in a live WebGPU viewport — with built-in read-only disk protection for production servers.
- **All-in-one creator suite & IDE extensions** — Built-in `.dmi` sprite editor, GAGS palette previewer, `.dmm` map inspector & engineering linter, plus the official [**DMRun VS Code Extension**](https://marketplace.visualstudio.com/items?itemName=DMRun.vscode-dmrun) (with bundled `dmrun`, `dmrun-lsp`, `dmrun-dap`, full icon-rendered DMM viewer, DMI studio, and 8-language UI), Zed extension, and a unified **MCP server & AI Agent plugin** (`dmrun-lsp --mcp`).

## Showcase

### Live World Map Editing on a Running Server

Edit a live station or pulled Lavaland ruin in **DMRun Studio World Builder**, preview the running game side-by-side in a split WebGPU viewport, inspect/edit runtime atoms in **Live VV**, and push map changes straight into the live server without restarting:

![DMRun Studio World Builder editing a live server map with Split WebGPU Viewport and Live VV](docs/showcase-live-edit.png)

### Zero-Install Browser Client

Open a link and play right away with WebGPU/WebGL2 rendering, soft shadows, full TGUI windows, and dark-mode panels:

![DMRun Web Client running Space Station 13 in the browser](docs/showcase-web.png)

### Unified Launcher & Studio

Browse community servers, launch desktop or browser sessions in one click, and open the Operator Console or creator tools directly inside the app:

![DMRun Unified Launcher and DMRun Studio](docs/showcase-ecosystem.png)

## Editor Extensions & AI Assistant Support

Build, edit maps and sprites, and debug DreamMaker worlds directly from your favorite editor or AI coding assistant:

- **VS Code / Cursor / Windsurf / VSCodium**: Install DMRun from the [Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=DMRun.vscode-dmrun) or [Open VSX](https://open-vsx.org/extension/dmrun/vscode-dmrun) for code intelligence, live debugging, built-in map and sprite editors, and one-click world launch & hot reload. ([Details](tools/vscode-dmrun/README.md))
- **Zed**: Native DreamMaker language support (`tools/zed-dmrun`).
- **AI Coding Assistants (Antigravity, Claude Code, Cursor, Codex, OpenCode)**: Let your AI inspect code, check and edit maps/sprites, debug live servers, and verify changes automatically:
  - **Antigravity**: One-line install with auto-updates — `npx -y @dmrun/mcp@latest install-plugin`
  - **Claude Code**: `/plugin marketplace add sernseek/dmrun`
  - **Other AI tools**: Run `npx -y @dmrun/mcp@latest` ([Setup guide](tools/dmrun-agent-plugin/README.md))

## Performance vs. BYOND 516

| Workload | BYOND 516 / Legacy | DMRun | Improvement |
| --- | --- | --- | --- |
| **DM script benchmark** ([`bench.dme`](examples/bench/bench.dme), 1M iterations) | **2.67 s** (`DreamDaemon 516.1689`) | **0.017 s** (Cranelift JIT) | **157× faster** |
| **Large SS13 codebase parse** (255×255 ~29k-file `.dme`) | **37.5 s** (`DreamMaker 516.1689`) | **3.3 s** cold / **0.16 s** warm cache | **11× cold / >200× warm** |
| **300 active moving players** (`examples/hello/hello.dme`) | Legacy 32-bit single-thread | **300/300** joined in **0.1 s**, **0** overruns, **211 MB** RAM | Scales to **300+ players** |
| **200 concurrent players on 255×255 SS13** | ~3–4 GB 32-bit cap; heavy lag >100–150 | **200/200** connected in **1.0 s**, **0.5 ms** p95 tick, **969 MB** RAM | Smooth high-pop rounds |
| **Movement bandwidth** (27 frames) | 106 KB (uncompressed full snapshots) | **1.7 KB** (binary delta + deflate) | **-98% traffic** |

*DM script and parse numbers measured on Linux x86_64 (Intel Core i7-12800HX) release builds (`--features jemalloc,jit`, thin LTO) against stock BYOND 516.1689 (5–7 run medians; DMRun script times include `.dme` parse and JIT compile). The 200/300-player concurrency benchmarks were measured on DMRun's WebSocket / DMRun native client protocol; stock BYOND DreamSeeker (`--byond-native`) compatibility bridge performance is tracked separately. Real capacity depends on the codebase, map, hardware, and player activity.*

## Optional Modern Enhancements

Every enhancement below is opt-in — unmodified BYOND worlds keep classic tile behavior by default (see the [Extension & Interface Contract](docs/extensions.md) for DMRun's 3-layer boundary between silent engine optimizations and opt-in primitives):

- **Real-Time Lighting & Soft Shadows** — Dynamic wall/pillar/airlock shadows, smooth lighting, and subtle bloom; every effect can be toggled per player in Settings.
- **Free Non-Grid Movement** — Smooth pixel-level movement (`step_x`/`step_y`/`step_size`) with fluid interpolation and built-in sprite-geometry natives; hosts can disable globally (`DMRUN_PIXEL_MOVEMENT=0`) and players can toggle smoothing anytime. See the MIT starter kit in [`examples/pixel-movement/`](examples/pixel-movement/README.md) and the [Pixel Movement Integration Guide](docs/pixel-movement.md).
- **True Pixel Collision** — Accurate bounding boxes (`bound_*`, `bounds()`, `obounds()`) for worlds that opt in, with zero overhead on standard tile objects.

## BYOND Hub & Direct Play

- **Browse & join BYOND servers** — Open the **BYOND Hub** tab in the DMRun Desktop Client to browse live Space Station 13 servers and connect directly to `byond://` servers without installing DreamSeeker.
- **Local BYOND account sign-in** — Sign in with your BYOND account directly from the desktop launcher; credentials are sent only to BYOND and never shared with DMRun servers.
- **DreamSeeker-compatible BYOND ads** — When joining public BYOND servers, DMRun follows the same behavior as DreamSeeker: BYOND's official ad screen is shown to everyone except active BYOND Members (and is skipped on local/LAN servers).
- **List your DMRun server on BYOND Hub** — Server hosts can enable BYOND Hub listing and visibility directly in DMRun Studio when running with native BYOND compatibility enabled.

## Communities on DMRun

- **TianGuan13 (天关13)** — [spacestation14cn.com](https://spacestation14cn.com)

Running a public server or regional mirror on DMRun? Add it via [`hub/federation.json`](hub/federation.json) or open a PR to list your community here. See [`hub/README.md`](hub/README.md) for mirror setup.

## Quick Start

### Prerequisites
- **Rust** (stable)
- **Node.js 22.13+** (Node 24 LTS recommended) & **npm**
- Linux, Windows, or macOS (Nix users can run `nix develop`)

### Run the Sample World

```sh
cargo build --locked --release -p dmrun
(cd client && npm ci && npm run build)

./target/release/dmrun run examples/hello/hello.dme --http 8380
```

Open `http://127.0.0.1:8380/` in your browser.

### Run an Existing SS13 / DM Project

```sh
./target/release/dmrun run /path/to/tgstation.dme --lenient -D CBT --http 8390
```

For production Linux builds with jemalloc + Cranelift JIT:

```sh
CARGO_PROFILE_RELEASE_LTO=thin cargo build --locked --release --features jemalloc,jit -p dmrun
```

### Common Modes

| Goal | Command |
| --- | --- |
| **Web + Native server** | `dmrun run world.dme --http 8380` |
| **Browser + DreamSeeker together** | `dmrun run world.dme --http 8380 --byond-native 8382 --byond-topic 8382` |
| **Bridge browsers to DreamDaemon** | `dmrun bridge byond://host:port --guest --http 8384` |
| **Launch DMRun Studio** | `dmrun studio --http 8400` |

## Documentation & Project Map

- **Key folders**: `server/` (64-bit DM server & compiler), `client/` (Web client & unified Flat UI shell), `native-client/` (Windows/Linux desktop app), `studio/` & `crates/dmrun-studio/` (DMRun Studio & World Builder), `tools/` (VS Code extension, Zed extension, `dmrun-lsp` / `dmrun-dap` / `--mcp`, `@dmrun/mcp` launcher, `dmrun-agent-plugin`, packager, installers), `ops/` (Docker, systemd, Nginx, Prometheus).
- **Guides**:
  - [Architecture](docs/architecture.md) · [Extension & Interface Contract](docs/extensions.md) · [BYOND 516 Interop](docs/byond-compat.md) · [Opt-In Pixel Movement](docs/pixel-movement.md)
  - [Production Deployment](docs/deployment.md) · [Packaging & Installers](docs/packaging.md)
  - [Studio & Toolchain](docs/studio-and-toolchain.md) · [DMM Editing API](docs/dmm-edit.md)
  - [Studio Recovery & Prewarming](docs/studio-recovery.md) · [Role Staging](docs/role-release.md) · [Release Gates](docs/release-gates.md)

## Testing

```sh
cargo test --workspace --locked
cargo test --locked --manifest-path native-client/Cargo.toml --no-default-features --lib
(cd client && npm run typecheck && npm test)
node --test studio/test/*.test.mjs
node tools/vscode-dmrun/test/extension.test.mjs
node --test tools/dmrun-mcp/test/mcp-launcher.test.mjs
```

## Contributing, Security & License

- Contributions: [CONTRIBUTING.md](CONTRIBUTING.md) · Security reports: [SECURITY.md](SECURITY.md)
- Licensed under the [MIT License](LICENSE).
- Sample sprites in [`examples/hello/icons/`](examples/hello/icons/LICENSE.txt) and [`tests/diff/icons/`](tests/diff/icons/LICENSE.txt) come from `/tg/station` / NovaSector ([CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)). Vendored crates in [`server/vendor/`](server/vendor/) retain their own MIT / Apache-2.0 licenses.
