"""Breakpoints, stepping, variables and stop-on-error, all on lines of the .ember file."""
import sys

sys.path.insert(0, sys.path[0] + "/../tools")
import debugger
import project

EMBER = "res://turret.ember"
game = debugger.Game(sys.argv[1], project.build(sys.path[1], "--patched" in sys.argv), [(EMBER, 9), (EMBER, 29)])
while (at := game.stop()) is not None:
    reason, stack, variables = at
    print(f"  {reason:46} {stack[0]:46} { {k: v for k, v in variables.items() if k not in ('self', 'damage', 'target')} }")
    if stack[0].startswith(EMBER + ":9 ") and variables["i"] == 2:
        game.send("breakpoint", EMBER, 9, False)
        game.send("next")
    elif stack[0].startswith(EMBER + ":29 "):
        game.send("step")
    elif "lambda" in stack[0] and reason == "Breakpoint":
        game.send("next")
    else:
        game.send("continue")
