var/datum/dmrun_sync/sync
var/mob/character
var/shared_counter = 0
/mob/var/sync_health = 0

/datum/dmrun_sync/on_state(key, value, list/event)
	if(key == "counter:test")
		shared_counter = value
	if(key == "player:shared" && character)
		character.name = value["name"]
		character.sync_health = value["health"]

world/New()
	var/token = world.GetConfig("env", "DMRUN_SYNC_TOKEN")
	var/writer = world.GetConfig("env", "DMRUN_SYNC_WRITER")
	character = new /mob()
	sync = new("http://127.0.0.1:8392", token, writer)
	sync.start()
	spawn(5)
		var/list/result = sync.set_value("node:[writer]", list("online" = TRUE))
		world.log << "node=[writer] write=[result["ok"]]"
		result = sync.set_value("player:shared", list("name" = writer, "health" = 100), 0)
		world.log << "node=[writer] cas_ok=[result["ok"]] conflict=[result["error"]]"
		result = sync.add("counter:test", 1)
		world.log << "node=[writer] add=[result["ok"]]"
	spawn(30)
		world.log << "final counter=[sync.values["counter:test"]]"
		world.log << "final node_a=[sync.values["node:a"]["online"]] node_b=[sync.values["node:b"]["online"]]"
		world.log << "final player=[sync.values["player:shared"]["name"]] health=[sync.values["player:shared"]["health"]]"
		world.log << "world counter=[shared_counter] mob=[character.name] health=[character.sync_health]"
		sync.stop()
		del world
