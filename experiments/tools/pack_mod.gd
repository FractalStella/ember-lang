extends SceneTree

# Packs a built test folder's compiled Ember files, without their source: pack_mod.gd -- <folder> <out.pck>
func _init() -> void:
	var args := OS.get_cmdline_user_args()
	var pack := PCKPacker.new()
	pack.pck_start(args[1])
	for path in ["mods/frost.ember"]:
		var compiled: String = path.replace("/", "__") + ".gdc"
		pack.add_file("res://.godot/ember/" + compiled, args[0].path_join(".godot/ember").path_join(compiled))
		pack.add_file("res://" + path + ".remap", args[0].path_join(path + ".remap"))
	pack.flush()
	quit()
