"""Turns a test folder into a Godot project that runs its .ember files.

For every x.ember there is a hand-written x.low (see gdc.py). Godot gets no .gd file: `x.ember.remap` sends it to the
compiled tokens, the same mechanism Godot's own exports use for .gdc files.

With patched=True (or --patched) the engine is expected to have engine/ember.patch and Forge's own patches: no .remap files,
and the project file is game.kgame.
"""
import pathlib
import re
import shutil
import sys

import gdc

OUT = pathlib.Path(__file__).parent.parent / "out"


def class_entry(path, text):
    name = re.search(r"(?:^|\|\s*)class_name (\w+)", text, re.M)
    base = re.search(r"(?:^|\|\s*)extends (\w+)", text, re.M)
    return name and (name[1], base[1] if base else "RefCounted", path)


def build(source, patched=False, out=None):
    source = pathlib.Path(source).resolve()
    out = pathlib.Path(out or OUT / (source.name + ("-patched" if patched else "")))
    shutil.rmtree(out, ignore_errors=True)
    shutil.copytree(source, out)
    compiled = out / ".godot" / "ember"
    compiled.mkdir(parents=True)
    classes = []
    for low in out.rglob("*.low"):
        ember = low.with_suffix(".ember")
        res = "res://" + ember.relative_to(out).as_posix()
        text = low.read_text()
        target = compiled / (ember.relative_to(out).as_posix() + ".gdc")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(gdc.compile_tokens(text))
        if not patched:
            ember.with_name(ember.name + ".remap").write_text(f'[remap]\n\npath="res://.godot/ember/{target.relative_to(compiled).as_posix()}"\n')
        classes.append(class_entry(res, text))
        low.unlink()
    for script in out.rglob("*.gd"):
        classes.append(class_entry("res://" + script.relative_to(out).as_posix(), script.read_text()))
    for script in source.glob("*.cs"):
        classes.append((script.stem, re.search(r"class \w+ : (\w+)", script.read_text())[1], "res://" + script.name))
    rows = ", ".join(
        f'{{"base": &"{b}", "class": &"{n}", "icon": "", "is_abstract": false, "is_tool": false, '
        f'"language": &"{"C#" if p.endswith(".cs") else "GDScript"}", "path": "{p}"}}'
        for n, b, p in filter(None, classes)
    )
    (out / ".godot" / "global_script_class_cache.cfg").write_text(f"list=[{rows}]\n")
    if patched:
        (out / "project.godot").rename(out / "game.kgame")
    return out


if __name__ == "__main__":
    print(build(sys.argv[1], "--patched" in sys.argv))
