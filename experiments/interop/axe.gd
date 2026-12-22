class_name Axe
extends Weapon

# GDScript extends an Ember class that extends a GDScript class.
func damage() -> int:
	return super() * 2
