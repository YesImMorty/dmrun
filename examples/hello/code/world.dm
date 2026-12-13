/world
	name = "Hello Station"
	mob = /mob/player
	view = 6

/world/New()
	..()
	world.log << "[name] up: [maxx]x[maxy], [length(typesof(/obj/toy)) - 1] kinds of toy"

/area/hall
	name = "main hall"

/area/core
	name = "\improper AI core"

/turf
	name = "floor"
	icon = 'icons/floors.dmi'
	icon_state = "floor"

/turf/core
	icon_state = "dark"

/turf/wall
	name = "wall"
	icon = 'icons/walls.dmi'
	icon_state = "riveted"
	density = 1
	opacity = 1

/turf/Entered(atom/movable/A, atom/old)
	..()
	if(ismob(A) && old && old.loc != loc)
		A << "You enter [loc]."
