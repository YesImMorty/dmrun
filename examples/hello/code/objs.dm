/obj/toy
	icon = 'icons/toy.dmi'

/obj/toy/mech
	name = "toy mech"
	icon_state = "ripleytoy"
	desc = "A small plastic mech."

/obj/toy/nuke
	name = "nuclear fission explosive toy"
	icon_state = "nuketoy"
	desc = "A plastic model of a Nuclear Fission Explosive."

/obj/toy/ai
	name = "\improper AI toy"
	icon_state = "AI"
	desc = "A little toy model AI core with real law announcing action!"

/obj/toy/Click()
	..()
	if(get_dist(usr, src) <= 1)
		usr << "You squeeze [src]."
