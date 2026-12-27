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

**Status:** the spec was approved on 2026-12-22. The compiler checks whole projects and its games run in Godot, on Linux and on the web. It answers everything a code editor asks. Forge doesn't use it yet: that is next.

## The compiler

```sh
cargo run -- check <game folder>   # finds mistakes in every script
cargo run -- build <game folder>   # the same, then compiles the scripts
cargo run -- editor                # answers a code editor, over the language server protocol
cargo test                         # every error and warning in the spec, half-written code, what the editor gets
tests/games.sh                     # plays the test games in Godot, exported and in a browser, and steps through one
tests/speed.sh linux                 # times the same scripts in Ember and in GDScript, in an exported game
```

It has no dependencies. A game needs an engine and export templates built with [engine/ember.patch](engine/ember.patch).

| Folder | What it does |
|---|---|
| `src/parser` | reads a script, also a half-written one |
| `src/project` | reads the scenes, settings, GDScript and C# around it |
| `src/check` | knows every type, finds the mistakes |
| `src/emit` | writes what Godot runs, into the game's `.godot/ember` |
| `src/editor` | colours, suggestions, tooltips, rename, quick fixes, formatting, and what a paused game looks like |
| `runtime` | the part of `after`, `state`, `tween`... that runs in the game |
| `data` | what Godot has, made by `tools/godot_api.py` |

What comes from Godot is under [its own license](data/GODOT_LICENSE.txt).

On top of the usual questions, an editor can ask:

| Question | Answer |
|---|---|
| `ember/help` with a `word` | the page of the spec about it, for places like `ember:tween` |
| `ember/hover` with a `textDocument` and a `position` | what to show there: `blocks` of `code`, `text`, `error`, `warning` or `hint`, in `parts` with a `text` and a `colour` (the same names as in the code) |
| `ember/lines` with a `textDocument` | the `lines` that can have a breakpoint, and the `callbacks` that Godot calls |
| `ember/breakpoint` with a `textDocument` and a `line` | the line where that breakpoint goes |
| `ember/calls` with the debugger's `calls` (`path`, `line`, `function`) | the name of each, `null` for those nobody wrote |
| `ember/variables` with a `call` and its `variables` (`name`, `value`) | groups of variables with their names and types |

Lines count from 0, but in `calls` from 1, as Godot's debugger does.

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
