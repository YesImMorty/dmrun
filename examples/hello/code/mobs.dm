/mob
	icon = 'icons/pets.dmi'
	density = 1

/mob/player
	icon_state = "corgi"
	desc = "A loyal corgi."

/mob/player/Login()
	..()
	loc = locate(4, 4, 1)
	world << "[src] has joined [world.name]."
	src << "Welcome! Arrow keys move, clicking examines."

/mob/player/Logout()
	world << "[src] has left."
	del(src)

/mob/player/verb/say(msg as text)
	if(!msg)
		return
	view(src) << "[src] says, \"[msg]\""

/mob/player/verb/look()
	var/count = 0
	for(var/atom/movable/A in oview(src))
		src << "You see \a [A]."
		count++
	if(!count)
		src << "You see nothing interesting."

/mob/player/verb/count_cats()
	var/n = 0
	for(var/mob/cat/C in view(src))
		// Data stays canonical English even when the client reads Chinese.
		if(C.name == "cat" || C.name == "Runtime")
			n++
	src << "There [n == 1 ? "is" : "are"] [n] cat\s nearby."

/mob/player/verb/bytes(msg as text)
	src << "\"[msg]\" is [length(msg)] bytes, [length_char(msg)] characters."

/mob/player/Bump(atom/A)
	if(istype(A, /mob/cat))
		view(src) << "[src] bumps into [A]. [A] hisses!"
	else
		src << "You bump into [A]."

/mob/cat
	name = "cat"
	icon_state = "cat"
	desc = "A small, fluffy cat."

/mob/cat/runtime
	name = "Runtime"
	icon_state = "cat2"
	gender = FEMALE
	desc = "The CMO's cat. She has seen things."

/mob/cat/New()
	..()
	spawn(rand(5, 15)) wander()

/mob/cat/proc/wander()
	if(prob(60))
		step_rand(src)
	if(prob(3))
		view(src) << "[src] meows."
	else if(prob(3))
		view(src) << "[src] licks \his paw."
	spawn(rand(8, 20)) wander()

/atom/Click()
	usr << "That's \a [src]. [desc]"

/mob/player/verb/who()
	var/list/seen = list()
	for(var/mob/M in view(src))
		if(M != src)
			seen += M
	src << "Around you: [english_list(seen)]."
	// Custom separator: the native override declines, the DM body runs.
	src << "Or, by the book: [english_list(seen, and_text = " or ")]."

/mob/player/verb/notebook()
	var/html = "<h3>Notebook</h3><p>Links call back into DM through Topic().</p><a href='?src=\ref[src];action=wave'>Wave</a> | <a href='?src=\ref[src];action=count'>Count cats</a>"
	usr << browse(html, "window=notebook;size=320x180")

/mob/player/Topic(href, list/href_list)
	switch(href_list["action"])
		if("wave")
			view(src) << "[src] waves from the notebook."
		if("count")
			count_cats()

/mob/player/verb/rename()
	var/new_name = input(usr, "Pick a new name.", "Rename", name) as text
	if(!new_name)
		return
	if(alert(usr, "Change your name to [new_name]?", "Rename", "Yes", "No") != "Yes")
		return
	world << "[name] is now known as [new_name]."
	name = new_name
