// DMRun Starter Station — Self-contained MIT/CC0 SS13-style demo codebase.
// Plain DreamMaker: compiles cleanly in DMRun, indexes in World Studio 2.0,
// supports Smart Connect (cables, smart atmos pipes, disposals), wall smoothing,
// DMM engineering lint, and Live Mapping Mode.

/world
	name = "DMRun Starter Station"
	icon_size = 32
	mob = /mob/living/carbon/human
	turf = /turf/open/space
	area = /area/space
	view = 7

/world/New()
	..()
	for(var/turf/closed/wall/W in world)
		W.update_smooth()
	world.log << "[name] ready: [maxx]x[maxy]x[maxz]"

// ============================================================================
// Base interaction
// ============================================================================

/atom/Click()
	usr << "You examine [name]. [desc]"

// ============================================================================
// Areas
// ============================================================================

/area
	name = "Space"

/area/space
	name = "Deep Space"

/area/station
	name = "Station"

/area/station/hallway
	name = "Central Hallway"

/area/station/bridge
	name = "Bridge"

/area/station/engineering
	name = "Engineering"

/area/station/atmos
	name = "Atmospherics"

/area/station/medbay
	name = "Medbay"

// ============================================================================
// Turfs
// ============================================================================

/turf
	icon = 'icons/turfs.dmi'
	layer = 2

/turf/open
	density = 0
	opacity = 0

/turf/open/space
	name = "space"
	desc = "The cold, silent vacuum of deep space."
	icon_state = "space"

/turf/open/floor
	name = "floor"
	desc = "Standard station decking."
	icon_state = "floor_iron"

/turf/open/floor/iron
	name = "iron floor"
	desc = "Brushed steel station floor tiles."
	icon_state = "floor_iron"

/turf/open/floor/plating
	name = "plating"
	desc = "Heavy industrial hull plating beneath the floor tiles."
	icon_state = "floor_plating"

/turf/open/floor/blue
	name = "command floor"
	desc = "Blue-trimmed command deck tiling."
	icon_state = "floor_blue"

/turf/open/floor/white
	name = "medical floor"
	desc = "Clean white clinical floor tiling."
	icon_state = "floor_white"

/turf/closed
	density = 1
	opacity = 1

/turf/closed/wall
	name = "wall"
	desc = "A solid station bulkhead."
	icon_state = "wall-0"
	density = 1
	opacity = 1
	var/smoothing_flags = 1
	var/base_icon_state = "wall"

/turf/closed/wall/proc/connects_to(turf/T)
	if(!T)
		return 0
	if(istype(T, /turf/closed/wall))
		return 1
	for(var/obj/O in T)
		if(istype(O, /obj/machinery/door/airlock) || istype(O, /obj/structure/window/reinforced))
			return 1
	return 0

/turf/closed/wall/proc/update_smooth()
	var/mask = 0
	if(y < world.maxy && connects_to(locate(x, y + 1, z)))
		mask |= 1
	if(y > 1 && connects_to(locate(x, y - 1, z)))
		mask |= 2
	if(x < world.maxx && connects_to(locate(x + 1, y, z)))
		mask |= 4
	if(x > 1 && connects_to(locate(x - 1, y, z)))
		mask |= 8
	icon_state = "[base_icon_state]-[mask]"

/turf/closed/wall/iron
	name = "iron wall"
	desc = "An interior steel bulkhead."
	icon_state = "wall-0"
	base_icon_state = "wall"

/turf/closed/wall/reinforced
	name = "reinforced wall"
	desc = "An armored plasteel hull wall built to hold atmosphere against deep space."
	icon_state = "rwall-0"
	base_icon_state = "rwall"

// ============================================================================
// Airlocks & Doors
// ============================================================================

/obj/machinery
	icon = 'icons/objs.dmi'
	layer = 3

/obj/machinery/door
	density = 1
	opacity = 1
	layer = 3.1

/obj/machinery/door/airlock
	name = "airlock"
	desc = "A pressurized station airlock. Click or walk into it to cycle."
	icon_state = "airlock_closed"
	var/open = 0
	var/base_state = "airlock"

/obj/machinery/door/airlock/proc/open_door(mob/user)
	if(open)
		return
	open = 1
	density = 0
	opacity = 0
	layer = 2.7
	icon_state = "[base_state]_open"
	if(user)
		user << "The [name] slides open."

/obj/machinery/door/airlock/proc/close_door(mob/user)
	if(!open)
		return
	for(var/mob/M in loc)
		if(user)
			user << "The [name] cannot close while [M] is standing in the doorway."
		return
	open = 0
	density = 1
	opacity = 1
	layer = 3.1
	icon_state = "[base_state]_closed"
	if(user)
		user << "The [name] seals shut."

/obj/machinery/door/airlock/proc/toggle_door(mob/user)
	if(open)
		close_door(user)
	else
		open_door(user)

/obj/machinery/door/airlock/Click()
	if(get_dist(usr, src) <= 1)
		toggle_door(usr)
	else
		..()

/obj/machinery/door/airlock/Bumped(atom/movable/AM)
	if(!open && ismob(AM))
		open_door(AM)

/obj/machinery/door/airlock/command
	name = "command airlock"
	desc = "A reinforced blue-trimmed Bridge airlock."
	icon_state = "airlock_cmd_closed"
	base_state = "airlock_cmd"

/obj/machinery/door/airlock/engineering
	name = "engineering airlock"
	desc = "A yellow-striped Engineering & Atmos airlock."
	icon_state = "airlock_eng_closed"
	base_state = "airlock_eng"

/obj/machinery/door/airlock/medical
	name = "medical airlock"
	desc = "A clean white Medbay airlock."
	icon_state = "airlock_med_closed"
	base_state = "airlock_med"

/obj/machinery/door/airlock/external
	name = "external airlock"
	desc = "A heavy hazard-striped hull airlock separating station atmosphere from space."
	icon_state = "airlock_ext_closed"
	base_state = "airlock_ext"

// ============================================================================
// Structures & Furniture
// ============================================================================

/obj/structure
	icon = 'icons/objs.dmi'
	layer = 2.9

/obj/structure/window
	name = "window"
	desc = "A clear reinforced glass pane."
	icon_state = "rwindow"
	density = 1
	opacity = 0
	layer = 3.2

/obj/structure/window/reinforced
	name = "reinforced window"
	desc = "A thick plasteel-framed airtight viewport."
	icon_state = "rwindow"

/obj/structure/grille
	name = "grille"
	desc = "A sturdy steel protective lattice."
	icon_state = "grille"
	density = 1
	opacity = 0
	layer = 3.05

/obj/structure/table
	name = "table"
	desc = "A brushed-steel workstation table."
	icon_state = "table"
	density = 1
	opacity = 0
	layer = 2.8

/obj/structure/chair
	name = "office chair"
	desc = "A padded swivel chair. Rotate with Q/R in World Studio."
	icon_state = "chair"
	density = 0
	opacity = 0
	layer = 2.85

/obj/structure/closet
	name = "supply closet"
	desc = "A heavy metal storage locker. Click to open or close."
	icon_state = "closet_closed"
	density = 1
	opacity = 1
	layer = 2.9
	var/open = 0

/obj/structure/closet/Click()
	if(get_dist(usr, src) <= 1)
		open = !open
		density = !open
		opacity = !open
		icon_state = open ? "closet_open" : "closet_closed"
		usr << "You [open ? "open" : "close"] the [name]."
	else
		..()

// ============================================================================
// Power Cables (Smart Connect compatible: icon_state "0-1".."4-8")
// ============================================================================

/obj/structure/cable
	name = "power cable"
	desc = "An insulated station power cable."
	icon = 'icons/pipes.dmi'
	icon_state = "0-2"
	color = "#ffd447"
	density = 0
	opacity = 0
	layer = 2.44

/obj/structure/cable/yellow
	name = "yellow power cable"
	color = "#ffd447"

/obj/structure/cable/red
	name = "red HV power cable"
	color = "#ff5555"

/obj/structure/cable/blue
	name = "blue auxiliary cable"
	color = "#4da6ff"

// ============================================================================
// Smart Atmospherics Pipes (Smart Connect compatible: piping_layer 1..5)
// ============================================================================

/obj/machinery/atmospherics
	icon = 'icons/pipes.dmi'
	density = 0
	opacity = 0
	layer = 2.4

/obj/machinery/atmospherics/pipe
	name = "atmospherics pipe"

/obj/machinery/atmospherics/pipe/smart
	name = "smart atmos pipe"

/obj/machinery/atmospherics/pipe/smart/manifold4w
	name = "smart atmos pipe"
	desc = "A self-connecting atmospheric manifold pipe."
	icon_state = "pipe"
	var/piping_layer = 2
	var/pipe_color = null

/obj/machinery/atmospherics/pipe/smart/manifold4w/supply
	name = "supply pipe"
	desc = "Distributes breathable air across the station (Layer 2)."
	color = "#00aaff"
	piping_layer = 2
	pixel_x = -3
	pixel_y = -3

/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers
	name = "scrubber pipe"
	desc = "Extracts waste gases back to Atmospherics (Layer 4)."
	color = "#ff5555"
	piping_layer = 4
	pixel_x = 3
	pixel_y = 3

// ============================================================================
// Disposal Pipes (Smart Connect compatible)
// ============================================================================

/obj/structure/disposalpipe
	name = "disposal pipe"
	desc = "A wide pneumatic waste-disposal conduit."
	icon = 'icons/pipes.dmi'
	density = 0
	opacity = 0
	layer = 2.35

/obj/structure/disposalpipe/segment
	name = "disposal pipe segment"
	icon_state = "disposal_seg"

/obj/structure/disposalpipe/junction
	name = "disposal pipe junction"
	icon_state = "disposal_junc"

// ============================================================================
// Station Machinery (APC, Computers, Lights)
// ============================================================================

/obj/machinery/power
	icon = 'icons/objs.dmi'

/obj/machinery/power/apc
	name = "area power controller"
	desc = "Regulates electrical power for the local station area."
	icon_state = "apc"
	density = 0
	opacity = 0
	layer = 3.3

/obj/machinery/computer
	name = "station console"
	desc = "An interactive station terminal. Click to toggle power."
	icon_state = "computer_on"
	density = 1
	opacity = 0
	layer = 2.95
	var/powered = 1

/obj/machinery/computer/Click()
	if(get_dist(usr, src) <= 1)
		powered = !powered
		icon_state = powered ? "computer_on" : "computer_off"
		usr << "You switch the [name] [powered ? "online" : "offline"]."
	else
		..()

/obj/machinery/light
	name = "light fixture"
	desc = "A wall-mounted station light tube. Click to switch on or off."
	icon_state = "light_on"
	density = 0
	opacity = 0
	layer = 3.3
	luminosity = 5
	var/on = 1

/obj/machinery/light/Click()
	if(get_dist(usr, src) <= 2)
		on = !on
		icon_state = on ? "light_on" : "light_off"
		luminosity = on ? 5 : 0
		usr << "You flip the [name] [on ? "on" : "off"]."
	else
		..()

// ============================================================================
// Landmarks
// ============================================================================

/obj/effect
	icon = 'icons/objs.dmi'

/obj/effect/landmark
	name = "landmark"
	density = 0
	opacity = 0
	invisibility = 101
	layer = 10

/obj/effect/landmark/start
	name = "crew spawn"
	desc = "Starting arrival coordinate for newly connected crewmembers."
	icon_state = "landmark"

// ============================================================================
// Crewmember Mob
// ============================================================================

/mob/living
	density = 1
	layer = 4

/mob/living/carbon
	name = "carbon"

/mob/living/carbon/human
	name = "Crewmember"
	desc = "A station crewmember in a standard utility jumpsuit."
	icon = 'icons/mobs.dmi'
	icon_state = "human"
	density = 1

/mob/living/carbon/human/Login()
	..()
	var/turf/spawn_turf = locate(16, 13, 1)
	for(var/obj/effect/landmark/start/S in world)
		if(isturf(S.loc))
			spawn_turf = S.loc
			break
	loc = spawn_turf
	world << "[src] has arrived at [world.name]."
	src << "Welcome to [world.name]! Walk with WASD/arrows; click or bump airlocks, consoles, closets, and lights."

/mob/living/carbon/human/Logout()
	world << "[src] has departed."
	del(src)

/mob/living/carbon/human/Bump(atom/A)
	if(istype(A, /obj/machinery/door/airlock))
		var/obj/machinery/door/airlock/D = A
		if(!D.open)
			D.open_door(src)
			return
	..()

/mob/living/carbon/human/verb/say(msg as text)
	if(!msg)
		return
	view(src) << "[src] says, \"[msg]\""
