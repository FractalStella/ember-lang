# 0. Please decide

These are the places where the design had a gap and I picked an answer. **Everything else in the spec was already agreed.**

If you say nothing about a number, it stays as written here.

## The ones that matter

**P1. `go` leaves the function, like `return`.**

```cs
if (health == 0) go Dead;
play("hurt");               // doesn't run after go
```

Otherwise the rest of the function would run in a state you already left. The cost: `go` can't be used directly in a function that gives a value.

**P2. Going to the state you're already in does nothing.**

```cs
void process() {
    if (sees_player()) go Chase;     // every frame, but Chase starts only once
}
```

The other choice is to restart the state. That helps with "hit again while stunned", but breaks the line above.

**P3. The same function in the class and in a state.** Yours: the state's version replaces the class's. Godot's (`process`...): both run, the class's first.

```cs
void interact() => print("nothing here");
void process() => update_hint();

state Driving {
    void interact() => leave_car();     // instead of the one above
    void process() => steer();          // as well as the one above
}
```

**P4. Asking for the state.**

```cs
if (zombie.state == Zombie.Dead) add_point();
```

**P5. Code after `await` runs only if the wait really finished.** If the node is destroyed, the state was left, or a newer tween took over, the function quietly ends there.

```cs
state Open {
    void enter() {
        await 2s;
        go Closed;      // never happens if you left Open before
    }
}
```

**P6. An `every` line never runs twice at once, and `break` stops it.**

```cs
void start_healing() {
    every 1s {
        health += 1;
        if (health == 100) break;
    }
}
```

Calling it twice starts the count over, instead of healing twice as fast.

**P7. A newer tween on the same value replaces the older one.**

```cs
tween door.position.y to 3.0 in 1s;     // opening
tween door.position.y to 0.0 in 1s;     // a moment later: closes, no fighting
```

**P8. All time words stop while the game is paused, and follow slow motion.** Godot's `create_timer` keeps counting during a pause.

**P9. Destroyed nodes are skipped for you.**

```cs
for (Enemy enemy in enemies) enemy.alert();     // only the living ones
after 0.3s player.take_damage(5);               // nothing happens if player is gone
```

**P10. Two things go away**, because newer ideas replace them.

```cs
if (body is Player player) player.heal(10);     // old
if (body is Player) body.heal(10);              // now

assert(amount > 0);                             // old
check amount > 0;                               // now
```

The cost: when the value comes from a call, you put it in a variable first.

**P11. `when` on a missing node is an error before you play.** For a node that only some scenes have, add `?`.

```cs
when $Door?.opened => win();
```

**P12. `stays` can use another field as its limit, and gives `[Export]` its slider.**

```cs
int health = 100 stays 0 to max_health;             // lowering max_health lowers health
[Export] float volume = 50.0 stays 0.0 to 100.0;    // slider from 0 to 100
```

**P13. The ray helper is called `cast_ray`.**

```cs
RayHit3D hit = cast_ray(global_position, target_position, ignore: this) else return;
```

## Small ones

| # | What I picked | Page |
|---|---|---|
| S1 | Game words can still be names of variables, like `Tween tween`, but not of functions | [1](1-basics.md#names) |
| S2 | Text over several lines goes in `"""` | [1](1-basics.md#text) |
| S3 | An enum in text shows its name: `$"{kind}"` gives `Food` | [1](1-basics.md#enums) |
| S4 | A time written as a number needs its unit: `after 5s`, never `after 5` | [1](1-basics.md#units) |
| S5 | A function you `.connect()` may leave out the last parameters | [3](3-classes.md#signals) |
| S6 | `as int` accepts `100.0`, because JSON has only that kind of number | [4](4-null-and-types.md#values-that-could-be-anything) |
| S7 | `load("...")` knows the file's type, and `duplicate()` keeps it | [6](6-scenes-and-files.md#files) |
| S8 | Tweens use Godot's names after `with`: `bounce`, `sine_in_out` | [5](5-game-words.md#tween) |
| S9 | `find` also works for Godot's classes, but warns in `process()` because it's slow there | [5](5-game-words.md#find) |
| S10 | A child class can add states, or change one with `override state Chase` | [5](5-game-words.md#state-and-go) |
| S11 | `check` is removed from every exported game, also test exports | [5](5-game-words.md#check) |
| S12 | More inspector options: file, folder, big text, layers | [6](6-scenes-and-files.md#the-inspector) |
| S13 | A class can have the same name as its autoload | [6](6-scenes-and-files.md#autoloads) |
| S14 | `// ignore: name` silences one warning | [7](7-errors.md#warnings) |
| S15 | C# works by name, but only in Forge's C# engine and not on the web | [8](8-godot-and-exports.md#with-c) |
| S16 | A game refuses a mod made with a Forge version that doesn't fit | [8](8-godot-and-exports.md#mods) |
| S17 | Speed goals for errors, and the auto-format style | [9](9-editor.md) |
