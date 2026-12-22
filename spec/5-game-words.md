# 5. Game words

| Word | Its tooltip |
|---|---|
| `state` / `go` | A mode with its own functions and variables. `go` switches to it. |
| `after` | Delays this line. The code below runs straight away. |
| `await` | Pauses this function, then carries on. |
| `every` | Repeats this. |
| `when` | Runs this each time the signal is sent. |
| `tween` | Changes a value smoothly. |
| `cooldown` | Leaves the function if it was called too soon. |
| `stays` | Keeps the value between two limits, always. |
| `check` | Must be true. If not, Forge pauses here. Removed from the exported game. |
| `find` | Finds something in the scene by its type. |

`state`, `when`, `after`, `every`, `tween` and `find` need a class that is a node. The others work in any class.

## `state` and `go`

```cs
class Guard : CharacterBody3D

void ready() => go Patrol;

state Patrol {
    void process() {
        if (sees_player()) go Chase;
    }
}

state Chase {
    int shots = 0;

    void enter() => play("run");
    void exit() => play("stop");
    void process() => follow_player();

    after 5s go Patrol;
}
```

**Variables in a state** get their starting value again each time you enter it. Using `shots` outside `Chase` is an error.

**The order when you `go`:**

1. `exit()` of the old state, and its `after`, `every` and `when` stop.
2. The new state's variables get their starting values.
3. Its `after`, `every` and `when` start.
4. `enter()` of the new state.

**`go` also leaves the function, like `return`.** **[P1]**

```cs
void take_damage(int amount) {
    health -= amount;
    if (health == 0) go Dead;
    play("hurt");               // doesn't run when it went to Dead
}
```

- So `go` works only in functions that give nothing back. In a `bool` function, call a small `void` function that does the `go`.
- `exit()` can't use `go` or `await`.

**Going to the state you're already in does nothing.** `if (sees_player()) go Chase;` can run every frame without restarting the chase. **[P2]**

**The same function in several places.** **[P3]**

```cs
void interact() => print("nothing here");       // used when the state has no interact()
void process() => update_hint();                // always runs

state Driving {
    void interact() => leave_car();             // used while driving
    void process() => steer();                  // also runs while driving
}
```

- Your own functions: the state's version is used instead of the class's one.
- Godot's functions (`process`, `unhandled_input`...): both run, the class's first.
- If neither has it, a call does nothing. A function that gives a value must then exist in every state or in the class, or it's an error.
- `ready()` can't be in a state. Use `enter()`.

**Which state is it in?** **[P4]**

```cs
if (state == Chase) print("running");                 // inside Guard
if (guard.state == Guard.Chase) print("run!");        // from another script
```

Only the class itself can `go`. Others call a function on it. A class with states can't have its own variable called `state`.

**Before the first `go`** no state is active. If nothing in the class ever does a `go`, you get a warning.

**A class built on this one** can add states, and change single functions of an old one: **[S10]**

```cs
class BossGuard : Guard

override state Chase {
    void enter() {
        base.enter();
        roar();
    }
}
```

## `after` and `every`

```cs
after 5s explode();

after 0.5s {
    close();
    lock();
}

every 2s heal();
every spawn_time spawn_enemy();       // a variable, in seconds
every (spawn_time / 2) spawn_enemy(); // anything longer needs brackets
```

They go in functions, in a state, or directly in the class. In the class they start just before `ready()`.

- **What counts is where the line is written.** Inside a state, leaving the state cancels it. Outside, it keeps going until the node is gone.

```cs
state Chase {
    void process() => attack();
}

void attack() {
    cooldown 1s;
    after 0.3s hit_player();      // still happens after leaving Chase
}
```

- `after`: each time the line runs, it's a separate one. Three calls, three explosions.
- `every`: the first time is after 2 seconds, not at once. It runs at most once per frame. If the body pauses with `await`, the next round waits for it.
- **An `every` line never runs twice at once.** Reaching it again starts its count over. Calling `start_healing()` twice doesn't heal twice as fast. **[P6]**
- `break` stops an `every` for good. `return` only ends this round. **[P6]**

```cs
void countdown() {
    int left = 3;
    every 1s {
        print(left);
        left -= 1;
        if (left == 0) break;
    }
}
```

- A delayed line keeps the variables it uses. If one is a node that is destroyed meanwhile, the line is skipped, and an `every` stops. That's what Godot does with a connected signal too. **[P9]**

```cs
after 0.3s player.take_damage(damage);     // skipped if the player is gone by then
```

- `every`, `after`, `await` and `tween` directly in `process()` give a warning: they would start again every frame.

## When something is gone

**One rule: code after an `await` runs only if the wait really finished.** Otherwise the function ends there, quietly. **[P5]**

```cs
state Open {
    void enter() {
        await 2s;
        go Closed;
    }
}
```

| Meanwhile... | The function |
|---|---|
| its node is destroyed | ends |
| it is written in a state, and that state was left (even if you came back) | ends |
| it awaits a `tween`, and a newer tween took over that value | ends |
| what it awaits was destroyed (`await door.opened;`) | ends, and Forge's output says so |
| the node is only out of the scene for a while | waits until it's back |

A function that was waiting for a function that ended also ends.

## Time and pausing

All time words use the node's own clock. **[P8]**

- When the game is paused, they pause, unless the node is set to keep running.
- Slow motion (`Engine.time_scale`) slows them down too.

This is different from Godot's `create_timer()`, which keeps counting while the game is paused.

## `when`

```cs
when $StartButton.pressed => start_game();

when $Door.body_entered(body) {
    if (body is Player) open();
}

when body_entered(body) => print(body.name);        // this node's own signal
when GameState.score_changed(score) => show(score); // an autoload
```

- It goes directly in the class or in a state, not inside a function.
- In the class it works from just before `ready()`. In a state it only reacts while you're in that state.
- The names in brackets get their type from the signal. Leave out the ones you don't need.
- It accepts `$` and `%` nodes, this node's own signals, autoloads, and fields filled with `$`, `%` or `[Export]`. **[P11]**
- For things created while playing, use `.connect()`.

**If the node is missing** **[P11]**

```cs
when $Door.opened => win();       // error before play: level_2.tscn has no Door
when $Door?.opened => win();      // fine: only connects where there is a Door
```

If Ember can't know the scene, Forge pauses at the start of play and names the node. In an exported game it's logged and only that `when` is missing.

## `tween`

```cs
tween door.position.y to 3.0 in 0.5s;
tween modulate to Color.RED in 0.2s with bounce;
await tween scale to Vector3.ZERO in 0.2s;
```

- It moves from the current value to the new one. The code below runs straight away, unless you `await` it.
- Two in a row run together. With `await` they run one after the other.
- It works on fields and on parts of nodes: numbers, vectors, colours, rotations. Not on variables inside a function.
- `with` takes Godot's names: `linear` (normal), `sine`, `quad`, `cubic`, `quart`, `quint`, `expo`, `circ`, `back`, `elastic`, `bounce`, `spring`. They slow down at the end. Add `_in` or `_in_out` to change that: `with sine_in_out`. **[S8]**
- **A newer tween on the same value replaces the older one**, so a door that closes while opening doesn't shake. **[P7]**

```cs
void open() => tween position.y to 3.0 in 1s;
void close() => tween position.y to 0.0 in 1s;     // takes over from open()
```

- Leaving a state doesn't stop a tween. It only ends the function that awaits it.
- If the thing being moved is destroyed, the tween just stops.
- For loops, chains and curves, Godot's `create_tween()` is still there.

## `cooldown`

```cs
void shoot() {
    cooldown 0.3s;
    spawn_bullet();
}

void dash() {
    cooldown dash_time else return play("not_ready");
    start_dash();
}

bool try_shoot() {
    cooldown 0.3s else return false;
    spawn_bullet();
    return true;
}
```

- It is the first line of a function, at most one per function. Only `check` can come before it.
- Each object has its own. Two turrets don't share a cooldown.
- The first call always goes through. Calls that come too soon don't make it longer.
- In a function that gives a value, `else` is required.

## `stays`

```cs
float fuel = 100.0 stays 0.0 to 100.0;

fuel -= 500.0;      // 0
fuel += 20.0;       // 20
fuel = 300.0;       // 100, with a warning because it's always too much
```

- Only where a variable is created, and it holds forever. It works on `int` and `float`, in the class, in a state or inside a function.
- `set` code gets the value after it was limited.

A limit can be another field. If that one changes, the value follows: **[P12]**

```cs
[Export] int max_health = 100;
[OnReady] int health = max_health stays 0 to max_health;
```

(`[OnReady]` waits for the inspector's value, see [page 6](6-scenes-and-files.md#nodes-in-the-scene).)

With `[Export]` you also get a slider from 0 to 100, and wrong values saved in a scene are fixed when it loads: **[P12]**

```cs
[Export] float volume = 50.0 stays 0.0 to 100.0;
```

For a one-time calculation, `clampf` is still there.

## `check`

```cs
void add_wood(int amount) {
    check amount > 0;
    fuel += amount;
}
```

If it isn't true, Forge pauses on that line and shows the values:

```text
campfire.ember:12  check failed: amount > 0  (amount is -5)
```

- It's removed from every exported game. For things that can really happen, use `if`. **[S11]**
- It can't change anything. `check take_damage(5);` is an error. If Ember can't tell, it's a warning.
- After `check body is Player;`, `body` works as a Player. After `check car != null;`, `car` isn't null.
- It replaces Godot's `assert`, which gives an error with a quick fix. **[P10]**

## `find`

```cs
Car car = find(Car) else return;       // the first one, or leave
Car? maybe = find(Car);                // or null
Enemy[] enemies = find_all(Enemy);     // all of them
```

- It looks through the whole running scene, from top to bottom, and also finds classes built on that one. Nodes about to be destroyed don't count.
- Interfaces work too: `find_all(IDamageable)`.
- For your own classes it's quick, because Ember keeps a list. For Godot's, like `find(Camera3D)`, it must search every node, so you get a warning inside `process()`. **[S9]**

## `cast_ray`

A short way to ask "what is between here and there?" **[P13]**

```cs
RayHit3D hit = cast_ray(global_position, target.global_position, ignore: this) else return;
print(hit.collider);
print(hit.position);
```

- With `Vector2` it gives a `RayHit2D`.
- Options: `ignore:` a node or a list, `mask:` which layers, `areas: true` to also hit areas.
- It isn't called `raycast` because many scripts already have a `RayCast3D raycast` field.

`await next_frame();` and `await next_physics_frame();` wait one step.
