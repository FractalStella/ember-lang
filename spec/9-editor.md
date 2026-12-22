# 9. The editor in Forge

All of this is in v1. The compiler answers the editor's questions itself, so the editor and the errors always agree. It works offline.

**[S17]** marks what I filled in myself.

## Colours

- Game words, other words, types, text, numbers with units, node paths and comments each have their own colour.
- Colours know the meaning: a field looks different from a variable, and a `static` or `const` too.
- A faint hint says when something public is only used in its own file, so it could be `private`.
- Unused code is faded. Godot's own functions (`ready`, `process`...) get an icon in the margin.

## Errors while you type

- Underlined at once in the open file. The one-line message only shows on hover, never beside the code.
- Names in a message have the same colour as in the code.
- One list for the whole project, also for files that aren't open. Files with errors get a mark in the file list.
- Pressing play with errors opens that list.
- Goal: under 0.2 seconds for the open file and under 1 second for a project of 500 scripts. **[S17]**

## Suggestions and auto-fill

| You type | You get |
|---|---|
| `player.` | what Player really has, each with its type |
| `$` or `%` | the nodes of the scenes that use this script |
| `when $Door.` | its signals, with the names in brackets filled in |
| `go ` | the states of this class |
| `Input.is_action_pressed("` | your input actions |
| `load("` | the files of the project |
| `is_in_group("` | the groups |
| `override ` | what you can override, written out in full |
| `phy` in a class | `void physics_process(float delta) { }` |
| `Inv` | the class, and its `using` line is added if needed |
| `switch (kind) {` | all the values of the enum |
| `new Item(` | the parameters, while you type them |

Null is handled too: on a `Player?`, `.` offers `?.`.

## Tooltips and Ctrl+Click

```text
where(e => test)
Keeps the ones that pass. Replaces Godot's filter.

late Player shooter
Filled by code later. Using it before then is an error.

57deg
0.9948 radians
```

- They have the same colours as the code.
- Your own things show their type and `///` text.
- Ctrl+Click goes to where it was written. For Godot's things it opens Godot's docs, and for LINQ the Godot function it replaces. Without one, it opens Ember's own help.

## Finding your way

- **Go to definition**, also from a scene to the script and back.
- **Find references** looks in Ember files, GDScript, and scenes: connected signals, inspector values, animations.
- **Rename** changes all of those at once, with a preview and a single undo. Places it can't be sure about, like text or GDScript without types, are listed for you to choose.
- **Outline** of the file: regions, states, functions.

## Quick fixes

| Problem | Fix |
|---|---|
| a class from another namespace | Add `using Game.Map;` |
| `refesh_hint` | Change to `refresh_hint` |
| `player can be null` | Wrap in `if (player != null)`, or use `?.` |
| `Player player;` | Add `late`, or make it `Player?` |
| `int health = data;` | Add `as int ?? 0` |
| missing enum values in a `switch` | Add them |
| missing functions of an interface or abstract class | Add them |
| a call to a function that doesn't exist | Create it |
| missing `override` or `base.ready()` | Add it |
| body on the next line without braces | Add `{ }` |
| `var` that isn't clear | Write the type |
| a field that starts from `global_position` or an `[Export]` field | Add `[OnReady]` |
| habits from GDScript and C#: `self`, `_ready`, `foreach`, `new Vector3()`, `1.5f`, `assert`, `String` | Change to the Ember way |

## Auto-format

- One command for the file or the selection. It never runs by itself, but you can turn on "format when saving".
- It fixes indentation (4 spaces), spaces around operators, and `} else {`. **[S17]**
- It never joins or splits your lines, and keeps your empty lines.

## Breakpoints and stepping

- Click the margin on any line that does something, also a one-line `=>`, a `when` or the inside of an `after`.
- Step over, into and out follow Ember lines only. A `tween` or `go` is one step.
- While paused you see the variables with their Ember types, the current state and its variables, and the calls that led here.
- A failed `check` pauses the same way. Continue carries on after it.
