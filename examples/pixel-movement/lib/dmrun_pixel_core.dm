// ============================================================================
// dmrun_pixel_core.dm — Codebase-Agnostic Optional Pixel Movement Core (MIT)
// ============================================================================
// Drop-in reference module for any DreamMaker / SS13 codebase that wants
// opt-in smooth pixel movement on DMRun while remaining 100% compilable under
// stock BYOND and preserving classic grid movement whenever disabled.
//
// Engine native primitives used (all guarded by #ifdef DMRUN with pure-DM
// fallbacks):
//   - dmrun_pixel_movement_enabled()
//   - dmrun_pixel_movement_enabled("pixel_ops_version")
//   - dmrun_set_player_step(mob, sx, sy)
//   - dmrun_set_cell_step(atom, sx, sy)
//   - dmrun_native_icon_alpha_box(icon, state, dir, frame)
//   - dmrun_native_sprite_ray_hit(atom, x0, y0, x1, y1, pad, radius_fallback)
//   - dmrun_native_oversized_atoms(z, min_tx, min_ty, max_tx, max_ty)
//
// Coordinate convention (matches DMRun server/src/natives/pixel_ops.rs):
//   - Tile (tx, ty) center is ((tx - 1) * 32, (ty - 1) * 32).
//   - Sub-tile offsets step_x / step_y live in [-16, 15].
//   - World-pixel center of atom A is ((A.x - 1) * 32 + A.step_x,
//     (A.y - 1) * 32 + A.step_y).
// ============================================================================

#define DMRUN_PX_TILE_SIZE        32
#define DMRUN_PX_HALF_TILE        16
#define DMRUN_PX_DEFAULT_STRIDE   8
#define DMRUN_PX_GRAZE_OVERLAP    6
#define DMRUN_PX_MAX_GRAZE_NUDGE  8
#define DMRUN_PX_MAX_DOOR_NUDGE   12
#define DMRUN_PX_ALPHA_CACHE_CAP  1024

/// Runtime switch: set to 0 at any time to revert cleanly to classic tile grid.
var/global/dmrun_px_runtime_enabled = 1

/// Bounded cache for sprite alpha half-extents: key -> list(hx, hy).
var/global/list/dmrun_px_alpha_cache = list()

// ----------------------------------------------------------------------------
// 1. Capability Probes & Runtime Toggle
// ----------------------------------------------------------------------------

/proc/dmrun_px_native_ops_version()
#ifdef DMRUN
	return dmrun_pixel_movement_enabled("pixel_ops_version")
#else
	return 0
#endif

/proc/dmrun_px_enabled()
	if(!dmrun_px_runtime_enabled)
		return 0
#ifdef DMRUN
	return dmrun_pixel_movement_enabled()
#else
	return 0
#endif

/// Apply a sub-tile offset in [-16, 15] via the DMRun engine bridge.
/// Uses dmrun_set_player_step() for client-controlled mobs and falls back to
/// dmrun_set_cell_step() for NPCs, headless tests, and pushed objects.
/proc/dmrun_px_apply_step(atom/movable/AM, sx, sy)
	if(!AM)
		return 0
	sx = round(sx)
	sy = round(sy)
#ifdef DMRUN
	if(ismob(AM))
		var/mob/M = AM
		if(M.client && dmrun_set_player_step(M, sx, sy))
			return 1
	if(dmrun_set_cell_step(AM, sx, sy))
		return 1
#endif
	AM.step_x = sx
	AM.step_y = sy
	return 1

/// Snap an atom back to tile center (useful when toggling back to classic grid).
/proc/dmrun_px_reset_step(atom/movable/AM)
	if(!AM)
		return
	dmrun_px_apply_step(AM, 0, 0)

// ----------------------------------------------------------------------------
// 2. World-Pixel Coordinates & Distance Helpers
// ----------------------------------------------------------------------------

/proc/dmrun_px_center_x(atom/A)
	if(!A || !A.x)
		return 0
	var/sx = istype(A, /atom/movable) ? A:step_x : 0
	return (A.x - 1) * DMRUN_PX_TILE_SIZE + sx

/proc/dmrun_px_center_y(atom/A)
	if(!A || !A.y)
		return 0
	var/sy = istype(A, /atom/movable) ? A:step_y : 0
	return (A.y - 1) * DMRUN_PX_TILE_SIZE + sy

/proc/dmrun_px_dist(atom/A, atom/B)
	if(!A || !B || A.z != B.z)
		return 999999
	var/dx = dmrun_px_center_x(A) - dmrun_px_center_x(B)
	var/dy = dmrun_px_center_y(A) - dmrun_px_center_y(B)
	return sqrt(dx * dx + dy * dy)

/proc/dmrun_px_in_reach(atom/A, atom/B, range_px = 44)
	return dmrun_px_dist(A, B) <= range_px

// ----------------------------------------------------------------------------
// 3. Extensible Atom Metadata & Automatic Alpha-Box Hitbox Derivation
// ----------------------------------------------------------------------------

/atom
	/// Set to 1 on full-tile barriers (doors, reinforced windows, walls, etc.)
	/// so they always collide across the full 32x32 tile instead of sprite alpha.
	var/dmrun_px_fulltile = 0
	/// Set to 1 on door-like atoms so corner-nudging can slide into an adjacent
	/// already-open doorway when grazing a closed sibling door.
	var/dmrun_px_is_door = 0
	/// Set to 1 on unanchored pushable props (crates, closets, carts).
	var/dmrun_px_pushable = 0
	/// Set to positive pixels on non-dense floor hazards (traps, slippery pads).
	var/dmrun_px_hazard_radius = 0

/// Override on subtypes if you want a custom hitbox instead of auto-derivation.
/atom/proc/dmrun_px_half_extents()
	if(isturf(src) || dmrun_px_fulltile)
		return list(DMRUN_PX_HALF_TILE, DMRUN_PX_HALF_TILE)
	if(ismob(src))
		return list(8, 8)
	return dmrun_px_alpha_half(src)

/// Override on non-dense floor hazards to react when a moving atom's box overlaps.
/atom/proc/dmrun_px_on_hazard_touch(atom/movable/mover)
	return

/// Derive tight half-extents list(hx, hy) from the atom's visible sprite pixels
/// using DMRun's O(1) cached dmrun_native_icon_alpha_box(), with a safe fallback.
/proc/dmrun_px_alpha_half(atom/A)
	if(!A)
		return list(12, 12)
#ifdef DMRUN
	if(A.icon && dmrun_px_native_ops_version() >= 1)
		var/key = "[A.icon]|[A.icon_state]|[A.dir]"
		var/list/cached = dmrun_px_alpha_cache[key]
		if(cached)
			return cached
		var/list/box = dmrun_native_icon_alpha_box(A.icon, A.icon_state, A.dir, 1)
		if(box && box.len >= 6)
			var/span_x = (box[3] - box[1]) + 1
			var/span_y = (box[4] - box[2]) + 1
			var/hx = clamp(round((span_x + 1) / 2), 4, 15)
			var/hy = clamp(round((span_y + 1) / 2), 4, 15)
			var/list/derived = list(hx, hy)
			if(dmrun_px_alpha_cache.len >= DMRUN_PX_ALPHA_CACHE_CAP)
				dmrun_px_alpha_cache.Cut()
			dmrun_px_alpha_cache[key] = derived
			return derived
#endif
	return list(12, 12)

/// Returns world-pixel AABB list(x1, y1, x2, y2) for atom A (optionally shifted).
/proc/dmrun_px_box(atom/A, ox = 0, oy = 0)
	var/cx = dmrun_px_center_x(A) + ox
	var/cy = dmrun_px_center_y(A) + oy
	var/list/he = A.dmrun_px_half_extents()
	return list(cx - he[1], cy - he[2], cx + he[1], cy + he[2])

// ----------------------------------------------------------------------------
// 4. Swept AABB Axis Collision with Overlap-Weighted Tie-Breaking
// ----------------------------------------------------------------------------

/// Returns 1 if atom B blocks mover M during pixel movement.
/proc/dmrun_px_blocks(atom/movable/M, atom/B)
	if(!B || B == M)
		return 0
	if(!B.density)
		return 0
	return 1

/// Sweep mover M along one cardinal axis (either dx != 0 or dy != 0).
/// Returns list(allowed_delta, blocker_atom, blocker_cross_overlap).
/// When multiple blockers sit at the exact same impact distance (e.g. walking
/// into the seam between two adjacent doors), breaks ties by picking the blocker
/// with the largest cross-axis overlap.
/proc/dmrun_px_sweep_axis(atom/movable/M, dx, dy, ox = 0, oy = 0, atom/ignore_atom = null)
	if(!M || !isturf(M.loc) || (!dx && !dy))
		return list(0, null, 0)

	var/list/mbox = dmrun_px_box(M, ox, oy)
	var/mx1 = mbox[1]
	var/my1 = mbox[2]
	var/mx2 = mbox[3]
	var/my2 = mbox[4]

	var/sweep_x1 = min(mx1, mx1 + dx)
	var/sweep_y1 = min(my1, my1 + dy)
	var/sweep_x2 = max(mx2, mx2 + dx)
	var/sweep_y2 = max(my2, my2 + dy)

	var/min_tx = clamp(round((sweep_x1 + DMRUN_PX_HALF_TILE) / DMRUN_PX_TILE_SIZE) + 1 - 1, 1, world.maxx)
	var/max_tx = clamp(round((sweep_x2 + DMRUN_PX_HALF_TILE) / DMRUN_PX_TILE_SIZE) + 1 + 1, 1, world.maxx)
	var/min_ty = clamp(round((sweep_y1 + DMRUN_PX_HALF_TILE) / DMRUN_PX_TILE_SIZE) + 1 - 1, 1, world.maxy)
	var/max_ty = clamp(round((sweep_y2 + DMRUN_PX_HALF_TILE) / DMRUN_PX_TILE_SIZE) + 1 + 1, 1, world.maxy)

	var/best_dist = abs(dx ? dx : dy)
	var/atom/best_blocker = null
	var/best_overlap = 0

	var/list/candidates = list()
	for(var/tx = min_tx to max_tx)
		for(var/ty = min_ty to max_ty)
			var/turf/T = locate(tx, ty, M.z)
			if(!T)
				continue
			if(dmrun_px_blocks(M, T))
				candidates += T
			for(var/atom/movable/AM in T.contents)
				if(AM == M || AM == ignore_atom)
					continue
				if(dmrun_px_blocks(M, AM))
					candidates += AM

#ifdef DMRUN
	if(dmrun_px_native_ops_version() >= 3)
		var/list/oversized = dmrun_native_oversized_atoms(M.z, min_tx, min_ty, max_tx, max_ty)
		if(oversized)
			for(var/atom/movable/OV in oversized)
				if(OV == M || OV == ignore_atom || (OV in candidates))
					continue
				if(dmrun_px_blocks(M, OV))
					candidates += OV
#endif

	for(var/atom/B in candidates)
		var/list/bbox = dmrun_px_box(B)
		var/bx1 = bbox[1]
		var/by1 = bbox[2]
		var/bx2 = bbox[3]
		var/by2 = bbox[4]

		if(dx != 0)
			var/ov = min(my2, by2) - max(my1, by1)
			if(ov <= 0)
				continue
			var/gap
			if(dx > 0)
				if(bx1 < mx2 && bx2 <= mx1)
					continue
				gap = bx1 - mx2
			else
				if(bx2 > mx1 && bx1 >= mx2)
					continue
				gap = mx1 - bx2
			if(gap < 0)
				// Already overlapping along motion axis; only block if moving deeper.
				var/bcx = (bx1 + bx2) * 0.5
				var/mcx = (mx1 + mx2) * 0.5
				if((dx > 0 && bcx > mcx) || (dx < 0 && bcx < mcx))
					gap = 0
				else
					continue
			if(gap < best_dist || (gap == best_dist && ov > best_overlap))
				best_dist = gap
				best_blocker = B
				best_overlap = ov
		else
			var/ov = min(mx2, bx2) - max(mx1, bx1)
			if(ov <= 0)
				continue
			var/gap
			if(dy > 0)
				if(by1 < my2 && by2 <= my1)
					continue
				gap = by1 - my2
			else
				if(by2 > my1 && by1 >= my2)
					continue
				gap = my1 - by2
			if(gap < 0)
				var/bcy = (by1 + by2) * 0.5
				var/mcy = (my1 + my2) * 0.5
				if((dy > 0 && bcy > mcy) || (dy < 0 && bcy < mcy))
					gap = 0
				else
					continue
			if(gap < best_dist || (gap == best_dist && ov > best_overlap))
				best_dist = gap
				best_blocker = B
				best_overlap = ov

	var/allowed = (dx ? (dx > 0 ? best_dist : -best_dist) : (dy > 0 ? best_dist : -best_dist))
	return list(allowed, best_blocker, best_overlap)

// ----------------------------------------------------------------------------
// 5. Corner Correction (Doorways & Grazing Unanchored Props)
// ----------------------------------------------------------------------------

/// Compute a perpendicular pixel nudge that lets M smoothly clear a doorway
/// corner, slide into an adjacent already-open door, or graze past an unanchored
/// prop without accidentally pushing it.
/proc/dmrun_px_corner_nudge(atom/movable/M, dx, dy, atom/blocker)
	if(!M || !blocker || (!dx && !dy))
		return 0

	var/max_nudge = DMRUN_PX_MAX_DOOR_NUDGE
	var/is_graze_prop = (blocker.dmrun_px_pushable && !blocker.dmrun_px_is_door && !ismob(blocker))
	if(is_graze_prop)
		max_nudge = DMRUN_PX_MAX_GRAZE_NUDGE

	var/list/mbox = dmrun_px_box(M)
	var/list/bbox = dmrun_px_box(blocker)
	var/cross_ov = dx ? (min(mbox[4], bbox[4]) - max(mbox[2], bbox[2])) : (min(mbox[3], bbox[3]) - max(mbox[1], bbox[1]))
	if(cross_ov <= 0)
		return 0
	if(is_graze_prop && cross_ov > DMRUN_PX_GRAZE_OVERLAP)
		// Head-on push intent: do not dodge around the crate.
		return 0

	// Compute the two candidate perpendicular offsets that clear blocker's edges.
	var/cand_neg
	var/cand_pos
	if(dx != 0)
		cand_neg = bbox[2] - mbox[4] // nudge South
		cand_pos = bbox[4] - mbox[2] // nudge North
	else
		cand_neg = bbox[1] - mbox[3] // nudge West
		cand_pos = bbox[3] - mbox[1] // nudge East

	var/nudge = (abs(cand_neg) <= abs(cand_pos)) ? cand_neg : cand_pos
	if(abs(nudge) == 0 || abs(nudge) > max_nudge)
		return 0

	// Verify the perpendicular shift itself is unobstructed...
	var/list/side_res = dx ? dmrun_px_sweep_axis(M, 0, nudge) : dmrun_px_sweep_axis(M, nudge, 0)
	if(side_res[2] || side_res[1] != nudge)
		return 0

	// ...and verify the forward lane after shifting is actually clearer.
	var/list/fwd_res = dx ? dmrun_px_sweep_axis(M, dx, 0, 0, nudge) : dmrun_px_sweep_axis(M, 0, dy, nudge, 0)
	if(abs(fwd_res[1]) <= 0)
		return 0
	return nudge

// ----------------------------------------------------------------------------
// 6. Wall-Backed Push Clamping & Smooth Object Pushing
// ----------------------------------------------------------------------------

/// Returns 1 if the turf adjacent to T in direction (sx, sy) is solid/walled.
/proc/dmrun_px_turf_backed_by_solid(turf/T, sx, sy)
	if(!T)
		return 1
	var/ntx = T.x + sx
	var/nty = T.y + sy
	if(ntx < 1 || ntx > world.maxx || nty < 1 || nty > world.maxy)
		return 1
	var/turf/NT = locate(ntx, nty, T.z)
	if(!NT || NT.density)
		return 1
	for(var/atom/movable/AM in NT.contents)
		if(AM.density && AM.anchored)
			return 1
	return 0

/// Apply sub-tile delta (dx, dy) to atom AM, carrying across turf boundaries
/// cleanly so step_x / step_y always remain in [-16, 15].
/proc/dmrun_px_commit_delta(atom/movable/AM, dx, dy)
	if(!AM || !isturf(AM.loc) || (!dx && !dy))
		return 0
	var/nx = AM.step_x + dx
	var/ny = AM.step_y + dy
	var/tx = AM.x
	var/ty = AM.y
	while(nx >= DMRUN_PX_HALF_TILE)
		nx -= DMRUN_PX_TILE_SIZE
		tx += 1
	while(nx < -DMRUN_PX_HALF_TILE)
		nx += DMRUN_PX_TILE_SIZE
		tx -= 1
	while(ny >= DMRUN_PX_HALF_TILE)
		ny -= DMRUN_PX_TILE_SIZE
		ty += 1
	while(ny < -DMRUN_PX_HALF_TILE)
		ny += DMRUN_PX_TILE_SIZE
		ty -= 1
	tx = clamp(tx, 1, world.maxx)
	ty = clamp(ty, 1, world.maxy)
	var/turf/dest = locate(tx, ty, AM.z)
	if(!dest)
		return 0
	if(dest != AM.loc)
		AM.loc = dest
	dmrun_px_apply_step(AM, nx, ny)
	return 1

/// Push an unanchored object smoothly along (dx, dy).
/// If the tile behind target is solid/wall-backed, clamps target flush at
/// step_x = 0 / step_y = 0 so wall-hugging closets never slide into wall gaps.
/proc/dmrun_px_push_atom(atom/movable/pusher, atom/movable/target, dx, dy)
	if(!pusher || !target || !target.dmrun_px_pushable || target.anchored || !isturf(target.loc))
		return 0
	var/sx = dx > 0 ? 1 : (dx < 0 ? -1 : 0)
	var/sy = dy > 0 ? 1 : (dy < 0 ? -1 : 0)
	var/wall_backed = dmrun_px_turf_backed_by_solid(target.loc, sx, sy)
	if(wall_backed)
		// Clamp flush to tile center when pushing toward a wall.
		if(sx > 0 && target.step_x >= 0)
			return 0
		if(sx < 0 && target.step_x <= 0)
			return 0
		if(sy > 0 && target.step_y >= 0)
			return 0
		if(sy < 0 && target.step_y <= 0)
			return 0
		if(sx > 0)
			dx = min(dx, -target.step_x)
		else if(sx < 0)
			dx = max(dx, -target.step_x)
		if(sy > 0)
			dy = min(dy, -target.step_y)
		else if(sy < 0)
			dy = max(dy, -target.step_y)

	var/list/sweep = dmrun_px_sweep_axis(target, dx, dy, 0, 0, pusher)
	var/moved = sweep[1]
	if(!moved)
		return 0
	dmrun_px_commit_delta(target, dx ? moved : 0, dy ? moved : 0)
	return moved

// ----------------------------------------------------------------------------
// 7. Sub-Tile Floor Hazard Probing & Main Pixel Step Entry Point
// ----------------------------------------------------------------------------

/proc/dmrun_px_probe_hazards(atom/movable/M)
	if(!M || !isturf(M.loc))
		return
	var/list/mbox = dmrun_px_box(M)
	for(var/tx = max(1, M.x - 1) to min(world.maxx, M.x + 1))
		for(var/ty = max(1, M.y - 1) to min(world.maxy, M.y + 1))
			var/turf/T = locate(tx, ty, M.z)
			if(!T)
				continue
			for(var/atom/A in T.contents)
				if(A == M || A.dmrun_px_hazard_radius <= 0)
					continue
				var/hx = dmrun_px_center_x(A)
				var/hy = dmrun_px_center_y(A)
				var/r = A.dmrun_px_hazard_radius
				if(mbox[3] > hx - r && mbox[1] < hx + r && mbox[4] > hy - r && mbox[2] < hy + r)
					A.dmrun_px_on_hazard_touch(M)

/// Main pixel step entry point for a mob moving by (dx, dy) pixels.
/// Handles diagonal axis splitting, corner correction, graze-slide vs head-on
/// pushing, Bump() notifications, turf handoff, and floor hazard probing.
/proc/dmrun_px_step(mob/M, dx, dy)
	if(!M || !isturf(M.loc) || (!dx && !dy))
		return 0

	var/moved_any = 0
	var/diag = (dx != 0 && dy != 0)

	// Step X axis
	if(dx != 0)
		var/list/rx = dmrun_px_sweep_axis(M, dx, 0)
		var/allow_x = rx[1]
		var/atom/blk_x = rx[2]
		var/ov_x = rx[3]
		if(allow_x)
			dmrun_px_commit_delta(M, allow_x, 0)
			moved_any = 1
		var/rem_x = dx - allow_x
		if(rem_x && blk_x)
			var/nudge_y = dmrun_px_corner_nudge(M, rem_x, 0, blk_x)
			if(nudge_y)
				dmrun_px_commit_delta(M, 0, nudge_y)
				var/list/rx2 = dmrun_px_sweep_axis(M, rem_x, 0)
				if(rx2[1])
					dmrun_px_commit_delta(M, rx2[1], 0)
					moved_any = 1
			else if(istype(blk_x, /atom/movable) && blk_x.dmrun_px_pushable)
				// Suppress diagonal graze pushes when barely clipping a prop edge.
				if(!(diag && ov_x <= DMRUN_PX_GRAZE_OVERLAP))
					var/pushed_x = dmrun_px_push_atom(M, blk_x, rem_x, 0)
					if(pushed_x)
						dmrun_px_commit_delta(M, pushed_x, 0)
						moved_any = 1
			else
				M.Bump(blk_x)

	// Step Y axis
	if(dy != 0)
		var/list/ry = dmrun_px_sweep_axis(M, 0, dy)
		var/allow_y = ry[1]
		var/atom/blk_y = ry[2]
		var/ov_y = ry[3]
		if(allow_y)
			dmrun_px_commit_delta(M, 0, allow_y)
			moved_any = 1
		var/rem_y = dy - allow_y
		if(rem_y && blk_y)
			var/nudge_x = dmrun_px_corner_nudge(M, 0, rem_y, blk_y)
			if(nudge_x)
				dmrun_px_commit_delta(M, nudge_x, 0)
				var/list/ry2 = dmrun_px_sweep_axis(M, 0, rem_y)
				if(ry2[1])
					dmrun_px_commit_delta(M, 0, ry2[1])
					moved_any = 1
			else if(istype(blk_y, /atom/movable) && blk_y.dmrun_px_pushable)
				if(!(diag && moved_any && ov_y <= DMRUN_PX_GRAZE_OVERLAP))
					var/pushed_y = dmrun_px_push_atom(M, blk_y, 0, rem_y)
					if(pushed_y)
						dmrun_px_commit_delta(M, 0, pushed_y)
						moved_any = 1
			else
				M.Bump(blk_y)

	if(moved_any)
		dmrun_px_probe_hazards(M)
	return moved_any

/// Helper to convert a BYOND direction bitmask (NORTH/SOUTH/EAST/WEST/diagonals)
/// into pixel deltas and execute dmrun_px_step().
/proc/dmrun_px_step_dir(mob/M, dir_flags, stride = DMRUN_PX_DEFAULT_STRIDE)
	var/dx = 0
	var/dy = 0
	if(dir_flags & EAST)
		dx += stride
	if(dir_flags & WEST)
		dx -= stride
	if(dir_flags & NORTH)
		dy += stride
	if(dir_flags & SOUTH)
		dy -= stride
	if(dx && dy)
		// Normalize diagonal step (~0.75 * stride) so diagonal isn't 1.41x faster.
		var/dstride = max(1, round(stride * 0.75))
		dx = dx > 0 ? dstride : -dstride
		dy = dy > 0 ? dstride : -dstride
	M.dir = dir_flags
	return dmrun_px_step(M, dx, dy)

// ----------------------------------------------------------------------------
// 8. Sprite-Accurate Raycast Helper (with Native Engine Acceleration)
// ----------------------------------------------------------------------------

/// Cast a ray from (x0, y0) to (x1, y1) on level z against dense turfs and
/// dense movable objects. Uses DMRun's dmrun_native_sprite_ray_hit() when
/// available so projectiles hit exact non-transparent sprite bounds.
/// Returns list(hit_atom, hit_x, hit_y, normal_x, normal_y) or null.
/proc/dmrun_px_raycast(z, x0, y0, x1, y1, list/ignore = null, pad = 0)
	var/min_tx = clamp(round((min(x0, x1) + DMRUN_PX_HALF_TILE) / DMRUN_PX_TILE_SIZE) + 1 - 1, 1, world.maxx)
	var/max_tx = clamp(round((max(x0, x1) + DMRUN_PX_HALF_TILE) / DMRUN_PX_TILE_SIZE) + 1 + 1, 1, world.maxx)
	var/min_ty = clamp(round((min(y0, y1) + DMRUN_PX_HALF_TILE) / DMRUN_PX_TILE_SIZE) + 1 - 1, 1, world.maxy)
	var/max_ty = clamp(round((max(y0, y1) + DMRUN_PX_HALF_TILE) / DMRUN_PX_TILE_SIZE) + 1 + 1, 1, world.maxy)

	var/best_t = 2.0
	var/atom/best_atom = null
	var/best_hx = x1
	var/best_hy = y1
	var/best_nx = 0
	var/best_ny = 0

	for(var/tx = min_tx to max_tx)
		for(var/ty = min_ty to max_ty)
			var/turf/T = locate(tx, ty, z)
			if(!T)
				continue
			var/list/check = list()
			if(T.density)
				check += T
			for(var/atom/movable/AM in T.contents)
				if(AM.density)
					check += AM
			for(var/atom/A in check)
				if(ignore && (A in ignore))
					continue
				var/list/hit = null
#ifdef DMRUN
				if(dmrun_px_native_ops_version() >= 2)
					hit = dmrun_native_sprite_ray_hit(A, x0, y0, x1, y1, pad, 12)
#endif
				if(!hit)
					hit = dmrun_px_ray_aabb_fallback(A, x0, y0, x1, y1, pad)
				if(hit && hit[1] < best_t)
					best_t = hit[1]
					best_atom = A
					best_hx = hit[2]
					best_hy = hit[3]
					best_nx = hit[4]
					best_ny = hit[5]

	if(!best_atom)
		return null
	return list(best_atom, best_hx, best_hy, best_nx, best_ny)

/proc/dmrun_px_ray_aabb_fallback(atom/A, x0, y0, x1, y1, pad = 0)
	var/list/b = dmrun_px_box(A)
	var/rx1 = b[1] - pad
	var/ry1 = b[2] - pad
	var/rx2 = b[3] + pad
	var/ry2 = b[4] + pad
	var/dx = x1 - x0
	var/dy = y1 - y0
	var/tmin = 0.0
	var/tmax = 1.0
	var/nx = 0
	var/ny = 0

	if(dx == 0)
		if(x0 < rx1 || x0 > rx2)
			return null
	else
		var/t1 = (rx1 - x0) / dx
		var/t2 = (rx2 - x0) / dx
		var/enx = -1
		if(t1 > t2)
			var/tmp = t1
			t1 = t2
			t2 = tmp
			enx = 1
		if(t1 > tmin)
			tmin = t1
			nx = enx
			ny = 0
		if(t2 < tmax)
			tmax = t2
		if(tmin > tmax)
			return null

	if(dy == 0)
		if(y0 < ry1 || y0 > ry2)
			return null
	else
		var/t1 = (ry1 - y0) / dy
		var/t2 = (ry2 - y0) / dy
		var/eny = -1
		if(t1 > t2)
			var/tmp = t1
			t1 = t2
			t2 = tmp
			eny = 1
		if(t1 > tmin)
			tmin = t1
			nx = 0
			ny = eny
		if(t2 < tmax)
			tmax = t2
		if(tmin > tmax)
			return null

	return list(tmin, x0 + dx * tmin, y0 + dy * tmin, nx, ny)
