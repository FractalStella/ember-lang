# 2. Functions, choices, loops

## Functions

```cs
void take_damage(int amount, bool critical = false) {
    health -= critical ? amount * 2 : amount;
}

bool is_dead() => health <= 0;

void restart() => load_level(1);
```

```cs
take_damage(5);
take_damage(5, critical: true);     // name a parameter to make it clear
```

- `=>` is for one line: a value, or one action in a `void` function.
- A function that gives a value must give one on every path.
- Two functions can't share a name. Use default values instead.
- In a `void` function, `return` can do one last thing first:

```cs
void burn() {
    if (fuel <= 0) return show_hint("No fuel left");
    fuel -= 1;
}
```

## Braces

You can leave them out only when it all fits on the same line:

```cs
if (dead) return;

if (dead) {
    play("die");
    return;
}
```

```cs
if (dead)
    return;        // error: use { } or put it on the same line
```

## If

```cs
if (fuel > 0) {
    flame.show();
} else if (smoking) {
    smoke.show();
} else {
    flame.hide();
}
```

## Switch

```cs
switch (kind) {
    Kind.Key => open_door();
    Kind.Food, Kind.Potion => eat();
    Kind.Weapon => {
        equip();
        play("equip");
    }
}
```

- No `break` needed, and nothing falls through to the next one.
- With an enum it must cover every value, or have a `default =>`. With numbers or text, `default` is optional.
- `break` leaves only the `switch`, as in C#. It doesn't leave a loop around it.

A switch can also give a value. Then it uses commas and must cover everything:

```cs
string label = switch (kind) {
    Kind.Key => "Key",
    Kind.Food => "Food",
    default => "Other"
};
```

## Loops

```cs
for (Enemy enemy in enemies) enemy.alert(this);
for (int i in 10) print(i);              // 0 to 9
for (int i in range(5, 10)) print(i);    // 5 to 9
for (int i in range(10, 0, -2)) print(i);

while (fuel > 0) {
    fuel -= 1;
    if (raining) break;
    if (windy) continue;
}
```

- Adding to or removing from a list while looping over it gives a warning.
- Nodes that were destroyed are skipped, so `enemy` is always a living one. LINQ skips them too. `size()` still counts them. **[P9]**

```cs
for (Enemy enemy in get_children()) enemy.alert(this);               // error: not every child is an Enemy
for (Enemy enemy in get_children().of_type(Enemy)) enemy.alert(this);  // only the enemies
```

## Waiting: `await`

```cs
await 0.5s;                  // time
await door.opened;           // a signal
await fade_out();            // another function that waits
```

`await` pauses this function. The rest of the game keeps running. Any function can use it, with no `async` word.

```cs
void collect() {
    play("collect");         // starts, and the next line runs at once
    await fade_out();        // waits for it
    queue_free();
}
```

- Calling a waiting function without `await` starts it and carries on.
- If you need its value, `await` is required: `int score = await ask_server();`.
- What happens when the node, state or tween is gone meanwhile: [page 5](5-game-words.md#when-something-is-gone).
- Not allowed in `get`, `set`, constructors, `exit()` and inside LINQ functions.

## Small functions inside code

```cs
button.pressed.connect(() => hits++);
area.body_entered.connect(body => print(body.name));
timer.timeout.connect(() => {
    hits = 0;
    refresh();
});
items.sort_custom((a, b) => a.price < b.price);
```

- They share the variables around them, as in C#: `hits` really goes up.
- `_ => refresh()` ignores a value.
- After `=>`, a `{` always starts a block. To give back a dictionary, wrap it: `() => ({ "a": 1 })`.

A function as a value has a checked type, as in Unity:

```cs
Action on_done = () => print("done");
Action<int> on_score = points => print(points);
Func<Item, bool> is_cheap = item => item.price < 10;
```

`Action` gives nothing back. The last type in `Func` is what it gives back. Godot's `Callable` accepts any of them.

## LINQ

```cs
Enemy[] close = enemies
    .where(e => e.health > 0)
    .order_by(e => e.distance)
    .take(3);
```

| Ember | Gives | Godot's own |
|---|---|---|
| `where(e => test)` | the ones that pass | `filter` |
| `select(e => value)` | one value for each | `map` |
| `order_by(e => key)` | sorted, smallest first | `sort_custom` |
| `order_by_descending(e => key)` | sorted, largest first | `sort_custom` |
| `first()` or `first(e => test)` | the first one, stops the game if none | |
| `first_or_null()` or `first_or_null(e => test)` | the first one or `null` | |
| `any()` or `any(e => test)` | is there one? | `any` |
| `all(e => test)` | do all pass? | `all` |
| `count()` or `count(e => test)` | how many | `size` |
| `sum()` or `sum(e => number)` | the total | `reduce` |
| `min_by(e => key)`, `max_by(e => key)` | the item with the lowest or highest, or `null` | |
| `take(3)`, `skip(3)` | the first three, or all but those | `slice` |
| `distinct()` | without repeats | |
| `group_by(e => key)` | `Dictionary<key, list>` | |
| `to_dictionary(e => key)` | `Dictionary<key, item>` | |
| `of_type(Enemy)` | only that kind, already typed as `Enemy[]` | |

- They run right away and give a new list. The old one doesn't change.
- They are slower than a plain loop, because they call a small function for each item. Avoid them for thousands of items every frame.
- The tooltip says what each one replaces, and Ctrl+Click opens Godot's docs for that.
