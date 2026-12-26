#!/usr/bin/env python3
"""Makes a table of what tests/speed.sh printed.

  tests/speed_table.py now=<file>[,<file>...] [before=<file>...]

Of several files the fastest time counts. Each number is how long Ember takes next to GDScript: 1.00x is the same.
"""
import math
import sys


def read(files):
    best = {}
    for file in files.split(","):
        with open(file, encoding="utf-8", errors="replace") as lines:
            for line in lines:
                words = line.split()
                if len(words) != 4 or words[0] != "speed:":
                    continue
                times = [float(words[2]), float(words[3])]
                old = best.get(words[1], times)
                best[words[1]] = [min(a, b) for a, b in zip(old, times)]
    return best


runs = [(name, read(files)) for name, _, files in (a.partition("=") for a in sys.argv[1:])]
if not runs or not all(times for _, times in runs):
    sys.exit("no times in there: " + " ".join(sys.argv[1:]))
print("| Script | " + " | ".join(f"GDScript, {n} | Ember, {n} | Ember next to GDScript, {n}" for n, _ in runs) + " |")
print("|---|" + "---:|" * 3 * len(runs))
for case in runs[0][1]:
    cells = []
    for _, times in runs:
        gdscript, ember = times[case]
        cells += [f"{gdscript / 1000:.2f} ms", f"{ember / 1000:.2f} ms", f"{ember / gdscript:.2f}x"]
    print(f"| {case.replace('_', ' ')} | " + " | ".join(cells) + " |")
cells = []
for _, times in runs:
    middle = math.exp(sum(math.log(e / g) for g, e in times.values()) / len(times))
    cells += ["", "", f"**{middle:.2f}x**"]
print("| **All together** | " + " | ".join(cells) + " |")
