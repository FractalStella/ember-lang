# Experiments

Throwaway tests of what Ember depends on, run on 2026-12-22 before any compiler exists. There is no Ember parser here:
each `x.ember` has a hand-written `x.low`, the GDScript a compiler would produce with the Ember line number in front of
every line. `tools/gdc.py` turns that into Godot's compiled script format.

Tested with Godot 4.8-stable (6b1d992) and with Forge's engine: the same version, Kiln's patches from `release` at
d70adfa, plus `engine/ember.patch`. All on Linux; the web export ran in Chromium. Run them again with `run.sh`.

## Results

| Question | Answer |
|---|---|
| Errors, stack traces, breakpoints, stepping on `.ember` lines | Works, also in stock Godot |
| Ordinary export without source, web export, mod pack | Works with the patch |
| Ember and GDScript use and extend each other by class name | Works with the patch |
| Ember and C# call each other | Works. Neither can extend the other, the same as GDScript and C# |
| Lambdas that share locals, late `set` blocks, cancelled `after` / `every` / `await` | Works |
| Editor support from a separate program | Works with Kiln's language server client as it is |
| Hot reload | Works with the patch, except the starting values of new fields |
| Mistakes in an exported game | Godot does not check them: Ember has to |

## How it fits together

    player.ember  ->  ember compiler  ->  .godot/ember/player.ember.gdc  ->  Godot's GDScript engine
                      (this repository)    tokens + Ember line numbers

- **Lines** (`lines/`): every token in a `.gdc` carries a line number, and Godot reports that number with the path of the
  resource. No line map is needed. A line may repeat, and lines need not match the generated code.
- **Engine patch** (`engine/ember.patch`, about 40 lines in 6 files of `modules/gdscript`): Godot decides by the `.gd` file
  ending whether a script can be extended by GDScript, and the export drops class names of files it does not know. The patch
  makes `.ember` count as a GDScript file whose tokens come from the compiler. The export templates need it too.
- **Placeholders**: with the patch, a scene open in the editor (scripts not running) shows and saves an Ember script's
  exported values.
- **Mods**: a packed Ember file extends a class of the game and is loaded by its path. A game does not learn a mod's class
  names.
- **C#** (`csharp/`): Ember can use a `[GlobalClass]` C# class as a type. C# reaches an Ember node with `Call`, `Get`, `Set`.
- **Editor** (`editor/`): `editor/client` compiles Kiln's own `services/csharp/server.rs` unchanged and talks to
  `ember editor`. Problems, quick fixes, suggestions, tooltips, rename and the rest arrive. Kiln would need one `Spec` entry in
  `src/lang/servers.rs`.

## Lowering that works

- **Shared locals** (`lowering/lambdas.low`): variables a lambda shares move into a small typed object. Only for functions
  that need it: a shared variable is about 3.5 to 4 times slower to use (1M additions: 12 ms plain, 48 ms shared).
- **Late `set` blocks** (`lowering/unit.low`): the setter stores the value until an `@onready` field, declared last, runs the
  blocks. This also works when a child class has its own `ready()` without calling the parent's.
- **States** (`lowering/guard.low`): `after`, `every` and timed `await` live in one small runtime object per script
  (`ember_time.gd`), so leaving a state drops them, and pause and slow motion count. `await` on a signal checks afterwards
  whether the state was left. An ended function never continues, and neither does a function waiting for it. Such a pair
  leaves two small objects behind until its node is freed.

## Limits to build around

1. **Exported games skip Godot's checks** (`faults/`). In a release build a call on `null` and an integer division by zero
   close the game (exit codes 139 and 136 on Linux), `list[7]` on a short list gives 0, setting a field of `null` does
   nothing, and a call on a freed node is luck. Typed GDScript does the same. The compiler has to add a check where it can't prove the value is fine: in ms for
   1M times, plain and checked: call 30, with `== null` 46, with `is_instance_valid` 60; division 14 and 22; list 15 and 30. In Forge and debug builds these are normal errors.
2. **Stack traces in release builds** need the project setting `debug/settings/gdscript/always_track_call_stacks`.
3. **A lambda that calls itself is never freed** if it shares its own variable. Turning it into a function avoids that.
4. **Generated names show up** in stack traces and the variables list (`__Chase_wait_time`, `<anonymous lambda>`, `__s`).
   Forge has to translate them.
5. **New fields after a hot reload** hold 0 or null instead of their written value until a restart.
6. **The token format belongs to Godot.** Its version number (101) must be checked at every Godot update. An exported game
   crashes when it loads a mod with another version, so it has to look at the version before loading.
7. **A missing compiled file** is an error in the export log, but Godot still finishes the export. Forge has to stop it.

## What Kiln needs later

- `engine/ember.patch` in the engine and in every export template.
- One `Spec` entry in `src/lang/servers.rs` that starts the Ember program.
- `services/csharp/server.rs` drops errors in files that are not open; the whole-project list needs them.
- `forge/project/class_cache.rs` writes the class list a game starts with, from `.gd` files only: add `.ember`.
- Compile before play, export and reload.

## Not tested

- Windows and Android. The patch has no platform code.
- `when`, `tween`, `cooldown`, `stays`, `find`, `go` in all its rules, and `after` and `every` directly in the class.
- The message in Forge when something a function awaits was destroyed. The function ends, but silently.
- Kiln's window itself: the editor test drives its client code without the interface.
- The web export was a release build, without debugging in the browser.
