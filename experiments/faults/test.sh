#!/usr/bin/env bash
# Each mistake in its own run of an exported game: test.sh <patched engine>. Uses the official templates.
cd "$(dirname "$0")/.."
python3 tools/project.py faults --patched >/dev/null
cd out/faults-patched
for kind in release debug; do
    mkdir -p build/$kind
    timeout 60 "$1" --headless --path . --export-$kind Linux build/$kind/game.x86_64 2>&1 | grep -a ERROR
    for fault in null_call null_field freed_call divide past_the_end checked_null_call cost; do
        timeout 30 build/$kind/game.x86_64 --headless -- $fault > log.txt 2>&1
        code=$?
        echo "$kind $fault: exit $code | $(grep -aE 'ERROR|->|ember:|goes on' log.txt | sed 's/^ *//' | paste -sd'|')"
    done
done
