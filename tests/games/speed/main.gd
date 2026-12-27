extends Node
# Times the same functions written in Ember and in GDScript, by turns, and keeps the fastest of each: whatever else the
# computer does only ever makes one slower. tests/speed.sh makes a table of the lines this prints.

const ROUNDS := 25
const COUNT := 40000

const CASES: Array[StringName] = [
	&"list_read", &"list_write", &"list_fill", &"list_change", &"list_of_lists", &"packed_read", &"text_read", &"dictionary_read",
	&"dictionary_write", &"object_call", &"object_read", &"object_write", &"object_change", &"object_in_list",
	&"counted_call", &"godot_call", &"godot_read", &"whole_division", &"remainder", &"vector_division", &"own_field",
	&"own_call", &"plain_numbers", &"plain_vectors", &"while_loop", &"each_number", &"each_node", &"each_counted",
	&"choices", &"one_of_three", &"small_function", &"filter", &"filter_nodes", &"sort", &"all_of_them",
]


func _ready() -> void:
	await get_tree().process_frame
	var wrong := 0
	for case in CASES:
		var best := [INF, INF]
		var answers := [null, null]
		for round in ROUNDS:
			for i in 2:
				# Not always the same one first.
				var which := (i + round) % 2
				var from: Node = [$GDScript, $Ember][which]
				var work := Callable(from, case)
				var start := Time.get_ticks_usec()
				answers[which] = work.call(COUNT)
				best[which] = minf(best[which], Time.get_ticks_usec() - start)
		if answers[0] != answers[1]:
			print("WRONG: %s gives %s in GDScript and %s in Ember" % [case, answers[0], answers[1]])
			wrong += 1
		print("speed: %s %.0f %.0f" % [case, best[0], best[1]])
	print("passed: %d, failed: %d" % [CASES.size() - wrong, wrong])
	get_tree().quit()
