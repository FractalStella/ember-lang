extends Node

# The same as in_ember.ember, line by line.

const SIZE: int = 1000

enum Kind { Sword, Bow, Shield }

var numbers: Array[int] = []
var grid: Array[Array] = []
var packed: PackedFloat32Array = PackedFloat32Array()
var text: String = ""
var prices: Dictionary[int, int] = {}
var enemies: Array[EnemyGDScript] = []
var items: Array[ItemGDScript] = []
var enemy: EnemyGDScript = EnemyGDScript.new()
var item: ItemGDScript = ItemGDScript.new()
var field: int = 0


func _ready() -> void:
	add_child(enemy)
	for i in SIZE:
		numbers.append(i * 7 % SIZE + 1)
		grid.append([i, i + 1] as Array[int])
		packed.append(i * 0.5)
		text += "abcdefg"[i % 7]
		prices[i] = i * 3
		var one := EnemyGDScript.new()
		one.position = Vector2(i, i * 2)
		add_child(one)
		enemies.append(one)
		items.append(ItemGDScript.new())


func list_read(count: int) -> int:
	var total: int = 0
	for i in count:
		total += numbers[i % SIZE]
	return total


func list_write(count: int) -> int:
	var list: Array[int] = numbers.duplicate()
	for i in count:
		list[i % SIZE] = i
	return list[5]


func list_fill(count: int) -> int:
	var list: Array[int] = numbers.duplicate()
	for round in count / SIZE:
		for i in SIZE:
			list[i] = i
	return list[5]


func list_change(count: int) -> int:
	var list: Array[int] = numbers.duplicate()
	for i in count:
		list[i % SIZE] += i
	return list[5]


func list_of_lists(count: int) -> int:
	var total: int = 0
	for i in count:
		total += grid[i % SIZE][1]
	return total


func packed_read(count: int) -> float:
	var total: float = 0.0
	for i in count:
		total += packed[i % SIZE]
	return total


func text_read(count: int) -> int:
	var total: int = 0
	for i in count:
		if text[i % SIZE] == "c":
			total += 1
	return total


func dictionary_read(count: int) -> int:
	var total: int = 0
	for i in count:
		total += prices[i % SIZE]
	return total


func dictionary_write(count: int) -> int:
	var found: Dictionary[int, int] = {}
	for i in count:
		found[i % SIZE] = i
	return found.size()


func object_call(count: int) -> int:
	enemy.health = 100
	var total: int = 0
	for i in count:
		total += enemy.hit(1)
	return total


func object_read(count: int) -> int:
	enemy.health = 100
	var total: int = 0
	for i in count:
		total += enemy.health
	return total


func object_write(count: int) -> int:
	for i in count:
		enemy.health = i
	return enemy.health


func object_change(count: int) -> int:
	enemy.health = 0
	for i in count:
		enemy.health += i
	return enemy.health


func object_in_list(count: int) -> int:
	var total: int = 0
	for i in count:
		var one: EnemyGDScript = enemies[i % SIZE]
		one.health = i
		total += one.hit(1)
	return total


func counted_call(count: int) -> int:
	var total: int = 0
	for i in count:
		total += item.cost(i)
	return total


func godot_call(count: int) -> int:
	var total: int = 0
	for i in count:
		total += enemy.get_child_count()
	return total


func godot_read(count: int) -> float:
	var total: float = 0.0
	for i in count:
		total += enemy.position.x
	return total


func whole_division(count: int) -> int:
	var total: int = 0
	var by: int = 7
	for i in count:
		total += i / by
	return total


func remainder(count: int) -> int:
	var total: int = 0
	var by: int = 7
	for i in count:
		total += i % by
	return total


func vector_division(count: int) -> Vector2i:
	var total: Vector2i = Vector2i.ZERO
	var by: int = 3
	for i in count:
		total += Vector2i(i, 90) / by
	return total


func own_field(count: int) -> int:
	field = 0
	for i in count:
		field += i
	return field


func one_more(number: int) -> int:
	return number + 1


func own_call(count: int) -> int:
	var total: int = 0
	for i in count:
		total = one_more(total)
	return total


func plain_numbers(count: int) -> float:
	var total: float = 0.0
	for i in count:
		total = total * 0.5 + i * 2.0 - 1.0
	return total


func plain_vectors(count: int) -> Vector2:
	var place: Vector2 = Vector2.ZERO
	var step: Vector2 = Vector2(0.1, 0.2)
	for i in count:
		place += step * 0.5
	return place


func while_loop(count: int) -> int:
	var i: int = 0
	while i < count:
		i += 1
	return i


func each_number(count: int) -> int:
	var total: int = 0
	for round in count / SIZE:
		for number in numbers:
			total += number
	return total


func each_node(count: int) -> int:
	var total: int = 0
	for round in count / SIZE:
		for one in enemies:
			total += one.health
	return total


func each_counted(count: int) -> int:
	var total: int = 0
	for round in count / SIZE:
		for one in items:
			total += one.price
	return total


func choices(count: int) -> int:
	var total: int = 0
	for i in count:
		if i > 500 and i < 9000 or i == 3:
			total += 1
		elif not (i > 20000):
			total += 2
		total += 1 if i > 100 else 2
	return total


func one_of_three(count: int) -> int:
	var total: int = 0
	var kind: Kind = Kind.Bow
	for i in count:
		match kind:
			Kind.Sword: total += 1
			Kind.Bow: total += 2
			Kind.Shield: total += 3
	return total


func small_function(count: int) -> int:
	var total: int = 0
	var twice: Callable = func(n: int) -> int: return n * 2
	for i in count:
		total += twice.call(i)
	return total


func filter(count: int) -> int:
	var total: int = 0
	for round in count / SIZE:
		total += numbers.filter(func(n: int) -> bool: return n > 500).size()
	return total


func filter_nodes(count: int) -> int:
	var total: int = 0
	for round in count / SIZE:
		total += enemies.filter(func(one: EnemyGDScript) -> bool: return one.health > 3).size()
	return total


func sort(count: int) -> int:
	var list: Array[int] = numbers.duplicate()
	list.sort_custom(func(a: int, b: int) -> bool: return a < b)
	return list[count % 7]


func all_of_them(count: int) -> float:
	var total: float = 0.0
	for i in count:
		var one: EnemyGDScript = enemies[i % SIZE]
		one.health = 100
		one.hit(numbers[i % SIZE])
		var share: int = one.health / (i % 5 + 1)
		total += share * one.speed
		if one.position.distance_to(enemy.position) < 100.0:
			total += prices[i % 10]
	return total
