class_name Zombie extends CharacterBody3D

signal died

enum State { IDLE, CHASE, DEAD }

@export var speed = 2.0
@export var attack_range = 1.5
@export var damage = 10

@onready var agent = $Agent
@onready var anim = $Anim

var state = State.IDLE
var health = 50
var can_attack = true

func _ready():
    $Sight.body_entered.connect(_on_sight_entered)
    $Sight.body_exited.connect(_on_sight_exited)
    $GroanTimer.timeout.connect($Groan.play)
    change_state(State.IDLE)

func _on_sight_entered(body):
    if body is Player and health > 0:
        change_state(State.CHASE)

func _on_sight_exited(body):
    if body is Player and health > 0:
        change_state(State.IDLE)

func change_state(new_state):
    state = new_state
    $GroanTimer.stop()
    match state:
        State.IDLE:
            anim.play("idle")
            $GroanTimer.start(5.0)
        State.CHASE:
            anim.play("run")
        State.DEAD:
            die()

func _physics_process(delta):
    if state != State.CHASE:
        return
    var player = get_tree().get_first_node_in_group("player")
    if player == null:
        return
    if global_position.distance_to(player.global_position) < attack_range:
        attack(player)
        return
    agent.target_position = player.global_position
    var next = agent.get_next_path_position()
    velocity = global_position.direction_to(next) * speed
    move_and_slide()

func attack(player):
    if not can_attack:
        return
    can_attack = false
    get_tree().create_timer(1.0).timeout.connect(func(): can_attack = true)
    anim.play("attack")
    # the hit lands a moment into the animation
    get_tree().create_timer(0.3).timeout.connect(player.take_damage.bind(damage))

func take_damage(amount):
    assert(amount > 0)
    if health == 0:
        return
    health = max(health - amount, 0)
    if health == 0:
        change_state(State.DEAD)

func die():
    died.emit()
    anim.play("die")
    await get_tree().create_timer(2.0).timeout
    # sink into the ground
    var tween = create_tween()
    tween.tween_property(self, "position:y", position.y - 2.0, 1.0)
    await tween.finished
    queue_free()
