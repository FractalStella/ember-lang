#!/usr/bin/env bash
# Plays the test games for real: in the editor's engine, as exported Linux games and as web exports in a browser.
#   GODOT=<engine built with engine/ember.patch> LINUX_TEMPLATE=<...> WEB_TEMPLATE=<...> tests/games.sh
# Kiln's engine reads game.kgame instead of project.godot: set PROJECT=game.kgame for it.
# Optional: LINUX_DEBUG_TEMPLATE=<...> for a debug export. For C#: GODOT_MONO=<official Godot 4.8 .NET> (needs the .NET 10 SDK). WAYS="play linux debug web stepping" picks fewer ways.
set -uo pipefail
cd "$(dirname "$0")/.."
: "${GODOT:?}"
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
cargo build -q || exit 1

# A copy of a game with its scripts compiled.
copy() {
    cp -r "tests/games/$1" "$out/$2"
    [ -z "${PROJECT:-}" ] || mv "$out/$2/project.godot" "$out/$2/$PROJECT"
    target/debug/ember build "$out/$2" >"$out/$2.log" || cat "$out/$2.log"
}

play() {
    copy "$1" "$1-play"
    timeout 60 "$GODOT" --headless --path "$out/$1-play" 2>&1
}

export_game() { # <game> <preset> <file> [debug]
    local folder="$out/$1-$2${4:-}"
    copy "$1" "$1-$2${4:-}"
    sed "s|LINUX_TEMPLATE|${LINUX_TEMPLATE:-}|; s|WEB_TEMPLATE|${WEB_TEMPLATE:-}|; s|LINUX_DEBUG_TEMPLATE|${LINUX_DEBUG_TEMPLATE:-}|" tests/games/export_presets.cfg >"$folder/export_presets.cfg"
    mkdir -p "$folder/build"
    timeout 60 "$GODOT" --headless --path "$folder" --import >/dev/null 2>&1
    timeout 60 "$GODOT" --headless --path "$folder" "--export-${4:-release}" "$2" "build/$3" 2>&1 | grep -a ERROR
}

linux() {
    export_game "$1" Linux game.x86_64
    timeout 60 "$out/$1-Linux/build/game.x86_64" --headless 2>&1
}

# A debug export has Godot's own checks, but not the one for destroyed objects: that one needs a debugger.
debug() {
    export_game "$1" Linux game.x86_64 debug
    timeout 60 "$out/$1-Linuxdebug/build/game.x86_64" --headless 2>&1
}

web() {
    export_game "$1" Web index.html
    timeout 90 node tests/web.js "$out/$1-Web/build" 60
}

# The official engine doesn't know `.ember` files, but runs what Ember makes under an ordinary name.
csharp() {
    local folder="$out/csharp"
    copy csharp csharp
    cp "$folder/.godot/ember/play/truck.ember.gdc" "$folder/truck.gdc"
    sed -i 's/\.ember"/.gdc"/' "$folder/main.tscn" "$folder/.godot/global_script_class_cache.cfg"
    (cd "$folder" && dotnet build -v q >/dev/null)
    timeout 60 "$GODOT_MONO" --headless --path "$folder" 2>&1
}

# Needs only the engine: WAYS=stepping.
stepping() {
    copy stepping stepping
    python3 tests/stepping.py "$GODOT" "$out/stepping"
}

failed=0
expect() { # <name> <text that has to be in what it printed> [text that has to be in the line after it]
    if grep -aF -A 1 -- "$2" "$out/$1.txt" | grep -aqF -- "${3:-$2}"; then echo "good    $1: $2 ${3:-}"; else
        echo "WRONG   $1: no \"$2 ${3:-}\" in:"
        tail -n 30 "$out/$1.txt"
        failed=1
    fi
}

ways=${WAYS:-play linux web stepping${LINUX_DEBUG_TEMPLATE:+ debug}}
if [[ $ways == *stepping* ]]; then
    stepping || failed=1
    ways=${ways/stepping/}
fi
for game in behaviour mixture faults; do
    for way in $ways; do $way $game >"$out/$way-$game.txt" & done
done
faulty "print(SIZES[at]);" "There is no item at index 7 in a list of size 2."
faulty "int sure = maybe;" "Can't use null as int."
faulty "int[] sure_list = maybe_list;" "Can't use null as a list of this type."
faulty "return maybe; // was null meanwhile" "Can't use null as int."
[ -z "${GODOT_MONO:-}" ] || csharp >"$out/csharp.txt" &
wait
for way in $ways; do
    for game in behaviour mixture faults; do expect $way-$game "failed: 0"; done
done
# The log of an exported game says where it went wrong.
faulty() { # <the code with the mistake> <what the log says about it>
    local line
    line=$(grep -nF -- "$1" tests/games/faults/main.ember | head -n 1 | cut -d: -f1)
    for way in linux web; do
        [ ! -f "$out/$way-faults.txt" ] || expect $way-faults "$2" "(res://main.ember:$line)"
    done
}
faulty "int result = car.drive(5);" "Can't use 'drive': the object was destroyed."
faulty "int heat = car.heat;" "Can't use 'heat': the object was destroyed."
faulty "int count = car.get_child_count();" "Can't use 'get_child_count': the object was destroyed."
faulty "int result = 5 / zero;" "A number was divided by 0."
faulty "int result = numbers[7];" "There is no item at index 7 in a list of size 2."
faulty "numbers[-3] += 3;" "There is no item at index -3 in a list of size 2."
faulty "int result = prices[\"pear\"];" "There is no key 'pear' in the dictionary."
faulty "print(SIZES[at]);" "There is no item at index 7 in a list of size 2."
faulty "int sure = maybe;" "Can't use null as int."
faulty "int[] sure_list = maybe_list;" "Can't use null as a list of this type."
faulty "return maybe; // was null meanwhile" "Can't use null as int."
[ -z "${GODOT_MONO:-}" ] || expect csharp "C# hears the signal, trips: 2"
exit $failed
