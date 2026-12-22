# GDScript: turns the model to where its body walks.
extends Node3D

@onready var body: CharacterBody3D = owner

func _process(delta: float) -> void:
	var walk := Vector2(body.velocity.x, body.velocity.z)
	if walk.length() > 0.2:
		rotation.y = lerp_angle(rotation.y, atan2(walk.x, walk.y), 1.0 - exp(-12.0 * delta))
