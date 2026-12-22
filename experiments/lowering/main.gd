extends Node

# Drives the Ember scripts and compares each result with what the Ember rules promise.
const IDLE := 0
const CHASE := 1

var failed := 0


func expect(what: String, got: Variant, wanted: Variant) -> void:
	var ok: bool = str(got) == str(wanted)
	failed += 0 if ok else 1
	print("%s  %s: %s%s" % ["ok  " if ok else "FAIL", what, got, "" if ok else ", wanted " + str(wanted)])


func ms(work: Callable) -> float:
	var best := INF
	for i in 5:
		var start := Time.get_ticks_usec()
		work.call()
		best = minf(best, (Time.get_ticks_usec() - start) / 1000.0)
	return best


func _ready() -> void:
	lambdas()
	set_blocks()
	await states()
	print("failed: ", failed)
	get_tree().quit()


func lambdas() -> void:
	var l := Lambdas.new()
	expect("a lambda changes the function's variable", l.counts_inside(), 2)
	expect("a lambda sees later changes", l.sees_outside(), 5)
	expect("each turn of a loop has its own variable", l.own_per_turn(), [1, 11, 21])
	var a := l.counter()
	var b := l.counter()
	a.call()
	expect("two calls do not share", [a.call(), b.call()], [2, 1])
	var before := Performance.get_monitor(Performance.OBJECT_COUNT)
	for i in 100:
		l.leaks()
	print("      objects left behind by 100 self-calling lambdas: ", Performance.get_monitor(Performance.OBJECT_COUNT) - before)
	before = Performance.get_monitor(Performance.OBJECT_COUNT)
	for i in 100:
		l.no_leak()
	expect("the same lambda, turned into a function, leaves nothing", Performance.get_monitor(Performance.OBJECT_COUNT) - before, 0.0)
	print("      1M additions: plain %.0f ms, shared %.0f ms" % [ms(l.plain_speed), ms(l.shared_speed)])


func set_blocks() -> void:
	var unit: Unit = load("res://unit.tscn").instantiate()
	expect("before ready the value is stored, the block has not run", [unit.health, unit.log], [250, ""])
	add_child(unit)
	expect("blocks run with $ working, then ready()", unit.log, "tint, set 100, ready, ")
	expect("the block's own change stays", [unit.health, unit.bar.text], [100, "100"])
	unit.health = 40
	expect("after ready the block runs at once", [unit.bar.text, unit.log.ends_with("set 40, ")], ["40", true])
	var early: Unit = load("res://unit.tscn").instantiate()
	early.health = 1
	early.health = 2
	add_child(early)
	expect("set twice before ready runs once", early.log, "tint, set 2, ready, ")


func pause(seconds: float) -> void:
	await get_tree().create_timer(seconds).timeout


func states() -> void:
	var guard := Guard.new()
	add_child(guard)
	guard.__go(CHASE)
	await pause(0.2)
	guard.noise.emit()
	expect("staying: everything runs", [guard.log, guard.steps >= 3], ["after time signal ", true])

	guard.log = ""
	guard.__go(IDLE)
	guard.__go(CHASE)
	expect("state variables reset on enter", guard.steps, 0)
	await pause(0.05)
	guard.__go(IDLE)
	var steps := guard.steps
	await pause(0.15)
	guard.noise.emit()
	expect("left: after, every, await time and await signal are all cancelled", [guard.log, guard.steps - steps], ["", 0])

	guard.__go(CHASE)
	await pause(0.05)
	guard.__go(IDLE)
	guard.__go(CHASE)
	await pause(0.07)
	expect("left and entered again: the old visit's waits do not fire", guard.log, "")
	await pause(0.1)
	guard.noise.emit()
	expect("and the new visit's do", guard.log, "after time signal ")

	guard.log = ""
	guard.__go(IDLE)
	guard.forever()
	guard.__go(IDLE)
	await pause(0.15)
	expect("started outside a state: a state change does not cancel it", guard.log, "node-after node-time ")

	guard.log = ""
	guard.forever()
	guard.process_mode = Node.PROCESS_MODE_DISABLED
	await pause(0.15)
	expect("a paused node's waits stand still", guard.log, "")
	guard.process_mode = Node.PROCESS_MODE_INHERIT
	await pause(0.15)
	expect("and go on afterwards", guard.log, "node-after node-time ")

	var before := Performance.get_monitor(Performance.OBJECT_COUNT)
	for how in ["free", "queue_free", "free_in_after"]:
		var other := Guard.new()
		add_child(other)
		other.__go(CHASE)
		other.forever()
		other.call(how)
	await pause(0.2)
	expect("freed nodes leave nothing behind", Performance.get_monitor(Performance.OBJECT_COUNT) - before, 0.0)


	# Someone outside the state waits for one of its functions, and the state is left: that function ends too.
	guard.__go(CHASE)
	var outside: Array[String] = []
	var follow := func(name: String, work: Callable) -> void:
		await work.call()
		outside.append(name)
	follow.call("time", guard.__Chase_wait_time)
	follow.call("signal", guard.__Chase_wait_signal)
	guard.__go(IDLE)
	await pause(0.15)
	guard.noise.emit()
	await pause(0.05)
	expect("a function waiting for one that ended also ends", outside, [])

	var other := Guard.new()
	guard.log = ""
	guard.wait_for(other)
	other.free()
	await pause(0.05)
	expect("what it awaits was destroyed: the function does not go on", guard.log, "")
	follow = Callable()
	before = Performance.get_monitor(Performance.OBJECT_COUNT)
	other = Guard.new()
	guard.wait_for(other)
	other.free()
	await pause(0.05)
	expect("and is really gone from memory", Performance.get_monitor(Performance.OBJECT_COUNT) - before, 0.0)

	var nesting := Guard.new()
	add_child(nesting)
	before = Performance.get_monitor(Performance.OBJECT_COUNT)
	for i in 10:
		nesting.__go(CHASE)
		nesting.nested()
		nesting.__go(IDLE)
	await pause(0.05)
	nesting.noise.emit()
	await pause(0.05)
	print("      objects 10 left states with a function waiting for a function leave behind: ", Performance.get_monitor(Performance.OBJECT_COUNT) - before)
	nesting.free()
	await pause(0.05)
	print("      ... after the node is freed: ", Performance.get_monitor(Performance.OBJECT_COUNT) - before)

	guard.forever()
	remove_child(guard)
	await pause(0.15)
	expect("out of the scene for a while: it waits", guard.log, "")
	add_child(guard)
	await pause(0.15)
	expect("and carries on when it is back", guard.log, "node-after node-time ")

	guard.log = ""
	Engine.time_scale = 0.2
	guard.forever()
	await get_tree().create_timer(0.2, true, false, true).timeout
	expect("slow motion slows it down", guard.log, "")
	Engine.time_scale = 1.0
	await pause(0.15)
	expect("and it still finishes", guard.log, "node-after node-time ")
