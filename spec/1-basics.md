# 1. Basics

**[P1]**-style marks point to [the list of proposals](0-please-decide.md). Everything without a mark was agreed.

## A file

```cs
using Game.Map;
namespace Game.Actors

class Player : CharacterBody3D

[Export] float speed = 6.0;
int health = 100;

void ready() => print("hello");
```

- One file, one main class. The `class` and `namespace` lines have no `;` and no braces, so the file isn't indented.
- Files end in `.ember` and are saved as UTF-8.
- `using` lines come first, then `namespace`, then the class. The editor adds `using` only when the script needs it.
- `namespace` is optional.

Other classes, enums and interfaces can share the file. They have braces and sit **at the end**:

```cs
class Inventory : Node

Slot[] slots = [];

class Slot {
    Item? item;
    int count = 0;
}
```

- `Slot` is a normal class: other files can use it too. `private class Slot { }` keeps it to this file.
- Only the main class can be put on a node in a scene.
- A file may also hold only small types, all with braces, and no main class.
- Two classes in the project can't have the same name, not even in two namespaces. Godot has one shared list of names.

## Names

- Your classes: `PlayerCamera`. Functions and variables: `move_speed`. Constants: `MAX_SPEED`. Interfaces: `IDamageable`. These are habits, not rules.
- Godot's names stay as they are: `move_and_slide()`, `KEY_A`, `MOUSE_BUTTON_LEFT`, `OK`.
- The game words (`state`, `go`, `when`, `after`, `every`, `tween`, `cooldown`, `check`, `stays`) can still name a variable, because the next word shows which one you mean. They can't name a function. **[S1]**

```cs
Tween tween = create_tween();          // a variable called tween
tween.kill();                          // still the variable
tween door.position.y to 3.0 in 0.5s;  // the game word
```

## Comments

```cs
// one line

/* several
   lines */

/// Shown as the tooltip in the editor, and in the inspector for [Export] fields.
[Export] float speed = 6.0;

#region Movement
#endregion
```

## Types

| Type | Example | Starts as |
|---|---|---|
| `int` | `100`, `1_000_000`, `0xFF`, `0b1010` | `0` |
| `float` | `1.5`, `2.0`, `1e-3` | `0.0` |
| `bool` | `true`, `false` | `false` |
| `string` | `"hello"` | `""` |
| an enum | `Kind.Key` | the first value |
| Godot's values | `Vector3(0, 1, 0)`, `Color.RED` | their zero |
| a list | `[1, 2, 3]` | `[]` |
| a dictionary | `{ "a": 1 }` | `{}` |
| a class or node | `new Item()`, `$Timer` | nothing, so it needs a value, `late` or `?` ([page 4](4-null-and-types.md)) |

The type comes first and is always known:

```cs
int health = 100;
Enemy[] enemies = [];
int[][] grid = [[1, 2], [3, 4]];
Dictionary<string, int> prices = { "sword": 50, "bow": 80 };
```

- Fields without a value get the one from the table. Variables inside a function must get a value before you use them.
- `var` is for when the type is easy to see on the right. Otherwise you get a warning, and a quick fix writes the type:

```cs
var button = new Button();     // fine, it's a Button
var speed = get_speed();       // warning: write the type
```

- A whole number becomes a `float` by itself. The other way you say it:

```cs
float a = 5;
int b = int(5.7);     // 5
int c = 5.7;          // error
```

- Godot's `String` is written `string`. Names and paths (`StringName`, `NodePath`) take a normal `"text"`.

### Lists

```cs
Item[] bag = [sword, bow];
bag.append(potion);          // Godot's names: append, erase, has, size...
Item first = bag[0];
Item last = bag[-1];         // counts from the end
if (sword in bag) equip(sword);
```

Reading past the end stops the game on that line, as in Godot. `string[]` also accepts Godot's packed lists and converts them. `PackedFloat32Array` and friends still exist for big raw data.

### Dictionaries

```cs
int price = prices["sword"];           // stops the game if "sword" isn't there
int? maybe = prices.get("shield");     // null if it isn't there
int safe = prices.get("shield", 0);    // 0 if it isn't there

for (string name, int cost in prices) print($"{name}: {cost}");
for (string name in prices) print(name);
```

### Text

```cs
string plain = "Health";
string filled = $"Health: {health} of {max_health}";
string clock = $"{minutes:00}:{seconds:00}";     // 02:05
string brace = $"{{not a value}}";               // {not a value}
```

- Only double quotes. `\n`, `\t`, `\"`, `\\` and `\u00e9` work.
- `"text" + 5` is an error. Use `$"text {5}"`.
- Text over several lines goes in `"""`. **[S2]**

### Enums

```cs
enum Kind { Key, Food, Weapon }

Kind kind = Kind.Food;
int number = int(kind);          // 1
Kind again = Kind(1);            // Kind.Food
print($"{kind}");                // Food
for (Kind k in Kind.values()) print($"{k}");
```

- An enum always has a name.
- A number is not an enum: `Kind kind = 1;` is an error.
- An enum placed in text shows its **name**, not its number. **[S3]**
- Godot's flags combine with `|` and `&`: `CONNECT_DEFERRED | CONNECT_ONE_SHOT`.

### Units

```cs
await 0.5s;                         // seconds
const float LOOK_LIMIT = 57deg;     // degrees, stored as radians like Godot wants
```

They are ordinary `float` numbers. Only `s` and `deg` exist. A number written directly after a time word needs its unit, so `after 5 explode();` is an error and `after 5s explode();` is right. A variable is taken as seconds. **[S4]**

`print(health)` and Godot's other global functions (`randi()`, `lerpf()`, `clampf()`...) work as usual.

## Operators

| What | Written |
|---|---|
| Maths | `+ - * / %` |
| Change | `= += -= *= /= %=` and `++ --` (only alone on a line) |
| Compare | `== != < <= > >=` |
| Logic | `and or not`, or `&& \|\| !`. Both mean the same |
| Contains | `item in bag`, `item not in bag` |
| Type | `body is Player`, `body is not Player`, `body as Player` |
| Null | `label?.show()`, `name ?? "nobody"` |
| Choice | `alive ? "yes" : "no"` |
| Bits | `& \| ^ ~ << >>` |

```cs
int half = 5 / 2;              // 2, with a warning
int minutes = int(time / 60);  // no warning, you said it on purpose
float exact = 5 / 2.0;         // 2.5
```

- `not` and `!` cover everything up to the next `and`/`or`: `not name in list` and `!name in list` both mean "not in the list", as in GDScript. `name not in list` reads better.
- A condition must be true or false. `if (health)` is an error, `if (health > 0)` is right.
- One `? :` inside another needs brackets.

Strongest first: `x.y x() x[i]`, then `await`, `- ~`, `* / %`, `+ -`, `<< >>`, `&`, `^`, `|`, `is as in < > == !=`, `not !`, `and &&`, `or ||`, `??`, `? :`.
