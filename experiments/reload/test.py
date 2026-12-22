"""Changes a script while the game runs, the way Forge does it: a `reload_scripts` message to the running game."""
import pathlib
import sys
import time

sys.path.insert(0, sys.path[0] + "/../tools")
import debugger
import gdc
import project

source = pathlib.Path(sys.path[1])
out = project.build(source, "--patched" in sys.argv)
game = debugger.Game(sys.argv[1], out)
time.sleep(1.0)
low = (source / "clock.low").read_text()
new = low.replace("old code", "NEW code").replace(" 3| var ticks: int = 0", " 3| var ticks: int = 0\n 4| var extra: int = 42")
new = new.replace('", ticks)', '", ticks, ", new field ", extra, ", line ", get_stack()[0].line)')
(out / ".godot/ember/clock.ember.gdc").write_bytes(gdc.compile_tokens(new))
(out / "clock.ember").write_text((source / "clock.ember").read_text().replace("old code", "NEW code"))
game.send("reload_scripts", "res://clock.ember")
time.sleep(1.0)
game.process.terminate()
print(game.process.communicate()[0])
