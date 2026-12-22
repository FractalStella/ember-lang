class_name Coin extends Area3D

@export var value = 1

func _ready():
    body_entered.connect(_on_body_entered)

func _process(delta):
    rotate_y(2.0 * delta)

func _on_body_entered(body):
    if body is Player:
        collect(body)

func collect(player):
    player.add_coins(value)
    # shrink then disappear
    var tween = create_tween()
    tween.tween_property(self, "scale", Vector3.ZERO, 0.2)
    await tween.finished
    queue_free()
