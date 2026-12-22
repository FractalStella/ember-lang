"""Turns Godot's own description of its classes into the short list the compiler reads.

    godot --headless --dump-extension-api
    python3 tools/godot_api.py extension_api.json > data/godot.txt

Run it again after every Godot update. The format is explained in src/godot/load.rs.
"""

import json
import sys


def kind(text):
    """Godot's type names, shortened: `typedarray::24/17:Font` is `[Font]`, a list of choices is their shared parent."""
    if not text:
        return "void"
    if "*" in text:
        return "?ptr"
    if text.startswith("typedarray::"):
        return "[" + kind(text[12:].split(":")[-1]) + "]"
    if text.startswith("typeddictionary::"):
        key, value = text[17:].split(";")
        return "{" + kind(key.split(":")[-1]) + ";" + kind(value.split(":")[-1]) + "}"
    if text.startswith(("enum::", "bitfield::")):
        return ("#" if text[0] == "e" else "%") + text.split("::")[1]
    if "," in text:
        return shared_parent([t for t in text.split(",") if not t.startswith("-")])
    return text


def shared_parent(names):
    def line(name):
        out = []
        while name:
            out.append(name)
            name = PARENTS.get(name)
        return out

    first, *rest = [line(n) for n in names]
    return next(n for n in first if all(n in other for other in rest))


def parameters(function):
    out = []
    for a in function.get("arguments", []):
        text = f"{a['name']}:{kind(a['type'])}"
        if "default_value" in a:
            # Written without the characters that split a line.
            text += "=" + a["default_value"].translate(str.maketrans("(), ", "<>~`"))
        out.append(text)
    if function.get("is_vararg"):
        out.append("...")
    return ",".join(out)


def functions(items, mark):
    for f in items:
        flags = "".join(c for c, on in (("s", f.get("is_static")), ("v", f.get("is_virtual")), ("c", f.get("is_const"))) if on)
        gives = f.get("return_type") or f.get("return_value", {}).get("type")
        print(f"{mark} {f['name']}({parameters(f)}) {kind(gives)} {flags}".rstrip())


def enums(items):
    for e in items:
        values = ",".join(f"{v['name']}={v['value']}" for v in e["values"])
        print(f"{'b' if e.get('is_bitfield') else 'e'} {e['name']} {values}")


API = json.load(open(sys.argv[1]))
PARENTS = {c["name"]: c.get("inherits") for c in API["classes"]}
version = API["header"]
print(f"godot {version['version_major']}.{version['version_minor']}")

print("@ global")
enums(API["global_enums"])
for c in API["global_constants"]:
    print(f"k {c['name']} int")
# Part of GDScript itself, so the list doesn't have them.
for name in ["PI", "TAU", "INF", "NAN"]:
    print(f"k {name} float")
functions(API["utility_functions"], "f")
for s in API["singletons"]:
    print(f"o {s['name']} {s['type']}")

for t in API["builtin_classes"]:
    if t["name"] == "Nil":
        continue
    print(f"@ value {t['name']} {t.get('indexing_return_type', '-')}")
    enums(t.get("enums", []))
    for m in t.get("members", []):
        print(f"p {m['name']} {kind(m['type'])}")
    for c in t.get("constants", []):
        print(f"k {c['name']} {kind(c['type'])}")
    for c in t["constructors"]:
        print(f"n ({parameters(c)})")
    for o in t["operators"]:
        print(f"x {o['name']} {o.get('right_type', '-')} {o['return_type']}")
    functions(t.get("methods", []), "f")

for c in API["classes"]:
    flags = "".join(k for k, on in (("n", c["is_instantiable"]), ("r", c["is_refcounted"]), ("e", c["api_type"] == "editor")) if on)
    print(f"@ class {c['name']} {c.get('inherits', '-')} {flags}".rstrip())
    enums(c.get("enums", []))
    for k in c.get("constants", []):
        print(f"k {k['name']} int")
    for p in c.get("properties", []):
        if "/" not in p["name"]:
            print(f"p {p['name']} {kind(p['type'])}{'' if p.get('setter') else ' r'}")
    for s in c.get("signals", []):
        print(f"s {s['name']}({parameters(s)})")
    functions(c.get("methods", []), "f")
    if c["name"] == "Object":
        print("f free() void")
