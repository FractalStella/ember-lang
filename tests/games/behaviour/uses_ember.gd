extends Node
func run() -> void:
	var guard: Guard = Guard.new()
	Tester.same("gd type", guard is Guard, true)
	Tester.same("gd state", guard.state == Guard.Dead, false)
	Tester.same("gd small class", Classes.Item.new("Pear").describe(), "Pear for 10")
	guard.free()
	Tester.same("gd enum", Basics.Kind.Weapon, 7)
	var boss := GdBoss.new()
	Tester.same("gd built on ember", boss.mood(), "calm and gd")
	boss.free()
	Score.add(1)
	Tester.same("gd autoload", Score.points, 6)
