class_name GdEnemy extends Node
signal hurt(amount: int)
var health := 100
var anything
func take_damage(amount: int) -> int:
	health -= amount
	hurt.emit(amount)
	return health
static func kinds() -> Array[String]:
	return ["big", "small"]
