/world/maxz = 3
/obj/item
/mob/living/carbon/human

/datum/record
    var/peer
    var/list/shared
    var/label
    Write(savefile/F)
        F["custom"] << label
        F["shared"] << shared
        F["peer"] << peer
    Read(savefile/F)
        // Read the backreference before the directory containing its target.
        F["peer"] >> peer
        F["shared"] >> shared
        F["custom"] >> label
