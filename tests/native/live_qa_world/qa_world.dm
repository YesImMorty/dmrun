// Standalone DMRun Native Client Full Realistic Player-Journey QA World.
// Simulates a complete SS13/TGstation/SPLURT-zh session from lobby login to live station gameplay:
//  1. Lobby login (`mob/Login()`): full-size `title_browser` with Join link + `.dmf` `infobuttons`
//     + pre-warmed hidden utility/TGUI browsers (`asset_cache_browser`, `Tooltip`, `tgui_say`,
//     `browseroutput`, `statbrowser`, `tgui-window-1`)
//  2. `.dmf` top action buttons (`Reconnect`, `Emotes`, `OOC`, `Wiki`, `Rules`) & categorized verbs
//  3. Rich SS13 HTML chat (`.engineering`, `.userdanger`, `.ooc`, `%E9%A6%96%E9%A1%B5` percent-encoded UTF-8,
//     and inline `<img src="data:image/png;base64,..." width="16" height="16">`)
//  4. Real HTTP `/rsc/beep.wav` WAV sound playback
//  5. TG-style `KeyDown`/`KeyUp` skin macros for continuous hold-to-move with `NO_STEPS` ghost (`glide_size = -1`)
//  6. Real `MouseDrag` -> `MouseDrop` interaction (`/obj/qa_crate` dropped onto `/obj/qa_disposal`)
//  7. Live `animate()` world orbiter rotation/orbit + animated `v.screen` HUD element + `flick("spark", target)`
//  8. Clickable bottom HUD button (`screen_loc = "CENTER:0,SOUTH:0"`) opening `tgui-window-1` via `winset()`
//     + live `output(json, "tgui-window-1:updateMessage")` JS push + TGUI `Topic()` round-trip
//  9. Multi-plane `BLEND_MULTIPLY` dark lighting + bright lamps (true sRGB contrast audit)
// 10. Real-time 20 FPS tick cadence (`tick_lag = 0.5`)

#define LIGHTING_PLANE 15
#define HUD_PLANE 40

var/obj/qa_orbiter/global_orbiter
var/obj/qa_spark_target/global_spark_target

world
	fps = 20
	view = "15x15"
	maxx = 25
	maxy = 25
	maxz = 1
	turf = /turf/dark_floor
	mob = /mob/qa_lobby

/turf/dark_floor
	name = "dark station floor"
	icon = 'sprites.dmi'
	icon_state = "dark_floor"
	layer = 2

/obj/light_shadow
	name = "ambient shadow"
	icon = 'sprites.dmi'
	icon_state = "shadow"
	plane = LIGHTING_PLANE
	layer = 2
	mouse_opacity = 0

/obj/light_lamp
	name = "station lamp"
	icon = 'sprites.dmi'
	icon_state = "lamp"
	plane = LIGHTING_PLANE
	layer = 3
	mouse_opacity = 0

/obj/qa_crate
	name = "QA Supply Crate"
	icon = 'sprites.dmi'
	icon_state = "crate"
	layer = 4
	mouse_opacity = 2

/obj/qa_crate/MouseDrop(atom/over_object, src_location, over_location, src_control, over_control, params)
	if(usr && istype(over_object, /obj/qa_disposal))
		usr << "QA_MOUSE_DROP_OK:[name]->[over_object.name]"
		loc = over_object.loc

/obj/qa_disposal
	name = "QA Disposal Unit"
	icon = 'sprites.dmi'
	icon_state = "disposal"
	layer = 3.5
	mouse_opacity = 2

/obj/qa_orbiter
	name = "QA Orbiting Marker"
	icon = 'sprites.dmi'
	icon_state = "orbiter"
	layer = 5
	mouse_opacity = 0

/obj/qa_spark_target
	name = "QA Spark Conduit"
	icon = 'sprites.dmi'
	icon_state = "disposal"
	layer = 4
	mouse_opacity = 2

/obj/screen/lighting_master
	name = "lighting plane master"
	screen_loc = "CENTER-7,CENTER-7"
	plane = LIGHTING_PLANE
	appearance_flags = PLANE_MASTER
	blend_mode = BLEND_MULTIPLY
	mouse_opacity = 0

/obj/screen/qa_hud_btn
	name = "QA HUD Button"
	icon = 'sprites.dmi'
	icon_state = "hud_btn"
	screen_loc = "CENTER:0,SOUTH:0"
	plane = HUD_PLANE
	layer = 20
	mouse_opacity = 2

/obj/screen/qa_hud_btn/Click(location, control, params)
	if(usr)
		usr << "QA_HUD_CLICKED:[params] HUD_CLICK_OK"
		usr << sound('beep.wav', volume = 75, channel = 6)
		winset(usr, "tgui-window-1", "is-visible=true;size=640x480")
		usr << output("{\"type\":\"data\",\"payload\":{\"status\":\"ONLINE\"}}", "tgui-window-1:updateMessage")

/obj/screen/qa_hud_anim
	name = "QA Animated HUD Pulse"
	icon = 'sprites.dmi'
	icon_state = "hud_anim"
	screen_loc = "WEST:0,SOUTH:0"
	plane = HUD_PLANE
	layer = 20
	mouse_opacity = 0

/mob/qa_lobby
	name = "Lobby Observer"
	icon = 'sprites.dmi'
	icon_state = "ghost"
	layer = 4
	glide_size = -1

/mob/qa_lobby/Login()
	..()
	loc = locate(5, 5, 1)
	if(!client)
		return
	// Pre-warm TGstation/SPLURT-zh background/docked utility & pooled TGUI browsers (must stay hidden!)
	src << browse("<html><head><title>asset_cache_browser</title></head><body></body></html>", "window=asset_cache_browser")
	src << browse("<html><head><title>Tooltip</title></head><body>Tooltip</body></html>", "window=Tooltip")
	src << browse("<html><head><title>tgui_say</title></head><body><script>window.Byond={};</script></body></html>", "window=tgui_say")
	src << browse("<html><head><title>browseroutput</title></head><body><script>window.Byond={};</script></body></html>", "window=browseroutput")
	src << browse("<html><head><title>statbrowser</title></head><body><script>window.Byond={};</script></body></html>", "window=statbrowser")
	src << browse("<html><head><meta id=\"tgui:windowId\" content=\"tgui-window-1\" /><script>var isByond = window.cef_to_byond && location.hostname===\"127.0.0.1\";</script></head><body><div id=\"react-root\"></div></body></html>", "window=tgui-window-1;file=tgui-window-1.html;titlebar=0")

	// Open the full-size lobby title_browser with CSS + Join link (even if cramped size is requested, client enforces full lobby floor)
	var/lobby_html = "<html><head><title>Station Lobby</title><style>body{background:#121622;color:#e6edf7;font-family:sans-serif;padding:24px;}a.join{display:inline-block;padding:10px 18px;background:#2f6feb;color:#fff;text-decoration:none;border-radius:6px;}</style></head><body><h1>欢迎来到空间站大厅</h1><p>准备进入值班岗位。</p><a class=\"join\" href=\"byond://?join=1\">加入空间站</a></body></html>"
	src << browse(lobby_html, "window=title_browser;size=220x180")
	src << "QA_LOBBY_READY"

/mob/qa_ghost
	name = "QA Ghost"
	icon = 'sprites.dmi'
	icon_state = "ghost"
	layer = 4
	glide_size = -1

/mob/qa_ghost/verb/Emotes()
	set category = "IC"
	set name = "Emotes"
	usr << "EMOTE_TRIGGERED_OK"

/mob/qa_ghost/verb/OOC()
	set category = "OOC"
	set name = "OOC"
	usr << "<span class='ooc'>OOC: Station channel active</span>"

/mob/qa_ghost/verb/Wiki()
	set category = "Station"
	set name = "Wiki"
	usr << "WIKI_OPENED_OK"

/mob/qa_ghost/verb/Rules()
	set category = "Station"
	set name = "Rules"
	usr << "RULES_OPENED_OK"

/mob/qa_ghost/verb/TriggerSpark()
	set category = "Station"
	set name = "TriggerSpark"
	if(global_spark_target)
		flick("spark", global_spark_target)
		usr << "QA_FLICK_TRIGGERED"

/client
	var/list/keys_held = list()
	var/move_ticks = 0
	var/joined_station = 0

/client/verb/KeyDown(key as text)
	set hidden = 1
	set instant = 1
	var/k = uppertext(key)
	keys_held[k] = 1
	// Immediate first step on press just like TGstation
	if(k == "W" || k == "NORTH")
		StepDir(NORTH)
	else if(k == "S" || k == "SOUTH")
		StepDir(SOUTH)
	else if(k == "D" || k == "EAST")
		StepDir(EAST)
	else if(k == "A" || k == "WEST")
		StepDir(WEST)

/client/verb/KeyUp(key as text)
	set hidden = 1
	set instant = 1
	keys_held -= uppertext(key)

/client/proc/StepDir(dir_val)
	if(!mob)
		return
	var/turf/T = get_step(mob, dir_val)
	if(T)
		// Keep corridor movement inside the main station bay (x <= 19) so interactive fixtures remain in view
		if(joined_station && T.x > 19)
			return
		mob.loc = T
		mob.dir = dir_val
		move_ticks += 1

/client/Move(n, direct)
	StepDir(direct)
	return 1

/client/proc/EnterStation()
	if(joined_station)
		return
	joined_station = 1

	// Close the full-size lobby browser cleanly
	src << browse(null, "window=title_browser")
	winset(src, "title_browser", "is-visible=false")

	var/mob/old_mob = mob
	var/mob/qa_ghost/M = new(locate(12, 12, 1))
	mob = M
	eye = M
	if(old_mob && old_mob != M)
		del(old_mob)

	screen.Cut()
	screen += new /obj/screen/lighting_master()
	screen += new /obj/screen/qa_hud_btn()

	var/obj/screen/qa_hud_anim/hud_anim = new()
	screen += hud_anim
	animate(hud_anim, pixel_y = 12, time = 4, loop = -1)

	// Send categorized verb metadata via statbrowser protocol just like TGstation
	var/verbs_json = json_encode(list("type" = "init_verbs", "payload" = list("verblist" = list(list("IC", "Emotes"), list("OOC", "OOC"), list("Station", "Wiki"), list("Station", "Rules"), list("Station", "TriggerSpark")))))
	src << output(verbs_json, "statbrowser:update")

	// Emit a real WAV sound cue to verify HTTP /rsc/beep.wav download + audio playback
	src << sound('beep.wav', volume = 80, channel = 5)

	// Emit rich SS13 HTML chat with semantic CSS classes, percent-encoded UTF-8 Chinese, and inline data:image PNG
	var/badge_img = "<img src=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==\" width=\"16\" height=\"16\" alt=\"badge\">"
	src << "<span class='engineering'>【工程频道】空间站主反应堆上线</span> <span class='userdanger'>警报：船体压力校准中</span> <span class='ooc'>OOC: %E9%A6%96%E9%A1%B5</span> [badge_img]"

	src << "QA_STATION_JOINED"
	src << "QA_WORLD_READY"

/client/Topic(href, href_list, hsrc)
	..()
	if(href_list["join"] == "1")
		EnterStation()
		return
	if(href_list["tgui"] == "1")
		src << "TGUI_TOPIC_OK"
		return

/world/New()
	..()
	// Populate dark lighting plane across the room, leaving row y=18 completely shadowed for sRGB audit
	for(var/x = 1 to maxx)
		for(var/y = 1 to maxy)
			var/turf/T = locate(x, y, 1)
			if(T)
				new /obj/light_shadow(T)

	// Bright lamps at (14, 12) for sRGB contrast + over interactive station fixtures at y=15
	for(var/list/pos in list(list(14, 12), list(14, 15), list(15, 15), list(16, 15), list(17, 15)))
		var/turf/lamp_t = locate(pos[1], pos[2], 1)
		if(lamp_t)
			new /obj/light_lamp(lamp_t)

	// Interactive station fixtures: crate -> disposal drag-drop, orbiting animate() marker, and flick() conduit
	new /obj/qa_crate(locate(15, 15, 1))
	new /obj/qa_disposal(locate(16, 15, 1))
	global_spark_target = new /obj/qa_spark_target(locate(17, 15, 1))
	global_orbiter = new /obj/qa_orbiter(locate(14, 15, 1))
	animate(global_orbiter, transform = turn(matrix(), 120), pixel_x = 8, time = 3, loop = -1)
	animate(transform = turn(matrix(), 240), pixel_x = -8, time = 3)
	animate(transform = matrix(), pixel_x = 0, time = 3)

/world/Tick()
	// Continuous movement while keys are held via TG-style KeyDown/KeyUp
	for(var/client/C)
		var/d = 0
		if(C.keys_held["W"] || C.keys_held["NORTH"])
			d |= NORTH
		if(C.keys_held["S"] || C.keys_held["SOUTH"])
			d |= SOUTH
		if(C.keys_held["D"] || C.keys_held["EAST"])
			d |= EAST
		if(C.keys_held["A"] || C.keys_held["WEST"])
			d |= WEST
		if(d)
			C.StepDir(d)
