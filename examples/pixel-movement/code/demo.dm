// ============================================================================
// demo.dm — Playable DMRun Pixel Movement Showcase & Self-Test (MIT)
// ============================================================================
// Demonstrates how to wire `lib/dmrun_pixel_core.dm` into a minimal DM world
// using thin `#ifdef DMRUN` hooks while keeping a runtime switch back to
// classic 32x32 grid movement.

/world
	name = "DMRun Pixel Movement Playground"
	icon_size = 32
	fps = 20
	mob = /mob/tester
	turf = /turf/floor
	area = /area/arena
	view = 8

/world/New()
	..()
	world.log << "[name] booted (pixel_ops_version=[dmrun_px_native_ops_version()], enabled=[dmrun_px_enabled()])"
#ifdef DMRUN_PIXEL_SELFTEST
	dmrun_pixel_example_selftest()
#endif

/area/arena
	name = "Pixel Movement Test Bay"

// ----------------------------------------------------------------------------
// Turfs
// ----------------------------------------------------------------------------

/turf/floor
	name = "station floor"
	desc = "Standard 32x32 decking."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "floor"
	density = 0
	opacity = 0

/turf/wall
	name = "reinforced wall"
	desc = "Solid bulkhead."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "wall"
	density = 1
	opacity = 1
	dmrun_px_fulltile = 1

// ----------------------------------------------------------------------------
// Interactive Fixtures
// ----------------------------------------------------------------------------

/obj/machinery/door/airlock
	name = "airlock"
	desc = "Walk into the seam between two airlocks to test overlap tie-breaking and open-lane Corner Correction."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "door_closed"
	density = 1
	opacity = 1
	anchored = 1
	dmrun_px_fulltile = 1
	dmrun_px_is_door = 1
	var/is_open = 0

/obj/machinery/door/airlock/proc/open_door()
	if(is_open)
		return
	is_open = 1
	density = 0
	opacity = 0
	icon_state = "door_open"

/obj/machinery/door/airlock/proc/close_door()
	if(!is_open)
		return
	is_open = 0
	density = 1
	opacity = 1
	icon_state = "door_closed"

/obj/machinery/door/airlock/Click()
	if(is_open)
		close_door()
	else
		open_door()

/obj/structure/crate
	name = "supply crate"
	desc = "Unanchored crate: graze past its corner to slide around; push head-on to move it smoothly."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "crate"
	density = 1
	anchored = 0
	dmrun_px_pushable = 1

/obj/structure/closet
	name = "wall locker"
	desc = "Unanchored closet backed by a wall: pushing toward the wall keeps it flush at tile center (step=0)."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "closet"
	density = 1
	anchored = 0
	dmrun_px_pushable = 1

/obj/structure/pillar
	name = "slim stanchion"
	desc = "Narrow 12px sprite: tight collision box is derived automatically from sprite alpha via dmrun_native_icon_alpha_box()."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "pillar"
	density = 1
	anchored = 1

/obj/effect/hazard_pad
	name = "hazard test pad"
	desc = "Non-dense sub-tile hazard pad (16x16 active zone)."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "hazard_pad"
	density = 0
	anchored = 1
	layer = 2.5
	dmrun_px_hazard_radius = 8
	var/trigger_count = 0

/obj/effect/hazard_pad/dmrun_px_on_hazard_touch(atom/movable/mover)
	trigger_count++
	if(ismob(mover))
		mover << "<b>\[Hazard Pad]</b> Sub-tile overlap triggered (#[trigger_count])."

// ----------------------------------------------------------------------------
// Emitter + Centered 45-Degree Reflector Beam Demo
// ----------------------------------------------------------------------------

/obj/effect/beam_segment
	name = "emitter beam"
	icon = 'icons/pixel_demo.dmi'
	icon_state = "beam_h"
	density = 0
	anchored = 1
	layer = 4.5

/obj/structure/reflector
	name = "optical reflector"
	desc = "Reflects incoming East beams North from its exact tile center (click to toggle East->North / East->South)."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "reflector"
	density = 1
	anchored = 1
	var/reflect_dir_y = 1 // +1 = North, -1 = South

/obj/structure/reflector/Click()
	reflect_dir_y = -reflect_dir_y
	usr << "Reflector now redirects East beams [reflect_dir_y > 0 ? "North" : "South"]."

/obj/machinery/emitter
	name = "test laser emitter"
	desc = "Click to fire a sprite-raycast beam East into the reflector."
	icon = 'icons/pixel_demo.dmi'
	icon_state = "emitter"
	density = 1
	anchored = 1

/obj/machinery/emitter/Click()
	var/list/res = fire_beam()
	usr << "Beam fired: segments=[res["segments"]], reflected_center=([res["refl_x"]],[res["refl_y"]]), final_hit=[res["final_hit"]] at ([res["final_x"]],[res["final_y"]])."

/// Casts an Eastward beam using dmrun_px_raycast() and, on hitting a reflector,
/// rebases the reflected segment cleanly at the reflector's exact center.
/obj/machinery/emitter/proc/fire_beam()
	for(var/obj/effect/beam_segment/old in world)
		del(old)

	var/sx = dmrun_px_center_x(src)
	var/sy = dmrun_px_center_y(src)
	var/list/hit1 = dmrun_px_raycast(z, sx, sy, sx + 320, sy, list(src))
	var/list/report = list("segments" = 0, "refl_x" = null, "refl_y" = null, "final_hit" = null, "final_x" = null, "final_y" = null)
	if(!hit1)
		return report

	var/atom/target1 = hit1[1]
	spawn_beam_line(x, y, target1.x, target1.y, z, 1)
	report["segments"] = 1

	if(istype(target1, /obj/structure/reflector))
		var/obj/structure/reflector/R = target1
		// Centered reflection: rebase beam vertex at the mirror's exact center.
		var/rx = dmrun_px_center_x(R)
		var/ry = dmrun_px_center_y(R)
		report["refl_x"] = rx
		report["refl_y"] = ry
		var/list/hit2 = dmrun_px_raycast(z, rx, ry, rx, ry + R.reflect_dir_y * 320, list(R))
		if(hit2)
			var/atom/target2 = hit2[1]
			spawn_beam_line(R.x, R.y, target2.x, target2.y, z, 0)
			report["segments"] = 2
			report["final_hit"] = target2.name
			report["final_x"] = hit2[2]
			report["final_y"] = hit2[3]
	else
		report["final_hit"] = target1.name
		report["final_x"] = hit1[2]
		report["final_y"] = hit1[3]
	return report

/obj/machinery/emitter/proc/spawn_beam_line(x1, y1, x2, y2, z_lvl, horiz)
	var/dx = x2 > x1 ? 1 : (x2 < x1 ? -1 : 0)
	var/dy = y2 > y1 ? 1 : (y2 < y1 ? -1 : 0)
	var/cx = x1 + dx
	var/cy = y1 + dy
	while(cx != x2 || cy != y2)
		var/turf/T = locate(cx, cy, z_lvl)
		if(!T)
			break
		var/obj/effect/beam_segment/B = new(T)
		B.icon_state = horiz ? "beam_h" : "beam_v"
		cx += dx
		cy += dy

// ----------------------------------------------------------------------------
// Player Mob with Thin #ifdef DMRUN Hooks & Runtime Grid/Pixel Toggle
// ----------------------------------------------------------------------------

/mob/tester
	name = "Test Engineer"
	icon = 'icons/pixel_demo.dmi'
	icon_state = "player"
	density = 1

/mob/tester/Login()
	..()
	loc = locate(4, 8, 1)
	dmrun_px_reset_step(src)
	src << "<b>Welcome to the DMRun Pixel Movement Playground!</b>"
	src << "Use WASD / Arrow keys to test smooth pixel movement, double airlocks, crate graze-slide, wall-backed closet clamping, slim pillar alpha hitboxes, floor hazards, and centered reflector lasers."
	src << "Use the <b>Toggle Pixel Movement</b> verb anytime to compare Pixel Mode vs Classic Tile Grid."

/mob/tester/Bump(atom/A)
	..()
	if(istype(A, /obj/machinery/door/airlock))
		var/obj/machinery/door/airlock/D = A
		D.open_door()

/mob/tester/verb/Toggle_Pixel_Movement()
	set name = "Toggle Pixel Movement"
	set category = "Pixel Demo"
	dmrun_px_runtime_enabled = !dmrun_px_runtime_enabled
	if(!dmrun_px_runtime_enabled)
		for(var/atom/movable/AM in world)
			dmrun_px_reset_step(AM)
	src << "<b>Pixel movement is now [dmrun_px_enabled() ? "ENABLED (8px stride)" : "DISABLED (classic 32px tile grid)"].</b>"

/mob/tester/verb/Fire_Test_Laser()
	set name = "Fire Test Laser"
	set category = "Pixel Demo"
	var/obj/machinery/emitter/E = locate() in world
	if(E)
		E.Click()

// Thin client movement hook: delegates to dmrun_px_step_dir() when enabled,
// or falls straight through to classic BYOND/DMRun grid Move() when disabled.
/client/Move(atom/newloc, dir_flags)
#ifdef DMRUN
	if(mob && dmrun_px_enabled() && dir_flags)
		return dmrun_px_step_dir(mob, dir_flags)
#endif
	return ..()

// ----------------------------------------------------------------------------
// Automated Self-Test (-D DMRUN_PIXEL_SELFTEST)
// ----------------------------------------------------------------------------

#ifdef DMRUN_PIXEL_SELFTEST
/proc/dmrun_pixel_example_selftest()
	var/list/errors = list()

	// 1. Verify native pixel_ops probe
	var/ops_ver = dmrun_px_native_ops_version()
	if(ops_ver < 4)
		errors += "expected pixel_ops_version >= 4, got [ops_ver]"

	// 2. Verify automatic tight alpha-box derivation on slim pillar (12x28 -> hx=6, hy=14)
	var/obj/structure/pillar/P = locate() in locate(10, 6, 1)
	if(!P)
		errors += "missing slim pillar at (10,6,1)"
	else
		var/list/phe = P.dmrun_px_half_extents()
		if(phe[1] != 6 || phe[2] != 14)
			errors += "pillar alpha half-extents expected (6,14), got ([phe[1]],[phe[2]])"

	var/mob/tester/M = new(locate(4, 8, 1))
	dmrun_px_reset_step(M)

	// 3. Double airlock tie-break + open-doorway Corner Correction
	var/obj/machinery/door/airlock/D_north = locate() in locate(7, 9, 1)
	var/obj/machinery/door/airlock/D_south = locate() in locate(7, 8, 1)
	if(!D_north || !D_south)
		errors += "missing double airlocks at (7,8..9,1)"
	else
		M.loc = locate(6, 8, 1)
		dmrun_px_apply_step(M, 8, 10) // mostly on D_south (y=8), barely overlapping D_north (y=9)
		var/list/tie = dmrun_px_sweep_axis(M, 16, 0)
		if(tie[2] != D_south)
			errors += "double-door tie-break expected south door, got [tie[2]]"
		D_south.open_door()
		M.loc = locate(6, 8, 1)
		dmrun_px_apply_step(M, 8, 12) // grazing closed D_north next to open D_south
		var/nudge = dmrun_px_corner_nudge(M, 12, 0, D_north)
		if(nudge >= 0)
			errors += "expected negative (south) corner-nudge into open door, got [nudge]"
		D_south.close_door()

	// 4. Crate graze-slide vs intentional head-on push
	var/obj/structure/crate/CR = locate() in locate(3, 5, 1)
	if(!CR)
		errors += "missing crate at (3,5,1)"
	else
		M.loc = locate(2, 6, 1)
		dmrun_px_apply_step(M, 10, -11) // slight graze overlap against crate top edge
		dmrun_px_step(M, 12, 0)
		if(CR.x != 3 || CR.y != 5 || CR.step_x != 0 || CR.step_y != 0)
			errors += "grazing crate should slide past without pushing; crate at ([CR.x],[CR.y]) step=([CR.step_x],[CR.step_y])"
		M.loc = locate(2, 5, 1)
		dmrun_px_apply_step(M, 10, 0) // head-on push East
		dmrun_px_step(M, 12, 0)
		if(CR.step_x <= 0 && CR.x == 3)
			errors += "head-on push failed to move crate"

	// 5. Wall-backed closet flush clamping
	var/obj/structure/closet/CL = locate() in locate(2, 4, 1)
	if(!CL)
		errors += "missing wall-backed closet at (2,4,1)"
	else
		M.loc = locate(3, 4, 1)
		dmrun_px_apply_step(M, -10, 0) // push West toward wall (1,4)
		dmrun_px_step(M, -12, 0)
		if(CL.x != 2 || CL.y != 4 || CL.step_x != 0 || CL.step_y != 0)
			errors += "wall-backed closet shifted into wall gap: ([CL.x],[CL.y]) step=([CL.step_x],[CL.step_y])"

	// 6. Sub-tile floor hazard trigger
	var/obj/effect/hazard_pad/HP = locate() in locate(12, 6, 1)
	if(!HP)
		errors += "missing hazard pad at (12,6,1)"
	else
		M.loc = locate(11, 6, 1)
		dmrun_px_apply_step(M, 10, 0)
		dmrun_px_step(M, 10, 0)
		if(HP.trigger_count < 1)
			errors += "floor hazard pad did not trigger on sub-tile overlap"

	// 7. Centered reflector raycast via dmrun_native_sprite_ray_hit()
	var/obj/machinery/emitter/E = locate() in locate(9, 3, 1)
	if(!E)
		errors += "missing emitter at (9,3,1)"
	else
		var/list/beam = E.fire_beam()
		var/expected_rx = (12 - 1) * 32
		var/expected_ry = (3 - 1) * 32
		if(beam["segments"] != 2)
			errors += "expected 2 beam segments (emitter->reflector->wall), got [beam["segments"]]"
		if(beam["refl_x"] != expected_rx || beam["refl_y"] != expected_ry)
			errors += "reflector vertex not centered: got ([beam["refl_x"]],[beam["refl_y"]]), expected ([expected_rx],[expected_ry])"
		if(beam["final_hit"] != "reinforced wall" || abs(beam["final_x"] - expected_rx) > 1)
			errors += "reflected north beam misaligned: hit=[beam["final_hit"]] at ([beam["final_x"]],[beam["final_y"]])"

	// 8. Runtime grid toggle resets smoothly
	dmrun_px_runtime_enabled = 0
	if(dmrun_px_enabled())
		errors += "runtime toggle failed to disable pixel movement"
	dmrun_px_runtime_enabled = 1

	del(M)
	if(errors.len)
		for(var/err in errors)
			world.log << "PIXEL_EXAMPLE_SELFTEST_FAIL: [err]"
	else
		world.log << "PIXEL_EXAMPLE_SELFTEST_PASS"
#endif
