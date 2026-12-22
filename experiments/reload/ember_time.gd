class_name EmberTime
extends RefCounted

# Runtime for `after`, `every` and `await 1s`: one per script instance, ticked by the tree.
# Follows the node's own pause rules, and `leave()` forgets everything the state started.

class Wait:
	signal done


class Job:
	var left: float
	var every: float
	var work: Callable
	var wait: Wait
	var in_state: bool


var owner: Node
var jobs: Array[Job] = []
var ticking := false


func _init(node: Node) -> void:
	owner = node


func after(seconds: float, in_state: bool, work: Callable) -> void:
	_add(seconds, 0.0, in_state).work = work


func every(seconds: float, in_state: bool, work: Callable) -> void:
	_add(seconds, seconds, in_state).work = work


func seconds(length: float, in_state: bool) -> Signal:
	var job := _add(length, 0.0, in_state)
	job.wait = Wait.new()
	return job.wait.done


# Awaiting this ends the function for good, and with it everyone who waits for that function: the object that owns the
# signal goes away at the end of the frame, and Godot then frees the paused functions.
static func never() -> Signal:
	var wait := Wait.new()
	_keep.call_deferred(wait)
	return wait.done


static func _keep(_wait: Wait) -> void:
	pass


func leave() -> void:
	jobs = jobs.filter(func(job: Job) -> bool: return not job.in_state)


func _add(length: float, again: float, in_state: bool) -> Job:
	var job := Job.new()
	job.left = length
	job.every = again
	job.in_state = in_state
	jobs.append(job)
	if not ticking:
		ticking = true
		(Engine.get_main_loop() as SceneTree).process_frame.connect(_tick)
	return job


func _tick() -> void:
	if not owner.is_inside_tree() or not owner.can_process():
		return
	var keep := self # a job may free the node, and with it this object
	var delta := owner.get_process_delta_time()
	for job in jobs.duplicate() as Array[Job]:
		if job not in keep.jobs: # an earlier job left the state
			continue
		job.left -= delta
		if job.left > 0.0:
			continue
		if job.every > 0.0:
			job.left += job.every
		else:
			keep.jobs.erase(job)
		if job.wait:
			job.wait.done.emit()
		else:
			job.work.call()
		if not is_instance_valid(keep.owner):
			return
