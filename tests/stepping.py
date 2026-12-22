"""Breakpoints and stepping in the real engine: python3 tests/stepping.py <engine> <copy of tests/games/stepping, compiled>"""
import concurrent.futures
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent.parent / "experiments/tools"))
import debugger

ENGINE, GAME = sys.argv[1], pathlib.Path(sys.argv[2])
SCRIPT = "res://robot.ember"
TEXT = (GAME / "robot.ember").read_text().splitlines()


def line(text):
    return next(i for i, l in enumerate(TEXT, 1) if text in l)


def stops(breakpoints, commands):
    """Runs the game and answers each stop with the next command, then with `continue`. Gives the lines it stopped at."""
    game = debugger.Game(ENGINE, GAME, [(SCRIPT, line(b)) for b in breakpoints])
    commands, out = list(commands), []
    while (at := game.stop()) is not None:
        path, _, rest = at[1][0].partition(".ember:")
        out.append(TEXT[int(rest.split()[0]) - 1].strip() if rest else at[1][0])
        game.send(commands.pop(0) if commands else "continue")
    game.process.kill()
    return out


FAILED_CHECK = "check left == 2;"
CASES = {
    "one stop for each time a line runs": (["list.where", "power += n", "hits += times"], [], [
        "int[] big = list.where(n => n > 1);", "power += n;", "power += n;", "hits += times;", FAILED_CHECK]),
    "a `when` stops when it happens": (["when $Button"], [], ["when $Button.pressed => press(1);", FAILED_CHECK]),
    "nothing stops when an `every` is only set up": (["every 100s hits -= 1;"], [], [FAILED_CHECK]),
    "through a switch in a loop": (["for (int turn"], ["next"] * 5, [
        "for (int turn in 2) {", "switch (turn) {", "0 => continue;", "switch (turn) {", "1 => break;", 'print("turned");',
        FAILED_CHECK]),
    "over": (["int[] list"], ["next"] * 9, [
        "int[] list = [3, 1, 2];", "int[] big = list.where(n => n > 1);", "for (int n in big) {", "power += n;", "power += n;",
        "for (int i in 2) hits++;", "for (int i in 2) hits++;", "$Button.pressed.emit();", "go Awake;", "after 0.05s wake_up();",
        FAILED_CHECK]),
    "into a state and through it": (["go Awake;"], ["step"] * 2 + ["next"] * 4, [
        "go Awake;", "int seen = 7;", "int left = 2;", "Callable count = () => left--;", "count.call();", "after 0.05s wake_up();",
        "await 0.1s;", FAILED_CHECK]),
    "into and out of functions": (["$Button.pressed.emit"], ["step", "step", "out"], [
        "$Button.pressed.emit();", "when $Button.pressed => press(1);", "hits += times;", "go Awake;", FAILED_CHECK]),
}
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    runs = {name: pool.submit(stops, breakpoints, commands) for name, (breakpoints, commands, _) in CASES.items()}
failed = 0
for name, (_, _, wanted) in CASES.items():
    found = runs[name].result()
    print("good " if found == wanted else "WRONG", "  stepping:", name)
    if found != wanted:
        failed = 1
        print("  stopped at:", *found, "  wanted:", *wanted, sep="\n    ")
sys.exit(failed)
