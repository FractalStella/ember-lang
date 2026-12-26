# 4. Null and type checks

## Only `?` can be null

```cs
Player player = null;      // error
Player? player = null;     // fine, and Ember makes you check it
```

```cs
Player? player = find(Player);
player.heal(10);                          // error: player can be null

if (player != null) player.heal(10);      // fine
player?.heal(10);                         // fine: does nothing when null
Player other = player ?? backup_player;   // fine: uses the second when null
```

## Get it, or leave

```cs
Car car = find(Car) else return;
Node3D mirror = car.get_node_or_null("Mirror") as Node3D else return false;
Door door = find(Door) else return show_hint("No door");
```

After `else` comes one thing that leaves: `return`, `break`, `continue` or `go`. Below the line, `car` is never null.

## A field filled later: `late`

```cs
late Player shooter;                                  // filled by code, never null after that

void setup(Player player) => shooter = player;
```

| You write | When |
|---|---|
| `[Export] Player player;` | you pick it in the inspector |
| `Timer timer = $Timer;` | it is in the scene |
| `late Player shooter;` | code fills it |
| `Player? target;` | sometimes there is none |

- Using a `late` field too early stops the game and names the field.
- If nothing in the project ever fills it, you get a warning.

## Checks are remembered

```cs
if (body is Player) body.heal(10);               // body works as a Player in here

if (body is not Player) return;
body.heal(10);                                   // and down here

if (event is InputEventMouseMotion and can_turn(event)) turn(event.relative);
```

The same goes for `!= null` and for [`check`](5-game-words.md#check).

- It works on variables, parameters and fields, also `hold.held`. It doesn't work on a call such as `get_target()`: put that in a variable first.
- It lasts until you give the variable a new value. Calling other functions doesn't end it.
- `body is Player player`, which made a second variable, is gone. You never need it now: **[P10]**

```cs
Enemy enemy = get_target() as Enemy else return;     // when it comes from a call
```

After an `await` you get a warning, because the thing may be gone:

```cs
if (target != null) {
    target.hit();
    await 1s;
    target.hit();        // warning: target may be gone by now
}
```

## Destroyed nodes

```cs
enemy.queue_free();

// later
if (enemy == null) print("gone");       // true
if (enemy is Enemy) print("here");      // false, no error
Enemy? copy = enemy;                    // null
```

- Ember adds the "still alive?" test by itself for `==`, `is`, `as`, copying and returning.
- `if (enemy == null)` is allowed without a `?`, because any node can be destroyed.
- Calling a function on a destroyed node stops the game on that line. In simple cases Ember warns first:

```cs
enemy.queue_free();
enemy.hit();             // warning: enemy was just destroyed
```

## Values that could be anything

Save files, JSON and GDScript without types give a `Variant`. You choose what happens if it isn't what you expect:

```cs
Variant data = save["health"];

data + 5;                          // error: could be anything
int health = data;                 // error: might not be a number
int health = data as int ?? 100;   // fine: 100 if it isn't a number
if (data is int) health = data;    // fine
```

- JSON turns every number into `100.0`. `as int` accepts that when it's a whole number, so saved values don't silently become the fallback. **[S6]**
- `as string[]` and `as Dictionary<string, int>` look at every part, by the same rules. When all fit you get a list of that type: the same one if it had the type already, else a new one. JSON has only texts as keys, so `"3"` is a number there.
- `clamp`, `min`, `max`, `abs` and `lerp` give back the type you put in.

A list of anything is `Variant[]`. A plain `Dictionary`, without `<...>`, holds anything.

The same rule holds when Godot only promises "some node":

```cs
Enemy enemy = get_child(0);                          // error: could be any node
Enemy enemy = get_child(0) as Enemy else return;     // fine
```

Three things are checked against the type on the left instead, because Ember can usually look inside the scene or file: `$Path`, `scene.instantiate()` and `load("res://...")`. If it can't look, the check happens on that line while playing. **[S7]**

```cs
Bullet bullet = bullet_scene.instantiate();
```

## Godot functions that can give null

Ember has its own list, because Godot doesn't say. The rule: a function gets a `?` when "nothing there" is a normal answer.

| Gets `?` | Doesn't |
|---|---|
| `get_node_or_null()`, `get_collider()`, `get_first_node_in_group()`, `get_camera_3d()`, `get_camera_2d()`, `find_child()`, `pick_random()` | `get_tree()`, `get_viewport()`, `get_parent()`, `get_child()`, `create_tween()` |

The full list is a data file next to the compiler, so a wrong entry is a one-line fix.
