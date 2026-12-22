extends Node


func _ready() -> void:
	var zombie: Zombie = $Zombie
	zombie.bitten.connect(func(damage: int) -> void: print("EMBER bitten for ", damage))
	print("EMBER bite returns ", zombie.bite(), ", web: ", OS.has_feature("web"), ", debug build: ", OS.is_debug_build())
	print("EMBER source in the game: ", FileAccess.file_exists("res://enemies/zombie.ember"))
	print("EMBER GDScript class that extends Ember: ", ZombieKing.new().bite())
	var mod := OS.get_executable_path().get_base_dir().path_join("mod.pck")
	if FileAccess.file_exists(mod):
		ProjectSettings.load_resource_pack(mod)
		print("EMBER from a mod: ", load("res://mods/frost.ember").new().bite())
	# In a debug build this is an error. In a release build Godot does not check: the game itself crashes.
	if OS.is_debug_build() or "--crash" in OS.get_cmdline_user_args():
		zombie.crash()
	print("EMBER done")
	get_tree().quit()
