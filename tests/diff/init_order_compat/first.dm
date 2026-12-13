/datum/z
	var/static/inherited = record("type-z")
	proc/work()
		var/static/local = record("proc-z")
		return local

/datum/a/child/var/static/early = record("a-child")
/datum/a/var/static/unused = record("type-a")
/datum/a/proc/work()
	var/static/local = record("proc-a")

/datum/z/child/work()
	var/static/local = record("override-child")
	return "[..()]/[local]"
