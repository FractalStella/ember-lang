extends Node

const WeaponScript = preload("res://weapon.ember")

var failed := 0


func expect(what: String, got: Variant, wanted: Variant) -> void:
	var ok: bool = str(got) == str(wanted)
	failed += 0 if ok else 1
	print("%s  %s: %s%s" % ["ok  " if ok else "FAIL", what, got, "" if ok else ", wanted " + str(wanted)])


func _ready() -> void:
	var weapon := Weapon.new()
	var heard: Array[int] = []
	weapon.swung.connect(func(damage: int) -> void: heard.append(damage))
	expect("Ember extends GDScript", weapon.damage(), 10)
	expect("GDScript hears an Ember signal", heard, [10])
	expect("GDScript extends Ember", Axe.new().damage(), 20)
	expect("Ember extends GDScript extends Ember extends GDScript", GreatAxe.new().damage(), 120)
	expect("extends by path", (load("res://by_path.gd").new() as Weapon).damage(), 10)
	expect("constant, enum, inner class, static", [Weapon.MAX, Weapon.Kind.Bow, Weapon.Edge.new().sharpness, ScoreKeeper.doubled(4)], [12, 1, 4, 8])
	expect("typed enum field", weapon.kind == Weapon.Kind.Bow, true)
	expect("is", [weapon is Item, weapon is Axe, WeaponScript.new() is Weapon], [true, false, true])
	expect("classes that point at each other", Holder.new().weapon, null)
	expect("Ember autoload, by name from both", Score.points, 4)
	var boss: Boss = load("res://boss.tscn").instantiate()
	add_child(boss)
	expect("GDScript child without super() still gets its set blocks", boss.log, "tint, set 100, boss ready, ")
	print("failed: ", failed)
	get_tree().quit()
