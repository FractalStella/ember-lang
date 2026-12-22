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

**Status:** the spec was approved on 2026-12-22. The compiler checks whole projects and its games run in Godot, on Linux and on the web. The editor comes next.

## The compiler

```sh
cargo run -- check <game folder>   # finds mistakes in every script
cargo run -- build <game folder>   # the same, then compiles the scripts
cargo test                         # every error and warning in the spec, and half-written code
tests/games.sh                     # plays the test games in Godot, exported and in a browser
```

It has no dependencies. A game needs an engine and export templates built with [engine/ember.patch](engine/ember.patch).

| Folder | What it does |
|---|---|
| `src/parser` | reads a script, also a half-written one |
| `src/project` | reads the scenes, settings, GDScript and C# around it |
| `src/check` | knows every type, finds the mistakes |
| `src/emit` | writes what Godot runs, into the game's `.godot/ember` |
| `runtime` | the part of `after`, `state`, `tween`... that runs in the game |
| `data` | what Godot has, made by `tools/godot_api.py` |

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

The [experiments](experiments) folder has the tests that showed Godot can run Ember this way.
