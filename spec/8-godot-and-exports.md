# 8. GDScript, C#, exports and mods

> How Ember runs was tested on 2026-12-22, before building the compiler: [Runs like this](#runs-like-this).

## With GDScript

Ember classes and GDScript classes use each other by name:

```gdscript
# GDScript using Ember
var zombie: Zombie = $Zombie
zombie.take_damage(10)
zombie.died.connect(add_point)
if zombie.state == Zombie.Dead: print("done")
```

```cs
// Ember using GDScript
Inventory bag = $Inventory;      // class_name Inventory, written in GDScript
bag.add_item("sword");
```

- Each can be built on a class of the other: `class Boss : GdEnemy`, or `class_name Boss extends Zombie`.
- Types written in GDScript are trusted. Anything without a type arrives as `Variant` ([page 4](4-null-and-types.md#values-that-could-be-anything)).
- A GDScript file without `class_name` gets a name like this: `using Tank = "res://Tank.gd";`.
- Godot addons written in GDScript keep working.

What GDScript can't see or respect:

| In Ember | For GDScript |
|---|---|
| `private`, `protected` | can still be reached |
| `?` and `late` | it can put `null` anywhere. Ember notices when it uses the value |
| `stays` and `set` | work, also when GDScript changes the value |
| `int[][]` | a list of plain lists |
| interfaces | only the functions |
| `go` | not possible, call a function instead |

## With C#

C# needs Forge's C# engine, and can't be exported to the web. **[S15]**

```cs
CSharpShop shop = $Shop;         // a C# class marked [GlobalClass]
shop.OpenDoor(5);                // C# names stay as written
```

- Ember knows a C# class after the C# project was built once.
- Neither can be built on a class of the other. Godot doesn't allow it.
- C# reaches Ember the way it reaches GDScript: `zombie.Call("take_damage", 5);`.

## Exports

- Forge compiles Ember before the export. The game contains only the compiled scripts: no `.ember` files, no compiler, nothing extra to download.
- Windows, Linux and web must work in v1. Android may work, but isn't tested.
- An export stops if there are errors.
- `check` lines are gone. Line numbers stay, so a player's log still says `zombie.ember:31`. Forge turns on the Godot setting this needs (`always_track_call_stacks`).
- Speed is about the same as GDScript.

## Mods

- Mods are made in Forge and ship compiled. The game just loads them, and doesn't carry the compiler.
- A mod must be made with a Forge version that fits the game. Otherwise the game refuses it with a clear message, instead of breaking later. **[S16]**
- For v1, the modder needs the game's project to build against. A small kit with only the names is on the [later list](10-later.md).

## Runs like this

Tested in small [experiments](../experiments) with Godot 4.8 and with Forge's own engine:

| Part | How | Result |
|---|---|---|
| Running | Ember compiles to what Godot's GDScript engine runs, straight from the `.ember` file. Scenes point to the `.ember` file | Works, with a patch in Forge's engine and its export templates |
| Lines | Godot reports Ember's own file and line, also for breakpoints and stepping | Works. The same patch keeps stepping out of code that the compiler added |
| Setup before `ready()` | `$` fields, `when`, `after` and `every` start in the step GDScript uses for `@onready` | `$` fields and `set` blocks work, also when a child class forgets `base.ready()`. The other three use the same step but weren't tried yet |
| Waiting | A destroyed node, or a state that was left, ends its waiting functions and whoever waits for them | Works. When a function was waiting for another one, two small objects stay in memory each time, until the node is gone |
| Shared variables in `() =>` | Kept in a small shared box | Works. Shared variables are about 3.5 times slower, others aren't affected. A lambda that calls itself must become a function, or it is never freed |
| Hot reload | Saving while the game runs swaps the code and keeps the fields. Waiting functions are cancelled, `after` and `every` go on | Works. A field you just added starts at 0 or `null`, not at its written value, until the game restarts |
| Mistakes in an exported game | Godot leaves its own checks out there: a call on `null` or `5 / 0` closes the game, reading past the end of a list gives 0, and changing a field of `null` does nothing | Works. The patch keeps these checks for Ember scripts, inside the engine, to keep the rule on [page 7](7-errors.md#while-playing). GDScript stays as it is. `tests/speed.sh` compares the speed of the two |

Nobody should ever see generated GDScript: not in errors, the debugger or the project files.
