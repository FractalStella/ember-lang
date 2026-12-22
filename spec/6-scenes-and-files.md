# 6. Scenes and files

## Nodes in the scene

```cs
Timer timer = $HUD/Timer;           // a child, by path
Door door = $../Door;               // one level up
Label label = $'My Label';          // a name with spaces
Button start = %StartButton;        // a unique name, anywhere in the scene
```

- Fields with `$` or `%` are filled just before `ready()`. There is no `@onready`.
- Ember reads every scene that uses the script. A missing node or a wrong type is an error before you play, and names the scene.
- `Node3D? door = $Door;` is for a node that only some scenes have.
- `$"..."` is always text, never a node.

A field that starts from the node's place in the scene, or from an `[Export]` field, says so:

```cs
[Export] int max_health = 100;

[OnReady] Vector3 start = global_position;
[OnReady] int health = max_health;
```

Without the tag you get a warning: the position isn't known yet, and `max_health` would still be 100 even if the inspector says 500.

## The inspector

```cs
[Export] float speed = 6.0;
[Export(0, 100)] int volume = 50;             // slider
[Export(0, 10, step: 0.5)] float size = 1.0;
[Export] PackedScene bullet_scene;            // must be filled
[Export] Node3D? target;                      // may stay empty

[Group("Sounds")]
[Export] AudioStream hit_sound;
```

- An empty field that isn't `?` is an error before play: `level_1.tscn: Player has no bullet_scene`.
- If a scene is only used inside others, it may leave the field empty as long as they fill it. If code creates it, you get a warning.
- Numbers, text, enums, Godot's values, nodes, resources, and lists or dictionaries of those can be exported.

More options, for less common needs: **[S12]**

```cs
[Export(file: "*.json")] string save_path = "";
[Export(folder: true)] string levels = "";
[Export(lines: true)] string story = "";            // a big text box
[Export(layers: "3d_physics")] int mask = 1;        // tick boxes
```

## Files

```cs
AudioStream hit = load("res://hit.wav");
const PackedScene BULLET = preload("res://bullet.tscn");
```

- If the file doesn't exist, it's an error before play.
- Ember looks at the file, so it knows this is a sound and not just "some resource". `duplicate()` keeps the type. **[S7]**
- With a path that is only known while playing, say what you expect: `AudioStream hit = load(path) as AudioStream else return;`.

## Creating scenes

```cs
Bullet bullet = bullet_scene.instantiate();
bullet.speed = 20.0;        // set before its ready() runs
add_child(bullet);
```

## Autoloads

```cs
print(GameState.score);
```

They work by name. An Ember class can have the same name as its autoload. The name then always means the one running object, so `GridManager.register(tile)` just works. **[S13]**
