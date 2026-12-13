// Portable active-active state channel for BYOND and dmrun. Include this file
// in the game and override on_state() to apply keys to real atoms/datums.
/datum/dmrun_sync
	var/relay
	var/token
	var/writer
	var/revision = 0
	var/poll_delay = 1
	var/list/values = list()
	var/list/revisions = list()
	var/polling = FALSE
	var/mutation_seq = 0

/datum/dmrun_sync/New(relay, token, writer)
	src.relay = relay
	src.token = token
	src.writer = writer

/datum/dmrun_sync/proc/request(path, method = "GET", list/form = null)
	var/list/http = world.Export("[relay][path]", form, FALSE, null, method)
	if(!http || !http["CONTENT"])
		return null
	return json_decode(file2text(http["CONTENT"]))

/datum/dmrun_sync/proc/mutation_id()
	mutation_seq++
	return "[world.time]-[mutation_seq]"

/datum/dmrun_sync/proc/write(key, op, value = null, expected = null)
	var/list/form = list(
		"token" = token,
		"writer" = writer,
		"id" = mutation_id(),
		"key" = key,
		"op" = op,
	)
	if(op != "remove")
		form["value"] = json_encode(value)
	if(!isnull(expected))
		form["expected"] = expected
	var/list/result = request("/sync/write", "POST", form)
	return result

/datum/dmrun_sync/proc/set_value(key, value, expected = null)
	return write(key, "set", value, expected)

/datum/dmrun_sync/proc/add(key, amount)
	return write(key, "add", amount)

/datum/dmrun_sync/proc/remove(key, expected = null)
	return write(key, "remove", null, expected)

/datum/dmrun_sync/proc/apply_event(list/event)
	var/key = event["key"]
	if(event["op"] == "remove")
		values -= key
		revisions -= key
	else
		values[key] = event["value"]
		revisions[key] = event["revision"]
	on_state(key, event["value"], event)

// Override for actual world/mob updates. The base store remains useful for
// character-shaped records without mapping raw BYOND references across engines.
/datum/dmrun_sync/proc/on_state(key, value, list/event)
	return

/datum/dmrun_sync/proc/poll()
	set waitfor = FALSE
	while(polling)
		var/list/result = request("/sync/events?since=[revision]&token=[url_encode(token)]")
		if(result)
			if(result["reset"])
				values = result["values"]
				revisions = result["revisions"]
				for(var/key in values)
					on_state(key, values[key], null)
			for(var/list/event in result["events"])
				apply_event(event)
			revision = result["revision"]
		sleep(poll_delay)

/datum/dmrun_sync/proc/start()
	if(polling)
		return
	polling = TRUE
	poll()

/datum/dmrun_sync/proc/stop()
	polling = FALSE
