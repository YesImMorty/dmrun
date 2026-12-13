/datum/z/work()
	var/static/local = record("override-z")
	return "[..()]/[local]"

/datum/z
	var/static/late = record("reopened-z")

/datum/a/sibling/var/static/marker = record("a-sibling")
/proc/never_called()
	var/static/p = record("global proc")

/datum/unrelated
	parent_type = /datum/z
	var/static/marker = record("explicit parent_type")
