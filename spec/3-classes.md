# 3. Classes

## Fields

```cs
class Car : VehicleBody3D

const float MAX_FUEL = 100.0;          // fixed before the game runs
readonly Wheel[] wheels = [];          // the list can change, but not be swapped for another
static int cars_made = 0;              // one for the whole game
float fuel = MAX_FUEL;                 // everyone can read and change it
private float heat = 0.0;              // only Car
protected int gear = 1;                // Car and classes built on it
```

- Everything is public unless you write `private` or `protected`.
- `readonly` can be filled where it is written, or in the constructor.
- GDScript has no `private`, so a GDScript file can still reach those. Other Ember files can't.

## `get` and `set`

For code that must run when a value is read or changed:

```cs
int health = 100 {
    set {
        health = value;
        bar.value = value;
    }
}

bool is_full {
    get => fuel >= MAX_FUEL;
}
```

- `value` is the new value. Writing `health` inside its own `set` doesn't call `set` again.
- Values from the inspector arrive before `$` nodes exist. Ember waits and runs `set` just before `ready()`, so `bar` is always there.

## Making objects

```cs
class Item {
    string name;
    int price = 10;

    Item(string name) {
        this.name = name;
    }
}

class Sword : Item {
    Sword() : base("Sword") {
        price = 50;
    }
}
```

```cs
Item apple = new Item("Apple") { price = 2 };
Button button = new Button { text = "Play", disabled = true };
Vector3 up = Vector3(0, 1, 0);        // Godot's values need no new
```

- Anything you leave out keeps its usual starting value.
- Node scripts can have a constructor. If it needs values, a scene can't use that class, and Ember says so.
- Nodes normally use `ready()` instead.

## Building on another class

```cs
class Boss : Enemy

override void take_damage(int amount) {
    base.take_damage(amount / 2);
    roar();
}
```

- `override` is required when your parent class already has that function, and an error when it doesn't.
- Overriding `ready()` without calling `base.ready()` gives a warning, because the parent's version is skipped.
- `$` fields, `when`, `after` and `every` of the parent still work, even if you forget.

```cs
abstract class Weapon : Node3D {
    abstract void attack();
}

class Bow : Weapon {
    override void attack() => shoot_arrow();
}
```

You can't create a `Weapon`, only a `Bow`. If `Bow` forgets `attack()`, it's an error.

## Interfaces

```cs
interface IDamageable {
    void take_damage(int amount);
}

class Crate : RigidBody3D, IDamageable {
    void take_damage(int amount) => queue_free();
}
```

```cs
if (body is IDamageable) body.take_damage(10);
```

- An interface lists functions. A class can have several.
- GDScript doesn't have them: it can call `take_damage()`, but can't ask `is IDamageable`.

## Godot's own functions

```cs
void ready() => reset();
void process() => update_hint();              // delta left out, because it isn't used
void physics_process(float delta) => move(delta);
void unhandled_input(InputEvent event) => look(event);
```

- No underscore and no special word. The editor shows a small icon beside them.
- Parameters you don't need can be left out, starting from the last one.
- A few would clash with a normal Godot function of the same name. Only those keep the underscore, and auto-fill writes the right one:

```cs
Vector2 _get_minimum_size() => Vector2(100, 20);     // yours, Godot calls it
Vector2 size = button.get_minimum_size();            // Godot's, you call it
```

- Some share a name with a signal. `void ready()` is the function, `enemy.ready` is the signal.
- `void phisics_process()` gives a warning: it's close to `physics_process`, and would never run.

## Signals

```cs
signal died();
signal hit(int amount, Node3D by);

void take_damage(int amount, Node3D by) {
    hit.emit(amount, by);
    if (health == 0) died.emit();
}
```

React with `when` for nodes that are already in the scene ([page 5](5-game-words.md#when)). For things you create while playing:

```cs
Enemy enemy = enemy_scene.instantiate();
enemy.died.connect(add_point);
enemy.died.connect(add_point, CONNECT_ONE_SHOT);
enemy.died.disconnect(add_point);
enemy.hit.connect(show_hit.bind(enemy));
```

Values that don't fit the signal are an error, both when you send and when you connect. A connected function may leave out the last parameters. **[S5]**

## Tags

| Tag | Does |
|---|---|
| `[Export]` | shows the field in the inspector ([page 6](6-scenes-and-files.md)) |
| `[Group("Icons")]` | heading in the inspector for the fields below it |
| `[OnReady]` | works the value out just before `ready()` |
| `[Tool]` | the class also runs inside the editor |
| `[Icon("res://icons/coin.svg")]` | icon for the class |
| `[Rpc("any_peer", "call_local")]` | the function can be called over the network, with Godot's options |

`[Tool]` and `[Icon]` go on the line above `class`.
