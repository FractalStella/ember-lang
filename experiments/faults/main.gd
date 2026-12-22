extends Node


func _ready() -> void:
	var name := OS.get_cmdline_user_args()[0]
	print(name, " -> ", Faults.new().call(name))
	print("the game goes on")
	get_tree().quit()
