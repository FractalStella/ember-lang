# 7. Errors and warnings

- **Errors stop you from pressing play.** Warnings don't.
- The whole project is checked, not only the open file: while you type, when you press play, and before an export.
- One line each, with the file and line:

```text
player.ember:176  error    Hold has no function "refesh_hint"
door.ember:12     warning  target may be gone by now
```

## Errors

| Code | Message |
|---|---|
| `hold.refesh_hint();` | Hold has no function "refesh_hint" |
| `int x = "hi";` | x is an int, this is a string |
| `int x = 5.7;` | x is an int, this is a float |
| `take_damage();` | take_damage needs amount |
| `if (health)` | a condition must be true or false, health is an int |
| `player.heal(10);` with `Player? player` | player can be null |
| `Player player;` | player has no value: give it one, or use late or Player? |
| `data.jump();` with `Variant data` | data could be anything: check its type first |
| `Enemy e = get_child(0);` | this may not be an Enemy |
| `Timer t = $Timr;` | level_1.tscn has no node "Timr" |
| `Timer t = $Sprite;` | $Sprite is a Sprite2D, not a Timer (level_1.tscn) |
| `load("res://hitt.wav")` | the file res://hitt.wav doesn't exist |
| an empty `[Export]` | level_1.tscn: Player has no bullet_scene |
| `button.pressed.connect(on_hit);` | on_hit needs amount, but pressed sends nothing |
| `died.emit(5);` | died sends nothing |
| `when $Door.opend => win();` | Door has no signal "opend" |
| `bool f() { }` | f must give a bool on every path |
| a `switch` without `Kind.Food` | switch doesn't cover Kind.Food |
| `wheels = [];` with `readonly` | wheels is readonly |
| `car.heat` with `private` | heat is private in Car |
| `void take_damage(int a)` in a child class | Enemy already has take_damage: write override |
| a class without a promised function | Crate must have take_damage, from IDamageable |
| `new Weapon()` with `abstract` | Weapon is abstract |
| two classes called `Item` | Item already exists in items/item.ember |
| `if (dead)` and the body on the next line | use { } or put it on the same line |
| `int total = await_score();` | await_score waits: write await |
| `shots = 0;` outside its state | shots only exists in Chase |
| `go Chaze;` | Guard has no state "Chaze" |
| `go Chase;` in a `bool` function | go can't leave a function that gives a value |
| `go` or `await` in `exit()` | exit can't use go |
| `after 5 explode();` | write 5s |
| `cooldown 1s;` further down | cooldown must be the first line |
| `cooldown 1s;` in a `bool` function | cooldown needs an else here |
| `tween` on a variable in a function | tween needs a field, left is only in this function |
| `check take_damage(5);` | check can't change anything |
| `stays 10 to 0` | the first limit is higher than the second |
| `assert(x > 0);` | use check |
| `void _ready()` | ready has no underscore in Ember |

## Warnings

Each has a short name.

| Name | When |
|---|---|
| `may_be_gone` | using a checked value after `await` |
| `just_destroyed` | using a node right after `queue_free()` |
| `whole_division` | `5 / 2` loses the half |
| `unused` | a variable, parameter, `private` field or function, `using` or signal nobody uses |
| `unreachable` | code after `return` or `go` |
| `never_filled` | a `late` field nothing ever fills |
| `ignored_error` | `image.save_png(path);` can fail and nobody looks |
| `ignored_value` | the result of a function that does nothing else |
| `near_callback` | `phisics_process` is close to `physics_process` |
| `no_base_call` | `override void ready()` without `base.ready()` |
| `needs_ready` | `Vector3 start = global_position;` or `int health = max_health;` without `[OnReady]` |
| `list_changed` | adding or removing while looping over the same list |
| `out_of_limits` | `fuel = 300.0;` with `stays 0.0 to 100.0` |
| `every_frame` | `await`, `after`, `every` or `tween` directly in `process()` |
| `slow_find` | `find(Camera3D)` in `process()` |
| `no_first_state` | states exist, but nothing ever does `go` |
| `endless_loop` | `while (true)` with no way out |
| `same_name` | a variable hides a field with the same name |
| `always_true` | a condition or `check` that can't change |
| `unsure_check` | Ember can't tell if a `check` changes something |
| `unclear_var` | `var` where the type isn't visible |
| `empty_when_created` | code creates a scene whose `[Export]` is empty |

To silence one, or to be stricter: **[S14]**

```cs
image.save_png(path);     // ignore: ignored_error
```

Project settings can turn a warning off, or make it an error.

## While playing

- **In Forge** the game pauses on the Ember line, with the variables and the calls that led there.
- **In an exported game** it's written to the log with the Ember file and line. That function stops, the game goes on.
- There is no `try`/`catch`, because Godot has nothing like it. A function that can fail gives a `?` or an `Error`.
- Messages use Ember's names and types. If Godot itself reports something, Ember translates what it can.

Only found while playing: reading past the end of a list, most uses of destroyed nodes, wrong values from GDScript without types, and code that is valid but does the wrong thing.
