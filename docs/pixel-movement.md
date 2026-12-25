# Opt-In Pixel Movement & Collision Integration Guide / 可选像素移动与碰撞集成指南

DMRun keeps **100% classic BYOND tile movement by default** for unmodified worlds. For communities that want smooth sub-tile movement, sprite-derived hitboxes, and pixel-accurate raycasting, DMRun exposes a small set of O(1) cached Rust engine primitives (Layer 2 of DMRun's [Extension & Interface Contract](extensions.md)) and an MIT-licensed Layer 3 starter library ([`examples/pixel-movement/`](../examples/pixel-movement/README.md)).

DMRun 对未改造的传统世界默认保持 **100% 经典 BYOND 走格子行为**。对于希望可选启用平滑像素移动、自动精灵碰撞盒与像素级射线检测的社区，DMRun 内置了一组 O(1) 缓存的 Rust 原生原语（属于 DMRun [扩展与接口契约](extensions.md) 的第 2 层），并提供 MIT 协议的第 3 层可运行示例与通用核心库（[`examples/pixel-movement/`](../examples/pixel-movement/README.md)）。

---

## 1. Host & Runtime Controls / 服主与运行期开关

| Control | Scope | Behavior |
| --- | --- | --- |
| `DMRUN_PIXEL_MOVEMENT=0` | Server environment variable | Globally disables pixel movement in the engine (`dmrun_pixel_movement_enabled()` returns `0`, `dmrun_set_player_step` / `dmrun_set_cell_step` become no-ops). Default is enabled (`1`) for worlds that opt in. |
| `dmrun.json` (`"defines": ["DMRUN"]`) or `-D DMRUN` | Compile-time macro | Enables `#ifdef DMRUN` hooks when compiled under DMRun. Stock DreamMaker (`dm`) ignores `dmrun.json`, so your hooks compile cleanly out under BYOND 516. |
| Game-side flag (e.g. `dmrun_px_runtime_enabled`) | Runtime toggle | Lets admins or players switch cleanly between pixel movement and classic grid movement without rebooting. |

---

## 2. Coordinate Convention / 坐标约定

All DMRun pixel-ops natives share one exact coordinate frame (defined in `server/src/natives/pixel_ops.rs`):

- A `32×32` tile `(tx, ty)` has its center at `((tx - 1) * 32, (ty - 1) * 32)` and covers `[cx - 16, cx + 16]` on both axes.
- Sub-tile offsets `step_x` and `step_y` are centered signed integers in `[-16, 15]`.
- Moving past `+15` carries `+1` tile and subtracts `32`; moving below `-16` carries `-1` tile and adds `32`.
- World-pixel center of any movable atom `A`:
  ```dm
  cx = (A.x - 1) * 32 + A.step_x
  cy = (A.y - 1) * 32 + A.step_y
  ```

---

## 3. Built-In Engine Native Primitives / 内置引擎原生原语

Every primitive below is built into `dmrun` (no external DLL/SO required) as part of Layer 2 of the [Extension & Interface Contract](extensions.md). Always gate calls with `#ifdef DMRUN` and probe `dmrun_pixel_movement_enabled("pixel_ops_version")` when targeting older engine builds.

### Feature Probes & Sub-Tile Step Bridge

| Native Proc | Signature & Return Value | Notes |
| --- | --- | --- |
| `dmrun_pixel_movement_enabled` | `dmrun_pixel_movement_enabled()` → `0 \| 1`<br>`dmrun_pixel_movement_enabled("pixel_ops_version")` → `4` | Checks whether the host permits pixel movement or queries the native pixel-ops API version (currently `v4`). |
| `dmrun_set_player_step` | `dmrun_set_player_step(mob, sx, sy)` → `0 \| 1` | Sets signed `step_x`/`step_y` (`-16..15`) on a client-controlled mob without overriding game-owned tile `loc` or collision. |
| `dmrun_set_cell_step` | `dmrun_set_cell_step(atom, sx, sy)` → `0 \| 1` | Sets signed `step_x`/`step_y` (`-16..15`) on any unanchored movable atom (crates, closets, vehicles, NPCs) with default bounds. |
| `dmrun_grid_dist` / `dmrun_grid_dir` | `dmrun_grid_dist(a, b)` / `dmrun_grid_dir(a, b)` | Fast tile-grid Chebyshev distance and direction ignoring sub-tile `step_x`/`step_y` offsets (useful when legacy tile rules should stay strictly grid-based). |

### Sprite Geometry, Overlap, Raycast & Spatial Queries

| Native Proc | Signature & Return Value | Notes |
| --- | --- | --- |
| `dmrun_native_icon_alpha_box` | `(icon, state, dir = 2, frame = 1)` → `list(min_x, min_y, max_x, max_y, w, h)` or `null` | Cached non-transparent bounding box of a DMI sprite state (`min..max` inclusive). Ideal for deriving tight hitboxes automatically without manual per-type whitelists. |
| `dmrun_native_atom_transform_box` | `(atom, lx1, ly1, lx2, ly2, include_pixel_offset = 1, max_half = 512, cx_override = null, cy_override = null)` → `list(x1, y1, x2, y2)` or `null` | Transforms a local box through the atom's affine `transform` matrix into world-pixel AABB coordinates. |
| `dmrun_native_sprite_box_overlap` | `(atom, x1, y1, x2, y2, radius_fallback = 10)` → `0 \| 1` | Tests a world-pixel query box against the atom's exact transformed non-transparent sprite mask (falls back to `radius_fallback` AABB if the icon has no mask). |
| `dmrun_native_sprite_ray_hit` | `(atom, x0, y0, x1, y1, pad = 2, radius_fallback = 10)` → `list(t, hx, hy, nx, ny)` or `null` | Casts segment `(x0,y0)→(x1,y1)` against the atom's transformed sprite alpha mask (or tile AABB for turfs), returning parametric `t ∈ [0,1]`, hit pixel `(hx, hy)`, and surface normal `(nx, ny)`. |
| `dmrun_native_oversized_atoms` | `(z)` or `(z, min_tx, min_ty, max_tx, max_ty)` → `list(atoms...)` | Spatial lookup of oversized / scaled movables (`w > 32` or `h >= 64` or scaled transforms) on level `z` without scanning `world`. |

---

## 4. Recommended 4-Layer Architecture / 推荐四层解耦架构

To keep upstream merges nearly conflict-free in large SS13 codebases, avoid scattering pixel physics across core game files:

1. **Layer 1 — DMRun Engine Natives (`dmrun`)**: Zero-copy sprite masks, transform AABBs, raycasts, oversized spatial index, and sub-tile `step_x`/`step_y` sync.
2. **Layer 2 — Pixel Geometry Core (`lib/dmrun_pixel_core.dm` or `modular_dmrun/code/pixel_geometry.dm`)**: World-pixel coordinates, `dmrun_native_icon_alpha_box` auto-derived hitboxes, full-tile barrier flags (`doors`, `walls`, `windows`, `supermatter`), and hazard radii.
3. **Layer 3 — Swept Movement & Interaction Runtime**:
   - **Overlap-weighted sweep tie-breaking**: When hitting two adjacent blockers at equal distance (e.g., walking between two airlocks), pick the blocker with larger cross-axis overlap.
   - **Corner Correction**: Nudge smoothly around doorway corners, into an adjacent already-open door, or past grazing unanchored props (`<= 6px` overlap) while preserving intentional head-on pushing.
   - **Wall-backed push clamping**: Clamp pushes against wall-backed unanchored closets/crates flush at `step_x = 0` / `step_y = 0` so props never jam into wall gaps.
   - **Centered beam reflection**: Rebase reflected hitscan rays to the reflector's center `(cx, cy)` and stamp ray impact coords before early-`qdel` impact hooks.
4. **Layer 4 — Thin `#ifdef DMRUN` Hooks in Upstream `code/`**: Minimal 2–4 line hooks at `client/Move()`, `Bump()`, melee/interaction reach checks, and projectile ray stepping. Include your modular pixel directory near the end of your `.dme` so all upstream types are already declared.

### Hot-Reload Safety Tips / 热重载安全建议
- Avoid adding/removing global `var/global/...` or base `/atom/movable` `var` declarations after boot if you rely on `--hot-reload`.
- Keep runtime caches inside a single pre-declared global list/map with bounded eviction.

---

## 5. Quick Integration Using the MIT Starter Core / 使用 MIT 核心库快速接入

1. Try the runnable playground first:
   ```bash
   dmrun run examples/pixel-movement/pixel_movement.dme --http 8380
   ```
2. Add `dmrun.json` next to your `.dme` containing `{ "defines": ["DMRUN"] }` (or pass `-D DMRUN` on the CLI; stock BYOND ignores `dmrun.json`), then copy [`examples/pixel-movement/lib/dmrun_pixel_core.dm`](../examples/pixel-movement/lib/dmrun_pixel_core.dm) (**MIT License**) into your project and `#include` it near the end of your `.dme`.
3. Add a thin `#ifdef DMRUN` hook in `/client/Move()`:
   ```dm
   /client/Move(atom/newloc, dir_flags)
   #ifdef DMRUN
   	if(mob && dmrun_px_enabled() && dir_flags)
   		return dmrun_px_step_dir(mob, dir_flags)
   #endif
   	return ..()
   ```
4. Mark full-tile barriers (`dmrun_px_fulltile = 1`), doors (`dmrun_px_is_door = 1`), pushable props (`dmrun_px_pushable = 1`), and floor hazards (`dmrun_px_hazard_radius > 0`), and let everything else derive tight hitboxes automatically from sprite alpha.

---

## 6. Production Reference Implementation / 大型代码库生产参考

For a full production SS13 (TGStation / SPLURT) integration covering vehicles, riding, throwing, pulling, elevation/climbing, gravity anomalies, and `COMSIG_ATOM_ENTERED` floor-trigger discovery, see the separate **AGPL-3.0** modular layer in TianGuan13:

- [`TianguanStation/Tianguan13` — `modular_dmrun/`](https://github.com/TianguanStation/Tianguan13/tree/main/modular_dmrun)

*(Linked externally rather than vendored here so DMRun's MIT license and TGStation/TianGuan13's AGPL-3.0 license remain cleanly separated.)*
