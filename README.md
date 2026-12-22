# Ember

A scripting language for games made in Forge. As light as GDScript in a short script, as clear as C# in a long one, and it finds mistakes before you press play.

```cs
class Coin : Area3D

[Export] int value = 1;

void process(float delta) => rotate_y(2.0 * delta);

when body_entered(body) {
    if (body is Player) collect(body);
}

void collect(Player player) {
    player.add_coins(value);
    // shrink then disappear
    await tween scale to Vector3.ZERO in 0.2s;
    queue_free();
}
```

**Status:** the spec was approved on 2026-12-22. There is no compiler yet.

## The spec

| Page | About |
|---|---|
| [0. How the gaps were filled](spec/0-choices.md) | the main choices, each with a snippet |
| [1. Basics](spec/1-basics.md) | files, names, types, text, operators |
| [2. Functions, choices, loops](spec/2-code.md) | also `await`, small functions and LINQ |
| [3. Classes](spec/3-classes.md) | fields, constructors, interfaces, Godot's functions, signals |
| [4. Null and type checks](spec/4-null-and-types.md) | `?`, `late`, `else return`, destroyed nodes, `Variant` |
| [5. Game words](spec/5-game-words.md) | `state`, `after`, `every`, `when`, `tween`, `cooldown`, `stays`, `check`, `find` |
| [6. Scenes and files](spec/6-scenes-and-files.md) | `$`, the inspector, loading, autoloads |
| [7. Errors and warnings](spec/7-errors.md) | the full list |
| [8. GDScript, C#, exports and mods](spec/8-godot-and-exports.md) | and how Ember runs |
| [9. The editor](spec/9-editor.md) | colours, auto-fill, tooltips, rename, quick fixes, breakpoints |
| [10. Not in version one](spec/10-later.md) | later, and left out on purpose |
| [11. Grammar](spec/11-grammar.md) | for whoever builds the compiler |

The [samples](samples) folder has the coin and the zombie, in Ember and GDScript. The [experiments](experiments) folder has the tests that showed Godot can run Ember this way.
