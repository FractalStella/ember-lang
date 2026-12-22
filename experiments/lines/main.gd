extends Node

# Plain GDScript that calls into an Ember node, one mistake after the other.
func _ready() -> void:
	var turret := $Turret
	print("damage from the scene: ", turret.damage)
	print("total: ", turret.add_up(3))
	turret.null_call()
	turret.divide(0)
	turret.in_lambda()
	turret.show_stack()
	await turret.after_await()
	get_tree().quit()
