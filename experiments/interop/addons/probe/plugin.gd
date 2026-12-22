@tool
extends EditorPlugin

# Runs in `godot --headless --editor`, where scripts are not running: the case of a scene open in Forge.
func _enter_tree() -> void:
	if "--probe" not in OS.get_cmdline_user_args():
		return
	await get_tree().create_timer(2.0).timeout
	var unit: Node = load("res://boss.tscn").instantiate(PackedScene.GEN_EDIT_STATE_MAIN)
	print("PROBE scripts in the editor are placeholders: ", not unit.get_script().is_tool())
	for property in unit.get_property_list():
		if property.name in ["health", "tint", "log"]:
			print("PROBE inspector: ", property.name, " = ", unit.get(property.name), ", default ", unit.property_get_revert(property.name), ", usage ", property.usage)
	unit.set("health", 77)
	var packed := PackedScene.new()
	packed.pack(unit)
	ResourceSaver.save(packed, "res://saved.tscn")
	print("PROBE saved: ", " | ".join(Array(FileAccess.get_file_as_string("res://saved.tscn").split("\n")).filter(func(l: String) -> bool: return "health" in l or "tint" in l or "Script" in l)))
	print("PROBE classes: ", ProjectSettings.get_global_class_list().map(func(c: Dictionary) -> String: return c["class"] + " " + c.path.get_extension()))
	get_tree().quit()
