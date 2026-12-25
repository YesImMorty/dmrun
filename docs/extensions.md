# DMRun Extension & Interface Contract

DMRun runs unmodified DreamMaker (`.dme`) and Space Station 13 worlds out of the box. When a community or codebase wants to opt into DMRun-specific capabilities—such as hot-reload callbacks, warm-standby promotion hooks, pixel-resolution geometry primitives, or browser movement diagnostics—the engine enforces a strict **3-layer interface contract** so that:

1. Unmodified BYOND 516 codebases automatically receive engine performance, networking, and reliability improvements with zero DM edits.
2. Any DM-visible engine extension is namespace-isolated, capability-gated, minimal, and safe to compile and run under stock BYOND.
3. Gameplay-level integrations stay in modular, optional DM libraries above the engine rather than leaking codebase-specific assumptions into Rust.

---

## 1. The 3-Layer Interface Philosophy

| Layer | Where It Lives | DM Source Changes | Responsibility |
| --- | --- | --- | --- |
| **Layer 1 — Silent Engine Optimizations** | `server/`, `crates/`, `client/`, `native-client/` | **Zero** (default on, or external host config) | Universal runtime, networking, visibility, rendering, and operational improvements that assume no codebase-specific types or gameplay rules. |
| **Layer 2 — Minimal Stable Extension Primitives** | `server/src/natives/`, `server/src/hot_reload.rs`, `server/src/standby.rs`, `server/src/world/move_trace.rs` | **Opt-in, capability-gated** (`#ifdef DMRUN` / `#ifdef DMRUN_CAP_*`) | Small, stable `dmrun_*` / `DMRUN_*` surface for lifecycle callbacks, cached Rust geometry/spatial queries, sub-tile step writes, and diagnostics. |
| **Layer 3 — Optional Community Reference Modules** | [`examples/pixel-movement/`](../examples/pixel-movement/README.md) or downstream game repos | **Modular DM layer** (`#ifdef DMRUN` + runtime toggle) | Gameplay systems (swept pixel collision, corner correction, beam reflection, vehicles, custom hooks) that degrade gracefully to stock BYOND. |

---

## 2. Layer 1 — Silent Engine Optimizations (Default, Zero DM Changes)

**Core rule:** Anything that benefits all BYOND/SS13 codebases without assuming codebase-specific datum paths, subsystem layouts, or gameplay conventions belongs silently in the engine. Game code should never have to add `#ifdef DMRUN` workarounds just to get fast execution, responsive viewports, or safe deployments.

Key Layer 1 capabilities enabled automatically (or configured strictly outside DM source via CLI flags, environment variables, `dmrun.toml`, or `dmrun.json`):

- **BYOND-aligned `/client/New()` first-view timing**: Initial viewport delivery follows BYOND's lifecycle—waiting until `/client/New()` establishes the client's `mob`/`eye` rather than racing partial join state—so unmodified codebases see consistent first-frame views across browser, desktop, and native `DreamSeeker` clients.
- **Generic input-driven early view flush (`DMRUN_EARLY_INPUT_VIEW`)**: Engine-managed, codebase-agnostic early viewport publication driven directly by player input/movement rather than hardcoding game-specific observer or input-controller paths. Supersedes the legacy observer-specific scheduler hooks deprecated in [Section 3.4](#34-deprecated-scheduler-hooks-backward-compatible-only).
- **Compiler, Bytecode VM & Optional Cranelift JIT**: Incremental `.dmrunc` parser caching, adaptive quickening bytecode VM, optional Cranelift JIT (`--features jit`), and 64-bit reference-counted GC ([`docs/architecture.md`](architecture.md)).
- **Spatial Indexing & Visibility Caching**: Per-Z and per-16×16-chunk opacity revision tracking ([`server/src/world/grid.rs`](../server/src/world/grid.rs)), 4,096-entry LOS cache, and automatic oversized-atom spatial indexing.
- **Delta & Binary View Wire Protocol**: Incremental JSON `view=delta` diffs, compact binary `DMRB` v1 (`?view=bin` + opt-in `?ext2=1`), WebSocket streaming DEFLATE, HTTP Brotli/gzip/WebP/Opus negotiation, and RTT-adaptive QUIC View Rescue.
- **Studio Pre-Flip Compile Gate & Persistent LKG Rollback**: Before switching active engine symlinks or arming a self-update, DMRun Studio validates the staged binary via `dmrun prewarm` against every eligible managed instance ([`crates/dmrun-studio/src/operator/mod.rs`](../crates/dmrun-studio/src/operator/mod.rs)) and automatically rolls back to the persisted Last-Known-Good (LKG) release if a cold-started instance hits its crash limit ([`crates/dmrun-studio/src/platform_update.rs`](../crates/dmrun-studio/src/platform_update.rs)). See [`docs/studio-recovery.md`](studio-recovery.md).
- **External Declarative Ops Switches**: Readiness fences (`DMRUN_READY_WHEN` in [`server/src/readiness.rs`](../server/src/readiness.rs)), `[warm_standby]` trigger/wait/sandbox rules in `dmrun.toml` ([`server/src/standby.rs`](../server/src/standby.rs)), and `dmrun.json` compatibility overrides ([`server/src/compat.rs`](../server/src/compat.rs))—all configured externally without editing `.dm` files.

---

## 3. Layer 2 — Minimal Stable Extension Primitives (Capability-Gated)

Every Layer 2 API in DMRun follows four design rules:

1. **Strict namespace isolation (`dmrun_*` / `DMRUN_*`)**: Every engine extension proc, callback, client variable, and preprocessor macro starts with `dmrun_` or `DMRUN_`. Standard BYOND semantics, built-in procs, and object hierarchies are never altered for unmodified worlds.
2. **Capability detection & graceful BYOND fallback**: Extensions are gated behind compile-time defines (`#ifdef DMRUN` via `dmrun.json` / `-D DMRUN`, or engine-injected `#ifdef DMRUN_CAP_*`) and/or runtime version probes (such as `dmrun_pixel_movement_enabled("pixel_ops_version")`), so the same codebase compiles cleanly under DreamMaker 516 and degrades safely on older DMRun builds.
3. **Stable high-level primitives, never internal scheduler details**: Layer 2 exposes durable geometric, lifecycle, and diagnostic contracts—not internal tick phases, input-queue lanes, or game-specific controller paths.
4. **Minimal surface area**: A new Layer 2 primitive is introduced only when the capability cannot be delivered silently in Layer 1 (for example, exposing cached Rust sprite alpha masks, engine lifecycle notifications, or host-gated sub-tile step writes).

### Compile-Time Macros

| Macro | Source | Purpose |
| --- | --- | --- |
| `DMRUN` | Project `dmrun.json` (`"defines": ["DMRUN"]`) or `-D DMRUN` | Opt-in gate for project hooks and Layer 2 pixel/lifecycle extensions. Stock BYOND `dm` ignores `dmrun.json`, so `#ifdef DMRUN` blocks compile out cleanly under BYOND 516. |
| `DMRUN_CAP_MOVEMENT_TRACE` | Automatically predefined by DMRun ([`server/src/lib.rs`](../server/src/lib.rs)) | Signals availability of `dmrun_begin_move_trace()` and `dmrun_finish_move_trace()`. |
| `DMRUN_CAP_EARLY_OBSERVER_VIEW` | Predefined only when `DMRUN_OBSERVER_EARLY_VIEW=1` | **Deprecated.** See [Section 3.4](#34-deprecated-scheduler-hooks-backward-compatible-only). |
| `DMRUN_CAP_INPUT_OBSERVER_VIEW` | Predefined only when `DMRUN_INPUT_OBSERVER_VIEW=1` | **Deprecated.** See [Section 3.4](#34-deprecated-scheduler-hooks-backward-compatible-only). |

---

### 3.1 Lifecycle & Operations Hooks

Lifecycle hooks are **optional engine → DM callbacks** defined by the game. If a world does not define them, DMRun skips them with zero overhead; on stock BYOND they are ordinary uncalled procs (and can optionally be wrapped in `#ifdef DMRUN`).

#### `/world/proc/dmrun_on_hot_reload(list/info)`

Defined in [`server/src/hot_reload.rs`](../server/src/hot_reload.rs).

- **When invoked**: Immediately after a hot-reload batch commits cleanly (`needs_reboot` is empty) and reloads at least one proc or variable (`procs_reloaded > 0 || vars_reloaded > 0`).
- **Target override**: Defaults to `dmrun_on_hot_reload` on `/world`. Operators can change or disable it (empty string) via `--hot-reload-post-proc`, `DMRUN_HOT_RELOAD_POST_PROC`, or Studio's hot-reload configuration (`post_reload_proc`). Accepted target formats: `/world/proc/<name>`, `/world/<name>`, `/proc/<name>`, `/<name>`, or bare `<name>` (resolves on `/world`).
- **Payload (`list/info`)**: Associative DM list containing five keys:

| Key | DM Type | Description & Exact Format |
| --- | --- | --- |
| `info["structural_reload"]` | `num` (`0` or `1`) | `1` if the batch applied structural proc-chain or new-variable additions; `0` for body-only proc updates. |
| `info["changed_files"]` | `list` of `text` | Relative paths of source files modified in this reload batch (e.g. `"code/game/foo.dm"`). |
| `info["new_vars"]` | `list` of `text` | Newly installed variables formatted as `<owner>/var/<name>` (e.g. `"/datum/controller/global_vars/var/my_cache"`, or `"/var/<name>"` for root globals). |
| `info["new_procs"]` | `list` of `text` | Newly added procs formatted as `<owner>/proc/<name>` (e.g. `"/datum/controller/global_vars/proc/InitGlobalmy_cache"`, or `"/proc/<name>"` for global procs). |
| `info["reloaded_procs"]` | `list` of `text` | Deduplicated list of recompiled proc targets formatted as `<owner>/<name>` for type procs or `/proc/<name>` for global procs. |

- **Execution & error isolation**: Runs in its own task with an unbounded tick budget (`vm.budget = 0`, restored afterward). Any runtime error inside the hook is captured, logged, reported in the reload response (`post_reload_hook_error`, `warnings`), and reflected in `/status` (`hot_reload.last_post_reload_hook_error`) without crashing the world or rolling back the reload.

#### `/world/proc/dmrun_on_warm_promote()`

Defined in [`server/src/standby.rs`](../server/src/standby.rs).

- **Signature**: `/world/proc/dmrun_on_warm_promote()` (takes **no arguments**).
- **When invoked**: Called once inside `admit_promoted()` immediately after a warm-standby candidate (Tier 1 golden snapshot or Tier 2 live / `round-end` standby) promotes to the live round—after `standby_mode` is cleared, the Copy-on-Write filesystem overlay has been promoted, `/readyz` and player admission are open, and round-swap metrics have advanced.
- **Execution & error isolation**: Invoked only if the world defines a non-builtin `/world/proc/dmrun_on_warm_promote()`. Runs with an unbounded tick budget (`vm.budget = 0`, restored afterward); runtime errors are logged (`[standby] post-promote hook dmrun_on_warm_promote failed: ...`) without aborting promotion.
- **Typical use**: Re-enabling or firing live-only side effects that were intentionally sandboxed during standby prewarm (such as opening writable round-log handles, dispatching round-start webhooks, or refreshing live database connections).

---

### 3.2 Pixel, Geometry & Spatial Acceleration Primitives

Dispatched in [`server/src/natives/dispatch_global.rs`](../server/src/natives/dispatch_global.rs) and implemented in [`server/src/natives/pixel_ops.rs`](../server/src/natives/pixel_ops.rs), [`server/src/natives/movement.rs`](../server/src/natives/movement.rs), and [`server/src/world/movement.rs`](../server/src/world/movement.rs).

All geometry primitives share the `32×32` centered coordinate convention documented in [`docs/pixel-movement.md`](pixel-movement.md): tile `(tx, ty)` has world-pixel center `((tx - 1) * 32, (ty - 1) * 32)` and centered `step_x`/`step_y` offsets live in `[-16, 15]`.

#### Feature Probe & Host Switch

| Native Proc | Signature & Return | Behavior |
| --- | --- | --- |
| `dmrun_pixel_movement_enabled` | `dmrun_pixel_movement_enabled()` → `0 \| 1`<br>`dmrun_pixel_movement_enabled("pixel_ops_version")` → `4` | With no arguments, returns `1` unless the host set `DMRUN_PIXEL_MOVEMENT=0` (in which case it returns `0`, `dmrun_set_player_step`/`dmrun_set_cell_step` reject non-zero offsets, and `get_dist`/`get_dir` use grid-only paths). Passing `"pixel_ops_version"` returns the engine's native pixel-ops API version (currently `4`). |

#### Grid Escape Hatches

| Native Proc | Signature & Return | Behavior |
| --- | --- | --- |
| `dmrun_grid_dist` | `dmrun_grid_dist(a, b)` → `num` | Pure tile-grid Chebyshev distance `max(\|a.x - b.x\|, \|a.y - b.y\|)` ignoring `step_x`/`step_y` and oversized visual bounds (`-1` if `a == b`; `1.#INF` if either lacks map coordinates). Use when legacy tile rules must remain strictly grid-based even while pixel movement is enabled. |
| `dmrun_grid_dir` | `dmrun_grid_dir(a, b)` → `num` (`0..10`) | Pure tile-grid BYOND direction bitmask between `a` and `b`, ignoring sub-tile `step_x`/`step_y` offsets (`0` on same tile or missing coordinates). |

#### Sprite Geometry, Raycasting & Oversized Spatial Index

| Native Proc | Signature & Return | Behavior |
| --- | --- | --- |
| `dmrun_native_icon_alpha_box` | `dmrun_native_icon_alpha_box(icon, state, dir = 2, frame = 1)` → `list(min_x, min_y, max_x, max_y, w, h)` or `null` | Cached inclusive bounding box of non-transparent pixels in a DMI sprite state plus sprite dimensions `(w, h)`. Returns `null` if the icon/state is missing or fully transparent. |
| `dmrun_native_atom_transform_box` | `dmrun_native_atom_transform_box(atom, lx1, ly1, lx2, ly2, include_pixel_offset = 1, max_half = 512, cx_override = null, cy_override = null)` → `list(x1, y1, x2, y2)` or `null` | Transforms local box `[lx1, ly1, lx2, ly2]` through `atom.transform` into a world-pixel AABB, optionally adding `pixel_x + pixel_w` / `pixel_y + pixel_z`, clamping transformed half-extents to `max_half`, and optionally overriding world center `(cx, cy)`. |
| `dmrun_native_sprite_box_overlap` | `dmrun_native_sprite_box_overlap(atom, x1, y1, x2, y2, radius_fallback = 10)` → `0 \| 1` | Tests world-pixel AABB `[x1, y1, x2, y2]` against `atom`'s exact transformed non-transparent sprite alpha mask (or full `32×32` tile AABB for `/turf`s). Falls back to a transformed `[-radius_fallback, +radius_fallback]` box when no alpha mask is available. |
| `dmrun_native_sprite_ray_hit` | `dmrun_native_sprite_ray_hit(atom, x0, y0, x1, y1, pad = 2, radius_fallback = 10)` → `list(t, hx, hy, nx, ny)` or `null` | Casts segment `(x0, y0) → (x1, y1)` against `atom`'s transformed sprite alpha mask (or padded tile AABB for `/turf`s), returning parametric hit `t ∈ [0, 1]`, hit pixel `(hx, hy)`, and surface normal `(nx, ny)`. |
| `dmrun_native_oversized_atoms` | `dmrun_native_oversized_atoms(z)` → `list`<br>`dmrun_native_oversized_atoms(z, min_tx, min_ty, max_tx, max_ty)` → `list` | Returns live `/atom/movable` references on turf `loc`s on Z-level `z` whose icon (`w > 32` or `h >= 64`), `bound_width`/`bound_height` (`> 32`), or `transform` matrix (scaled `> 1.25` or translated `> 8px`) extends beyond one `32×32` tile. The 5-argument form queries the engine's 16×16-chunk spatial index for tile AABB `[min_tx..max_tx, min_ty..max_ty]`. |

#### Sub-Tile Step Writers

| Native Proc | Signature & Return | Behavior |
| --- | --- | --- |
| `dmrun_set_player_step` | `dmrun_set_player_step(mob, x, y)` → `0 \| 1` | Sets centered integer `step_x`/`step_y` (`-tw/2 .. tw/2 - 1`, i.e. `-16..15` on `32×32` tiles) on a client-controlled `/mob` standing on a `/turf`, invalidating cached appearance and syncing `bounds`. Game code retains full ownership of `loc` and collision. Passing `(0, 0)` clears `cell_step` back to tile center and succeeds even if no client is attached. |
| `dmrun_set_cell_step` | `dmrun_set_cell_step(atom, x, y)` → `0 \| 1` | Sets centered integer `step_x`/`step_y` (`-tw/2 .. tw/2 - 1`) on any unanchored `/atom/movable` standing on a `/turf` whose bounds fit within one tile (crates, closets, NPCs, vehicles). Passing `(0, 0)` clears `cell_step` back to tile center. |

For full coordinate rules, swept collision patterns, and the MIT starter library, see [`docs/pixel-movement.md`](pixel-movement.md).

---

### 3.3 Diagnostic & Movement Trace Primitives

Defined in [`server/src/lib.rs`](../server/src/lib.rs), [`server/src/world/move_trace.rs`](../server/src/world/move_trace.rs), and [`server/src/natives/dispatch_global.rs`](../server/src/natives/dispatch_global.rs).

Movement tracing lets browser clients correlate an individual `/client/Move()` attempt with the exact authoritative view packet that reflects it (used by the F4 Live Inspector). It is completely inactive unless the codebase opts in.

1. **Compile-time macro**: `DMRUN_CAP_MOVEMENT_TRACE` (automatically predefined by DMRun; undefined under stock BYOND).
2. **Client subscription flag**: Declare `/client/var/tmp/dmrun_trace_movement = FALSE`. When a browser client sends `{"t":"movement_trace","enabled":true}`, DMRun verifies that `/client` declares `dmrun_trace_movement`, toggles it to `TRUE`/`FALSE`, and replies with `{"t":"movement_trace_status","enabled":...}`. Native BYOND clients and worlds without the var ignore the request cleanly.
3. **Trace bracket procs**:

| Native Proc | Signature & Return | Behavior & Guards |
| --- | --- | --- |
| `dmrun_begin_move_trace` | `dmrun_begin_move_trace(client, body)` → `num` (`1..16777215`) or `null` | Starts a move-trace attempt for the current tick and returns an exact integer sequence token (`1..(2^24 - 1)`), or `null` if tracing is inactive. Requires `src == client`, an active browser trace subscription, `body == client.mob` (and `client.eye == body` if set), and `isturf(body.loc)`. |
| `dmrun_finish_move_trace` | `dmrun_finish_move_trace(client, token, pixel, accepted)` → `null` | Completes the matching token from the same tick on the same Z-level (displacement within one tile). `pixel` is `0` for grid movement or non-zero for pixel movement; `accepted` is `0` for rejected/blocked or non-zero for accepted. If net displacement is `(0, 0)`, immediately emits `{"t":"movement_trace_blocked","seq":token,"path":"blocked"\|"other"}`; otherwise attaches a one-shot `moveTrace` marker (`seq`, `path` in `"grid" \| "pixel-in-cell" \| "pixel-cross" \| "other"`, `dx`, `dy`) to the client's next matching authoritative view packet. |

---

### 3.4 Deprecated Scheduler Hooks (Backward-Compatible Only)

> **Deprecated — Do Not Use in New Codebases.**
> The observer-specific early-view hooks below are **deprecated** and superseded by DMRun's silent, generic Layer 1 input-driven early view flush (`DMRUN_EARLY_INPUT_VIEW`). They remain in the server solely for backward compatibility with existing deployments that have not yet migrated.

| Deprecated Macro | Opt-In Env Flag | Deprecated Native Procs | Replacement |
| --- | --- | --- | --- |
| `DMRUN_CAP_EARLY_OBSERVER_VIEW` | `DMRUN_OBSERVER_EARLY_VIEW=1` ([`crates/dmrun-core/src/settings.rs`](../crates/dmrun-core/src/settings.rs)) | `dmrun_publish_observer_step(client, observer, direction)` → `0 \| 1` | Silent Layer 1 input-driven early view flush (`DMRUN_EARLY_INPUT_VIEW`) |
| `DMRUN_CAP_INPUT_OBSERVER_VIEW` | `DMRUN_INPUT_OBSERVER_VIEW=1` ([`crates/dmrun-core/src/settings.rs`](../crates/dmrun-core/src/settings.rs)) | `dmrun_queue_input_observer_view(client, observer)` → `null`<br>`dmrun_publish_input_observer_views()` → `null` | Silent Layer 1 input-driven early view flush (`DMRUN_EARLY_INPUT_VIEW`) |

**Why these are deprecated:**
- They exposed internal tick-scheduling order and hardcoded codebase-specific assumptions (`/mob/dead/observer` and `/datum/controller/subsystem/verb_manager/input` in [`server/src/natives/dispatch_global.rs`](../server/src/natives/dispatch_global.rs) and [`server/src/world/view.rs`](../server/src/world/view.rs)), violating Layer 2's contract of codebase-agnostic primitives.
- Both capability macros are **off by default** and are only injected when the corresponding `DMRUN_OBSERVER_EARLY_VIEW=1` or `DMRUN_INPUT_OBSERVER_VIEW=1` environment variable is explicitly set.
- **Migration guidance**: Remove `#ifdef DMRUN_CAP_EARLY_OBSERVER_VIEW` and `#ifdef DMRUN_CAP_INPUT_OBSERVER_VIEW` call sites from DM code and unset both legacy environment variables in favor of Layer 1's generic input-driven early view flush.

---

## 4. Layer 3 — Optional Community Reference Modules

Gameplay-level features that build on Layer 2 primitives belong in **Layer 3**—outside the Rust engine—so that:

- Upstream BYOND/SS13 merges stay clean (thin 2–4 line `#ifdef DMRUN` hooks in upstream files, all feature logic isolated in a dedicated modular directory included near the end of `.dme`).
- Worlds keep 100% stock BYOND 516 compilation and runtime parity whenever `DMRUN` is undefined or a runtime flag disables the feature.
- Licensing boundaries stay explicit: DMRun's MIT-licensed engine and MIT starter libraries stay cleanly separated from downstream AGPL/GPL SS13 repositories.

Reference examples:
- **MIT Drop-In Pixel Movement Starter Kit**: [`examples/pixel-movement/lib/dmrun_pixel_core.dm`](../examples/pixel-movement/lib/dmrun_pixel_core.dm) and [`docs/pixel-movement.md`](pixel-movement.md) (swept AABB collision, overlap-weighted tie-breaking, corner correction, wall-backed push clamping, centered beam reflection).
- **Explicit JSON State Relay Adapter**: [`examples/sync/adapter.dm`](../examples/sync/adapter.dm) (cross-world state sync between DMRun and stock BYOND worlds).

---

## 5. Copy-Paste DM Integration Patterns

### 5.1 Safe Capability Detection & BYOND Fallback for `dmrun_on_hot_reload`

Place this in your project's DMRun integration file. Under stock BYOND (where `DMRUN` is not defined), the `#ifdef DMRUN` block compiles out cleanly; even if compiled without `#ifdef`, BYOND simply never calls `/world/proc/dmrun_on_hot_reload`.

```dm
#ifdef DMRUN
/world/proc/dmrun_on_hot_reload(list/info)
	if(!islist(info))
		return

	var/structural = info["structural_reload"]
	var/list/changed_files = info["changed_files"]
	var/list/new_vars = info["new_vars"]
	var/list/new_procs = info["new_procs"]
	var/list/reloaded_procs = info["reloaded_procs"]

	// Example: initialize newly hot-added global caches (e.g. TG-style InitGlobal* procs)
	if(structural && islist(new_procs) && GLOB)
		var/prefix = "/datum/controller/global_vars/proc/InitGlobal"
		var/prefix_len = length("/datum/controller/global_vars/proc/")
		for(var/proc_path in new_procs)
			if(findtext(proc_path, prefix) == 1)
				var/proc_name = copytext(proc_path, prefix_len + 1)
				if(hascall(GLOB, proc_name))
					call(GLOB, proc_name)()

	world.log << "\[dmrun-hot-reload] structural=[structural] files=[length(changed_files)] new_vars=[length(new_vars)] new_procs=[length(new_procs)] reloaded=[length(reloaded_procs)]"

/world/proc/dmrun_on_warm_promote()
	// Runs once right after a pre-warmed standby round promotes to live.
	// Safe place to trigger live-only round-start notifications or writable handles.
	world.log << "\[dmrun-standby] warm round promoted to live"
#endif
```

> Enable `DMRUN` for DMRun builds without affecting DreamMaker 516 by placing a `dmrun.json` next to your `.dme`:
> ```json
> {
>   "defines": ["DMRUN"]
> }
> ```

---

### 5.2 Safe Capability Detection & BYOND Fallback for `dmrun_pixel_movement_enabled("pixel_ops_version")`

Always check both compile-time (`#ifdef DMRUN`) and runtime capability/version (`dmrun_pixel_movement_enabled("pixel_ops_version")`) plus the host toggle (`dmrun_pixel_movement_enabled()`), with pure-DM fallbacks when running on stock BYOND, older DMRun builds, or when `DMRUN_PIXEL_MOVEMENT=0` is set:

```dm
/proc/my_pixel_ops_version()
#ifdef DMRUN
	return dmrun_pixel_movement_enabled("pixel_ops_version")
#else
	return 0
#endif

/proc/my_pixel_movement_active()
#ifdef DMRUN
	return dmrun_pixel_movement_enabled() && (dmrun_pixel_movement_enabled("pixel_ops_version") >= 4)
#else
	return 0
#endif

/// Strict tile-grid distance even when pixel movement is active,
/// falling back cleanly to stock BYOND get_dist() everywhere else.
/proc/my_grid_dist(atom/A, atom/B)
#ifdef DMRUN
	if(my_pixel_ops_version() >= 1)
		return dmrun_grid_dist(A, B)
#endif
	return get_dist(A, B)

/// Auto-derive half-extents list(hx, hy) from sprite alpha on DMRun,
/// degrading gracefully to a classic default hitbox on stock BYOND.
/proc/my_sprite_half_extents(atom/A)
	if(!A)
		return list(12, 12)
#ifdef DMRUN
	if(A.icon && my_pixel_ops_version() >= 1)
		var/list/box = dmrun_native_icon_alpha_box(A.icon, A.icon_state, A.dir, 1)
		if(islist(box) && box.len >= 6)
			var/span_x = (box[3] - box[1]) + 1
			var/span_y = (box[4] - box[2]) + 1
			return list(
				clamp(round((span_x + 1) / 2), 4, 15),
				clamp(round((span_y + 1) / 2), 4, 15),
			)
#endif
	return list(12, 12)
```

---

### 5.3 Opt-In Movement Trace Hook (`DMRUN_CAP_MOVEMENT_TRACE`)

Because DMRun automatically predefines `DMRUN_CAP_MOVEMENT_TRACE`, you do not even need a custom `dmrun.json` define for movement tracing—stock BYOND compiles the hook out automatically:

```dm
#ifdef DMRUN_CAP_MOVEMENT_TRACE
/client/var/tmp/dmrun_trace_movement = FALSE
#endif

/client/Move(atom/newloc, dir_flags)
#ifdef DMRUN_CAP_MOVEMENT_TRACE
	var/trace_token = dmrun_trace_movement ? dmrun_begin_move_trace(src, mob) : null
#endif
	var/used_pixel = FALSE
	var/accepted = ..()
#ifdef DMRUN_CAP_MOVEMENT_TRACE
	if(trace_token)
		dmrun_finish_move_trace(src, trace_token, used_pixel, accepted)
#endif
	return accepted
```

---

## 6. Related Documentation

- [Architecture Overview](architecture.md) — Engine internals, crates, VM/JIT, view protocol, and clients.
- [Opt-In Pixel Movement & Collision Integration Guide](pixel-movement.md) — Coordinate convention, swept collision patterns, and MIT starter library.
- [BYOND 516 Compatibility & Interoperability](byond-compat.md) — Mixed browser + `DreamSeeker` servers, `dmrun bridge`, `dmrun.json`, and `rust-g`.
- [Production Deployment Guide](deployment.md) — `DMRUN_READY_WHEN`, hot reload, and warm standby operations.
- [Studio Recovery & Prewarming](studio-recovery.md) — Pre-flip compile gate, prepared parser caches, and LKG recovery.
