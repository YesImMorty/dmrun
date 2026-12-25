# DMRun Architecture

DMRun is structured as a modular Rust workspace paired with a TypeScript web frontend and a standalone Rust desktop client.

## 1. Workspace Crates

| Crate | Path | Responsibility |
| --- | --- | --- |
| `dmrun-lang` (`dm`) | `server/lang/` | Self-contained DM lexer, preprocessor (`FILE_DIR`, macros, `#if`), parser, constant folder, typed object tree, and DMI metadata reader. |
| `dmrun-core` | `crates/dmrun-core/` | Low-level primitives: `Sym(u32)` string interning, atomic persistence, cached file readers, settings, HTTP listener helpers, and graceful shutdown. |
| `dmrun-protocol` | `crates/dmrun-protocol/` | BYOND 516 wire codecs, resource protocol, binary view (`DMRB` v1 + optional `EXT2` trailer) codec, `.dmrec` (`DMRREC1`) replay archive format, and `.dmf` skin tree parser. |
| `dmrun-media` | `crates/dmrun-media/` | In-process implementations of `rust-g` media/procedural/git/sound/SQL extensions. |
| `dmrun-ops` | `crates/dmrun-ops/` | Authentication (email/verification/SSO/Ed25519 `dmrp1` passports), federated Hub client, sync relay, host operations, and Prometheus `/metrics`. |
| `dmrun-atelier` | `crates/dmrun-atelier/` | Pure-Rust DMI sprite codec, GAGS greyscale previewer, and DMM map inspector. |
| `dmrun-studio` | `crates/dmrun-studio/` | HTTP/SSE control plane for managing server fleets, hot reload, profiling, diffing, and Atelier endpoints. |
| `dmrun-client-core` | [`crates/dmrun-client-core/`](../crates/dmrun-client-core/) | Pure-Rust client algorithms and lighting reference math with a `wasm32-unknown-unknown` interface. |
| `dmrun` | `server/` | Main runtime executable: bytecode VM + optional Cranelift JIT, coroutine scheduler, GC, world/turf/view engine, HTTP/WS server, and BYOND bridge. |
| `dmrun-client` | `native-client/` | Independent Cargo workspace for the cross-platform GPU desktop client (`wgpu` + `egui` + OS-composited WebView + `rodio`). |
| `dmrun-lsp` / `dmrun-dap` | `tools/dm-lsp/` | DreamMaker Language Server and Debug Adapter backed by `dmrun-lang`. |
| `dmrun-pack` | [`tools/dm-pack/`](../tools/dm-pack/) | Streams deterministic `.dmrunpkg` payloads through gzip during packing, verification and extraction. Reads BYOND `.rsc` records incrementally. |

## 2. Server Execution Engine (`server/`)

### Compiler, Bytecode VM & Optional JIT
- Source files are parsed once from the `.dme` entry point into a typed object tree and cached as `.dmrunc` alongside dependency hashes (default: `data/dmrun-cache/`).
- The [compiler](../server/src/vm_comp.rs) translates procs to [register/stack bytecode](../server/src/vm_code.rs) with adaptive quickening and optional Cranelift JIT (`--features jit`). Unsupported syntax falls back to the AST interpreter. Set `DMRUN_VM=off` to force AST mode for differential verification.

### Task Scheduler & Coroutines
- `sleep()`, `spawn()`, and `waitfor` run as stackful coroutines (`corosensei`) in `server/src/tasks.rs`.
- Mapped area/turf/movable `New()` calls execute as independent tasks so sleeping constructors never block initialization.

### Reference-Counted Garbage Collection (`server/src/gc.rs`)
- Tracks DM-owned references across locals, extra args, globals, object vars, lists/associations, tags, keyed mobs, containment, running frames, temporary expression roots, savefile caches, and queued spawns.
- Soft-deletes zero-refcount datums at statement boundaries while preserving cycles until broken (matching BYOND semantics).

### View Engine, Network Protocol & Round Resilience
- Supports full JSON snapshots, incremental `view=delta` diffs, and compact binary `DMRB` v1 views (`?view=bin`, plus opt-in `?ext2=1` trailing `0xE2` extension for input acknowledgement, solid wall occlusion bitmaps, visible lights, and eye-step fractions), plus WebSocket streaming DEFLATE and HTTP Brotli/gzip/WebP/Opus negotiation.
- Sends the full plane graph (render targets, relays, plane filters, particle sets, and lighting backdrops) to clients.
- Scales across heterogeneous 200+ player networks via isolated telemetry lanes, per-client adaptive view decimation, 4,096-entry LOS caching, multi-threaded RTT-adaptive QUIC view rescue, bounded `/auth` and asset worker queues, and paced initial full-view delivery.
- Supports per-player rich-text localization: interpolated strings preserve templates and arguments so DM logic sees canonical English while each player receives localized output.
- The [world grid](../server/src/world/grid.rs) tracks opacity revisions per Z level and per 16×16 chunk. Visibility caches can reuse results when an opaque turf changes on another level.
- [Warm next-round standby](../server/src/standby.rs) pre-warms either a compressed golden snapshot (Tier 1) or a live standby thread (Tier 2) in memory and signals clients for jittered seamless warm-round rejoin without clearing cached client atlases.
- [Visual round replays](../server/src/replay_visual.rs) stream authoritative `DMRREC1` (`.dmrec`) archives asynchronously with crash-proof `.pending/*.dmrec.partial` durability, HTTP Range streaming, and automatic startup recovery.
- The [lag-spike flight recorder](../server/src/flight_recorder.rs) maintains a rolling 30-second ring buffer and asynchronously exports structured incident bundles (`manifest.json`, `ticks.json`, `stacks.folded`, `heap-summary.json`) under `/admin/incidents`.

### Engine–Game Interface Contract

DMRun maintains a strict **3-layer boundary** between engine internals and DreamMaker game code (documented in full in [`docs/extensions.md`](extensions.md)):

1. **Layer 1 — Silent Engine Optimizations**: Universal runtime, networking, visibility, BYOND-aligned `/client/New()` first-view timing, generic input-driven early view flush (`DMRUN_EARLY_INPUT_VIEW`), and Studio pre-flip compile gate + persistent LKG rollback—all with zero DM source changes.
2. **Layer 2 — Minimal Stable Extension Primitives**: Strictly namespace-isolated (`dmrun_*` / `DMRUN_*`), capability-gated lifecycle callbacks (`dmrun_on_hot_reload`, `dmrun_on_warm_promote`), cached geometry/spatial acceleration natives, sub-tile step writers, and diagnostic movement tracing (`DMRUN_CAP_MOVEMENT_TRACE`).
3. **Layer 3 — Optional Community Reference Modules**: Gameplay-level integrations (such as opt-in pixel movement in [`docs/pixel-movement.md`](pixel-movement.md)) layered cleanly above Layer 2 with `#ifdef DMRUN` graceful BYOND fallbacks.

### Windows and Linux runtime

- The [tick wait](../crates/dmrun-core/src/shutdown.rs) checks for shutdown between bounded sleeps. Windows uses a high-resolution waitable timer when available. Console events on Windows and termination signals on Linux request graceful cleanup on the world thread.
- [HTTP file ETags](../server/src/net/http_asset.rs) use file metadata and the requested range. Windows reads volume, file index, write time and size from the open handle in O(1) time with respect to file length. [WebSocket teardown](../server/src/net.rs) shuts down the socket to unblock the reader before joining its thread.
- [World SQLite connections](../server/src/database.rs) request WAL mode, normal synchronization and a busy timeout. On Windows, Studio starts supervised processes suspended and assigns them to [kill-on-close Job Objects](../crates/dmrun-studio/src/job.rs) before resuming them.

## 3. Clients

### Shared core and shell

The desktop client links [`dmrun-client-core`](../crates/dmrun-client-core/src/lib.rs) directly. Its [Wasm ABI](../crates/dmrun-client-core/src/wasm_abi.rs) exposes 47 exported algorithms to JavaScript. The Web bundle retains TypeScript implementations verified against the Wasm module. The core defines graphics presets, pixel-level movement prediction and C1 critically-damped reconciliation, 2D spatial acoustics and 8-sector acoustic HUD ring geometry, volumetric scatter reference math, precision interaction lens anchoring, color-matrix chains clamped after each pass, `.dmrec` replay decoding, and helpers for expanding run-length encoded (RLE) view order and applying pose deltas. It also handles animation, glide, `screen_loc` and macro rules.

Web and Native Shell extend [`InGameShellController`](../client/src/ingame-shell.ts) for chat, commands, TGUI, skin windows, submaps, unified `Replays` playback (`Alt+F9` POV clip recording), 8-sector spatial acoustic HUD cues, and jittered warm-round rejoin. Host adapters route messages to the browser connection or the desktop bridge. Both shells use [`SettingsOverlay`](../client/src/settings-overlay.ts) and the [F4 Live Inspector](../client/src/devtools.ts). Available diagnostics depend on the host.

### Lighting, Raytraced Shadows & Volumetrics

The [Rust reference equations](../crates/dmrun-client-core/src/graphics_quality.rs) describe the enhanced GPU paths. Presets control which passes run.

1. Convert IEC sRGB to linear light. Smooth the lighting plane across samples on the same side of a wall, then apply the emissive cutout so its edges stay sharp.
2. Use solid walls and closed airlocks to seed the Jump-Flood Signed Distance Field (SDF) for 2D raytraced shadows and multi-bounce global illumination (GI). [Web GI](../client/src/ultra-pipeline.ts) (WebGPU 16-ray compute RC and WebGL2 16-ray IGN + À-Trous) and [native Radiance Cascades](../native-client/src/render/radiance_cascades.rs) trace SDF soft-penumbra shadows and Beer–Lambert energy-conserving indirect bounce, plus optional volumetric flashlight beams and drifting dust motes packed into the shadow buffer.
3. Scale indirect light by the receiving surface and cap it at the remaining channel headroom. Black stays black. Emissive-only bloom in linear light uses the mask or bright saturated sources, excluding unmasked neutral whites. A soft shoulder protects highlights before conversion back to sRGB.

### Browser client

The [WebGPU compositor](../client/src/wgpu-compositor.ts) batches instanced sprites across multiple textures. WebGL2 and Canvas 2D provide fallbacks. The main connection uses WebSocket. [View Rescue](../client/src/view-rescue.ts) can use an auxiliary WebTransport/QUIC connection when negotiated. The [tracker AudioWorklet](../client/src/tracker.ts) streams full libopenmpt playback, including pattern loops, seeking and rate changes.

The Web build also produces `client/dist/native-shell/` for the desktop WebView and `client/dist/launcher-web/` for the Hub portal.

### Native desktop client

The `wgpu` renderer batches sprites in the Mega-Atlas and schedules passes through the [Render Graph](../native-client/src/render/render_graph.rs). The [WebView host](../native-client/src/native_webview/mod.rs) layers WebView2 over a DX12 swapchain with DirectComposition on Windows. Linux uses a GTK overlay with a BGRA map surface and transparent WebKitGTK. [3A spatial acoustics](../native-client/src/audio.rs) account for walls, vacuum, stereo panning and reverb.

The launcher integrates Studio, federated discovery, SSO, offline Ed25519 Hub passports (`dmrp1`) and signed updates (`dmrrel1`) with optional `.dmrpatch` deltas. See the [desktop release checks](release-gates.md).
