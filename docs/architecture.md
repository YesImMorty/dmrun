# DMRun Architecture

DMRun is structured as a modular Rust workspace paired with a TypeScript web frontend and a standalone Rust desktop client.

## 1. Workspace Crates

| Crate | Path | Responsibility |
| --- | --- | --- |
| `dmrun-lang` (`dm`) | `server/lang/` | Self-contained DM lexer, preprocessor (`FILE_DIR`, macros, `#if`), parser, constant folder, typed object tree, and DMI metadata reader. |
| `dmrun-core` | `crates/dmrun-core/` | Low-level primitives: `Sym(u32)` string interning, atomic persistence, cached file readers, settings, HTTP listener helpers, and graceful shutdown. |
| `dmrun-protocol` | `crates/dmrun-protocol/` | BYOND 516 wire codecs, resource protocol, binary view (`DMRB` v1) codec, and `.dmf` skin tree parser. |
| `dmrun-media` | `crates/dmrun-media/` | In-process implementations of `rust-g` media/procedural/git/sound/SQL extensions. |
| `dmrun-ops` | `crates/dmrun-ops/` | Authentication (email/verification/SSO/Ed25519 `dmrp1` passports), federated Hub client, sync relay, host operations, and Prometheus `/metrics`. |
| `dmrun-atelier` | `crates/dmrun-atelier/` | Pure-Rust DMI sprite codec, GAGS greyscale previewer, and DMM map inspector. |
| `dmrun-studio` | `crates/dmrun-studio/` | HTTP/SSE control plane for managing server fleets, hot reload, profiling, diffing, and Atelier endpoints. |
| `dmrun-client-core` | `crates/dmrun-client-core/` | Shared pure-Rust client algorithms (animation timing, glide/interpolation, `screen_loc`, audio attenuation, browser/macro rules). |
| `dmrun` | `server/` | Main runtime executable: bytecode VM + optional Cranelift JIT, coroutine scheduler, GC, world/turf/view engine, HTTP/WS server, and BYOND bridge. |
| `dmrun-client` | `native-client/` | Independent Cargo workspace for the cross-platform GPU desktop client (`wgpu` + `egui` + OS-composited WebView + `rodio`). |
| `dmrun-lsp` / `dmrun-dap` | `tools/dm-lsp/` | DreamMaker Language Server and Debug Adapter backed by `dmrun-lang`. |
| `dmrun-pack` | `tools/dm-pack/` | Deterministic `.dmrunpkg` world bundler and BYOND `.rsc` archive inspector. |

## 2. Server Execution Engine (`server/`)

### Compiler, Bytecode VM & Optional JIT
- Source files are parsed once from the `.dme` entry point into a typed object tree and cached as `.dmrunc` alongside dependency hashes (default: `data/dmrun-cache/`).
- Procs compile to register/stack bytecode (`vm_code.rs`, `vm_comp.rs`) with adaptive quickening and optional Cranelift JIT (`--features jit`). Any unsupported edge syntax falls back transparently to the AST interpreter (`DMRUN_VM=off` forces AST mode for differential verification).

### Task Scheduler & Coroutines
- `sleep()`, `spawn()`, and `waitfor` run as stackful coroutines (`corosensei`) in `server/src/tasks.rs`.
- Mapped area/turf/movable `New()` calls execute as independent tasks so sleeping constructors never block initialization.

### Reference-Counted Garbage Collection (`server/src/gc.rs`)
- Tracks DM-owned references across locals, extra args, globals, object vars, lists/associations, tags, keyed mobs, containment, running frames, temporary expression roots, savefile caches, and queued spawns.
- Soft-deletes zero-refcount datums at statement boundaries while preserving cycles until broken (matching BYOND semantics).

### View Engine & Network Protocol
- Supports full JSON snapshots, incremental `view=delta` diffs, and compact binary `DMRB` v1 views (`?view=bin`), plus WebSocket streaming DEFLATE and HTTP Brotli/gzip/WebP/Opus negotiation.
- Sends the full plane graph (render targets, relays, plane filters, particle sets, and lighting backdrops) to clients.
- Supports per-player rich-text localization: interpolated strings preserve templates and arguments so DM logic sees canonical English while each player receives localized output.

## 3. Clients

### Browser Client (`client/`)
- Renderer auto-selects **WebGPU**, falling back cleanly to **WebGL2** and **Canvas 2D** (`?renderer=webgpu|webgl|canvas`).
- Implements BYOND plane compositing, masked `BLEND_MULTIPLY`, bloom/outline/shadow filters, particle emitters, TGUI and `.dmf` skin windows, and WebAudio with a Tracker module worklet.
- Also builds two embedded web bundles consumed by the native client and serverless portal:
  - `client/dist/native-shell/` — launcher & in-game UI shell inside `native-client`'s WebView.
  - `client/dist/launcher-web/` — standalone Web Launcher portal served by `services/cf-hub/`.

### Native Desktop Client (`native-client/`)
- Renders the game world via `wgpu` (Vulkan / DX12 / Metal) with `egui` overlays and a single hardware-composited OS WebView (`WebView2` on Windows, `WebKitGTK 4.1` on Linux) for TGUI, chat, and launcher views.
- Supports offline Ed25519 Hub passports (`dmrp1`), federated directory discovery, signed auto-updates (`dmrrel1`) with `.dmrpatch` binary deltas, and embedded DMRun Studio access.
