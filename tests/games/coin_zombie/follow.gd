# GDScript, next to the Ember scripts: the camera follows the player.
extends Camera3D

@export var target: Player
var offset: Vector3

func _ready() -> void:
	offset = position - target.position

func _process(delta: float) -> void:
	position = position.lerp(target.position + offset, 1.0 - exp(-6.0 * delta))
