# What every compiled Ember script leans on while the game runs. Written in GDScript: the compiler puts it next to the
# scripts it makes. Ember code never sees these names.
extends RefCounted


# What `await` waits for.
class Wait:
	@warning_ignore("unused_signal") # the code that is made emits it
	signal done


# One `after`, `every` or `await 1s` that is still to come.
class Job:
	var left: float
	var every: float
	var repeats := false
	var work: Callable
	var wait: Wait
	var in_state: bool
	var line: StringName
	var needs: Array # the objects its code uses
	var busy := false


# The answer of cast_ray().
class RayHit2D:
	var collider: Node2D
	var position: Vector2
	var normal: Vector2
	var shape: int
	var rid: RID


class RayHit3D:
	var collider: Node3D
	var position: Vector3
	var normal: Vector3
	var shape: int
	var face_index: int
	var rid: RID


# The time and the states of one object: one for each script instance that needs it.
class Clock:
	var visit: int = 0 # goes up each time a state is left, so a waiting function knows it's too late
	var leaving := false
	var _node: Node
	var _object: WeakRef
	var _jobs: Array[Job] = []
	var _ready_in: Dictionary[StringName, float] = {}
	var _connections: Array[Array] = []
	var _ticking := false

	# The running tweens by object and value, so a newer one on the same value can take over.
	static var _tweens: Dictionary[int, Dictionary] = {}
	static var _tidy_at := 32 # when there are this many, those of destroyed objects are thrown away


	# Awaiting this ends a function for good, and with it every function that waits for it: the object that owns the
	# signal goes away at the end of the frame, and Godot then frees the paused functions.
	static func never() -> Signal:
		var wait := Wait.new()
		_keep.call_deferred(wait)
		return wait.done


	static func _keep(_wait: Wait) -> void:
		pass


	func _init(owner: Object) -> void:
		_node = owner as Node
		if _node == null:
			_object = weakref(owner)


	func after(time: float, in_state: bool, needs: Array, work: Callable) -> void:
		var job := _add(time, in_state)
		job.work = work
		job.needs = needs


	# `line` says which `every` this is: reaching the same one again starts its count over.
	func every(line: StringName, time: float, in_state: bool, needs: Array, work: Callable) -> void:
		for i in range(_jobs.size() - 1, -1, -1):
			if _jobs[i].line == line:
				_jobs.remove_at(i)
		var job := _add(time, in_state)
		job.every = time
		job.repeats = true
		job.line = line
		job.work = work
		job.needs = needs


	func seconds(length: float, in_state: bool) -> Signal:
		var job := _add(length, in_state)
		job.wait = Wait.new()
		return job.wait.done


	# Whether a function with a cooldown may run now. When it may, the cooldown starts.
	func cooled(line: StringName, time: float) -> bool:
		if _ready_in.get(line, 0.0) > 0.0:
			return false
		_ready_in[line] = time
		_start()
		return true


	# `when` in a state: stops listening once the state is left.
	func listen(to: Signal, work: Callable) -> void:
		to.connect(work)
		_connections.append([to, work])


	# Forgets everything the state started.
	func leave() -> void:
		visit += 1
		_jobs = _jobs.filter(func(job: Job) -> bool: return not job.in_state)
		for pair in _connections:
			var from: Signal = pair[0]
			if is_instance_valid(from.get_object()) and from.is_connected(pair[1]):
				from.disconnect(pair[1])
		_connections.clear()


	func tween(object: Object, path: NodePath, to: Variant, length: float, transition: int, easing: int) -> Signal:
		var wait := Wait.new()
		if not is_instance_valid(object):
			return never()
		if _tweens.size() >= _tidy_at:
			for id: int in _tweens.keys():
				if not is_instance_id_valid(id):
					_tweens.erase(id)
			_tidy_at = maxi(32, _tweens.size() * 2)
		var key := object.get_instance_id()
		var name := String(path)
		var running: Dictionary = _tweens.get_or_add(key, {})
		for other: String in running.keys():
			# A tween on `position` and one on `position:y` would fight too.
			if other == name or other.begins_with(name + ":") or name.begins_with(other + ":"):
				(running[other] as Tween).kill()
				running.erase(other)
		var made := (Engine.get_main_loop() as SceneTree).create_tween()
		if _node:
			made.bind_node(_node)
		made.tween_property(object, path, to, length).set_trans(transition).set_ease(easing)
		running[name] = made
		# By its id: a tween that holds itself is never freed.
		var id := made.get_instance_id()
		made.finished.connect(func() -> void:
			var last: Tween = _tweens.get(key, {}).get(name)
			if last and last.get_instance_id() == id:
				_tweens[key].erase(name)
				if _tweens[key].is_empty():
					_tweens.erase(key)
			if is_instance_id_valid(key):
				wait.done.emit()
		)
		return wait.done


	func _add(length: float, in_state: bool) -> Job:
		var job := Job.new()
		job.left = length
		job.in_state = in_state
		_jobs.append(job)
		_start()
		return job


	func _start() -> void:
		if not _ticking:
			_ticking = true
			(Engine.get_main_loop() as SceneTree).process_frame.connect(_tick)


	func _stop_if_idle() -> void:
		if _jobs.is_empty() and _ready_in.is_empty():
			_ticking = false
			(Engine.get_main_loop() as SceneTree).process_frame.disconnect(_tick)


	func _tick() -> void:
		var tree := Engine.get_main_loop() as SceneTree
		if _node:
			if not _node.is_inside_tree() or not _node.can_process():
				return
		elif tree.paused:
			return
		var delta := tree.root.get_process_delta_time()
		for line: StringName in _ready_in.keys():
			_ready_in[line] -= delta
			if _ready_in[line] <= 0.0:
				_ready_in.erase(line)
		var keep := self # a job may free the node, and with it this object
		for job: Job in _due(delta):
			if job not in keep._jobs: # an earlier one left the state
				continue
			if job.repeats:
				job.left = maxf(job.left + job.every, 0.0)
			else:
				keep._jobs.erase(job)
			if job.wait:
				job.wait.done.emit()
			elif _has_all(job.needs):
				keep._run(job)
			else:
				keep._jobs.erase(job)
			if keep._is_gone():
				return
		_stop_if_idle()


	# Those whose time is over, the earliest first: in a slow frame several end at once, and one that leaves the state
	# must not come before one that should have run earlier.
	func _due(delta: float) -> Array[Job]:
		var due: Array[Job] = []
		for job in _jobs:
			if job.busy:
				continue
			job.left -= delta
			if job.left > 0.0:
				continue
			var place := due.size()
			while place > 0 and due[place - 1].left > job.left:
				place -= 1
			due.insert(place, job)
		return due


	func _run(job: Job) -> void:
		job.busy = true
		var stop: Variant = await job.work.call()
		job.busy = false
		if job.repeats and stop == true:
			_jobs.erase(job)


	func _is_gone() -> bool:
		return not is_instance_valid(_node) if _object == null else _object.get_ref() == null


	static func _has_all(needs: Array) -> bool:
		for object: Variant in needs:
			if not is_instance_valid(object):
				return false
		return true


# Puts a node on the list that find() reads. Called once by every class that somebody looks for.
static func listed(node: Node, list: StringName) -> bool:
	node.add_to_group(list)
	return true


static func find(from: Node, list: StringName) -> Node:
	var tree := _tree(from)
	if tree == null:
		return null
	var first := tree.get_first_node_in_group(list)
	if first == null or not first.is_queued_for_deletion():
		return first
	for node in tree.get_nodes_in_group(list):
		if not node.is_queued_for_deletion():
			return node
	return null


static func find_all(from: Node, list: StringName) -> Array:
	var tree := _tree(from)
	if tree == null:
		return []
	return tree.get_nodes_in_group(list).filter(func(node: Node) -> bool: return not node.is_queued_for_deletion())


# The same for Godot's and GDScript's classes, which keep no list: looks at every node.
static func search(from: Node, type: Variant, found: Array, only_first: bool) -> Array:
	var tree := _tree(from)
	if tree:
		_search(tree.root, type, found, only_first)
	return found


static func search_first(from: Node, type: Variant) -> Node:
	var found := search(from, type, [], true)
	return null if found.is_empty() else found[0]


static func _search(node: Node, type: Variant, found: Array, only_first: bool) -> void:
	if node.is_queued_for_deletion():
		return
	if is_instance_of(node, type):
		found.append(node)
	for child in node.get_children():
		if only_first and not found.is_empty():
			return
		_search(child, type, found, only_first)


static func _tree(from: Node) -> SceneTree:
	return from.get_tree() if from.is_inside_tree() else null


static func cast_ray_3d(from: Node, start: Vector3, end: Vector3, ignore: Variant, mask: int, areas: bool) -> RayHit3D:
	var question := PhysicsRayQueryParameters3D.create(start, end, mask, _bodies(ignore))
	question.collide_with_areas = areas
	var answer := from.get_viewport().find_world_3d().direct_space_state.intersect_ray(question)
	if answer.is_empty():
		return null
	var hit := RayHit3D.new()
	for key: String in ["collider", "position", "normal", "shape", "face_index", "rid"]:
		hit.set(key, answer[key])
	return hit


static func cast_ray_2d(from: Node, start: Vector2, end: Vector2, ignore: Variant, mask: int, areas: bool) -> RayHit2D:
	var question := PhysicsRayQueryParameters2D.create(start, end, mask, _bodies(ignore))
	question.collide_with_areas = areas
	var answer := from.get_viewport().find_world_2d().direct_space_state.intersect_ray(question)
	if answer.is_empty():
		return null
	var hit := RayHit2D.new()
	for key: String in ["collider", "position", "normal", "shape", "rid"]:
		hit.set(key, answer[key])
	return hit


static func _bodies(ignore: Variant) -> Array[RID]:
	var out: Array[RID] = []
	for body: Variant in ignore if ignore is Array else [ignore]:
		if body is CollisionObject2D or body is CollisionObject3D:
			out.append(body.get_rid())
	return out


# `await 1s` in a static function, which belongs to no object.
static func seconds(time: float) -> Signal:
	return (Engine.get_main_loop() as SceneTree).create_timer(time, false).timeout


# `==` with a value that could be anything: Godot stops the game for a text and a number.
static func same(a: Variant, b: Variant) -> bool:
	var kinds := [typeof(a), typeof(b)]
	if kinds[0] == kinds[1] or TYPE_NIL in kinds:
		return a == b
	for alike: Array in [[TYPE_INT, TYPE_FLOAT], [TYPE_STRING, TYPE_STRING_NAME]]:
		if kinds[0] in alike and kinds[1] in alike:
			return a == b
	return false


# Says what went wrong in an exported game, where Godot doesn't look.
static func stopped(message: String) -> void:
	push_error(message)


static func whole(value: Variant) -> Variant:
	# JSON has only numbers with a fraction, so 100.0 counts as 100.
	if value is float and value == floorf(value) and absf(value) < 9.0e15:
		return int(value)
	return value if value is int else null


static func whole_key(value: Variant) -> Variant:
	return value.to_int() if value is String and value.is_valid_int() else whole(value)


## A list as one of the type of [param made]: itself when it is one already, else a new one. Null when a part doesn't fit.
static func as_list(from: Variant, made: Array, fitting: Callable) -> Variant:
	if typeof(from) >= TYPE_PACKED_BYTE_ARRAY:
		from = Array(from)
	if not from is Array or from.is_same_typed(made):
		return from if from is Array else null
	for part: Variant in from:
		var fit: Variant = fitting.call(part)
		if fit == null and (part != null or not _takes_null(made.get_typed_builtin())):
			return null
		made.append(fit)
	return made


static func _takes_null(kind: int) -> bool:
	return kind == TYPE_NIL or kind == TYPE_OBJECT


static func as_dictionary(from: Variant, made: Dictionary, fitting_key: Callable, fitting: Callable) -> Variant:
	if not from is Dictionary or from.is_same_typed(made):
		return from if from is Dictionary else null
	for key: Variant in from:
		var fit_key: Variant = fitting_key.call(key)
		var fit: Variant = fitting.call(from[key])
		if fit_key == null or fit == null and (from[key] != null or not _takes_null(made.get_typed_value_builtin())):
			return null
		made[fit_key] = fit
	return made


static func text(value: Variant, format: String) -> String:
	var parts := format.split(".")
	var shown := str(value)
	if parts.size() > 1:
		shown = String.num(float(value), parts[1].length()).pad_decimals(parts[1].length())
	elif value is float:
		shown = str(roundi(value))
	return shown.pad_zeros(parts[0].length())


# LINQ. Each gives a new list and leaves the old one alone.


# A copy without what was destroyed. Mostly nothing was, and looking first is much faster than a filter.
static func living(list: Array) -> Array:
	return list.duplicate() if all_living(list) else list.filter(is_living)


static func all_living(list: Array) -> bool:
	if list.is_typed():
		return list.get_typed_builtin() != TYPE_OBJECT or list.all(is_instance_valid)
	return list.all(is_living)


static func is_living(item: Variant) -> bool:
	return typeof(item) != TYPE_OBJECT or is_instance_valid(item)


static func where(list: Array, test: Callable) -> Array:
	return living(list).filter(test)


static func select(list: Array, value: Callable) -> Array:
	return living(list).map(value)


static func order_by(list: Array, key: Callable, largest_first: bool) -> Array:
	# With its place as the second key, because Godot's sort mixes up equal ones.
	var pairs: Array = []
	for item: Variant in living(list):
		pairs.append([key.call(item), pairs.size(), item])
	pairs.sort_custom(func(a: Array, b: Array) -> bool:
		if a[0] == b[0]:
			return a[1] < b[1]
		return a[0] > b[0] if largest_first else a[0] < b[0]
	)
	return pairs.map(func(pair: Array) -> Variant: return pair[2])


static func first_or_null(list: Array, test: Callable) -> Variant:
	for item: Variant in living(list):
		if test.is_null() or test.call(item):
			return item
	return null


static func any(list: Array, test: Callable) -> bool:
	return first_place(list, test) >= 0


static func first_place(list: Array, test: Callable) -> int:
	var items := living(list)
	for i in items.size():
		if test.is_null() or test.call(items[i]):
			return i
	return -1


static func all(list: Array, test: Callable) -> bool:
	return living(list).all(test)


static func count(list: Array, test: Callable) -> int:
	return living(list).size() if test.is_null() else where(list, test).size()


static func sum(list: Array, number: Callable, zero: Variant) -> Variant:
	var total: Variant = zero
	for item: Variant in living(list):
		total += item if number.is_null() else number.call(item)
	return total


static func best_by(list: Array, key: Callable, largest: bool) -> Variant:
	var sorted := order_by(list, key, largest)
	return null if sorted.is_empty() else sorted[0]


static func take(list: Array, amount: int) -> Array:
	return living(list).slice(0, maxi(amount, 0))


static func skip(list: Array, amount: int) -> Array:
	return living(list).slice(maxi(amount, 0))


static func distinct(list: Array) -> Array:
	var seen: Dictionary = {}
	for item: Variant in living(list):
		seen[item] = true
	return seen.keys()


# Fills `groups`, whose keys and lists already have the right types.
static func group_by(list: Array, key: Callable, groups: Dictionary, empty: Array) -> Dictionary:
	for item: Variant in living(list):
		groups.get_or_add(key.call(item), empty.duplicate()).append(item)
	return groups


static func to_dictionary(list: Array, key: Callable, out: Dictionary) -> Dictionary:
	for item: Variant in living(list):
		out[key.call(item)] = item
	return out


static func of_type(list: Array, type: Variant) -> Array:
	return living(list).filter(func(item: Variant) -> bool: return is_instance_of(item, type))


static func with_function(list: Array, function: StringName) -> Array:
	return living(list).filter(func(item: Variant) -> bool: return item is Object and item.has_method(function))
