class_name GdEnemy extends Node
const Helper := preload("unnamed.gd")
signal hurt(amount: int)
var health := 100
var anything
var bag := {}
var helper: Helper = Helper.new()
func take_damage(amount: int) -> int:
	health -= amount
	hurt.emit(amount)
	return health
static func kinds() -> Array[String]:
	return ["big", "small"]
func pack(more) -> int:
	bag.merge({"weight": 5}, true)
	more.merge({"weight": 5}, true)
	more["list"].append("text")
	return bag.size() + more.size()
