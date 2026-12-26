#!/usr/bin/env bash
# Times the same scripts in Ember and in GDScript in an exported game (tests/games/speed), and prints one line for each:
#   speed: <what> <GDScript, in microseconds> <Ember, in microseconds>
#   GODOT=<engine built with engine/ember.patch> LINUX_TEMPLATE=<...> WEB_TEMPLATE=<...> tests/speed.sh linux|web
#   GODOT=<...> WINDOWS_TEMPLATE=<...> tests/speed.sh windows <folder>   only exports the game there, to play it on Windows
# EMBER is the compiler, when it isn't the one of this folder. tests/speed_table.py makes a table of one or more of these.
set -uo pipefail
cd "$(dirname "$0")/.."
: "${GODOT:?}"
way=${1:?linux, web or windows}
if [ -z "${EMBER:-}" ]; then
    cargo build -q --release || exit 1
    EMBER=target/release/ember
fi
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
cp -r tests/games/speed/. "$out"
[ -z "${PROJECT:-}" ] || mv "$out/project.godot" "$out/$PROJECT"
sed "s|LINUX_DEBUG_TEMPLATE||; s|LINUX_TEMPLATE|${LINUX_TEMPLATE:-}|; s|WEB_TEMPLATE|${WEB_TEMPLATE:-}|; s|WINDOWS_TEMPLATE|${WINDOWS_TEMPLATE:-}|" \
    tests/games/export_presets.cfg >"$out/export_presets.cfg"
"$EMBER" build "$out" >&2 || exit 1
mkdir -p "$out/build"

export_game() { # <preset> <file>
    timeout 120 "$GODOT" --headless --path "$out" --import >/dev/null 2>&1
    timeout 120 "$GODOT" --headless --path "$out" --export-release "$1" "build/$2" 2>&1 | grep -a ERROR >&2
    [ -f "$out/build/$2" ] || { echo "the export for $1 failed" >&2; exit 1; }
}

case $way in
    linux)
        export_game Linux game.x86_64
        timeout 300 "$out/build/game.x86_64" --headless 2>&1
        ;;
    web)
        export_game Web index.html
        timeout 330 node tests/web.js "$out/build" 300
        ;;
    windows)
        export_game Windows game.exe
        mkdir -p "${2:?a folder to export to}"
        cp "$out"/build/* "$2"
        ;;
esac
