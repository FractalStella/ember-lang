class_name EnemyGDScript
extends Node2D

var health: int = 100
var speed: float = 2.5


func hit(amount: int) -> int:
	health -= amount
	return health
