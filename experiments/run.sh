#!/usr/bin/env bash
# Runs every experiment. Nothing here is part of the future compiler.
#   GODOT=<stock Godot 4.8>  FORGE=<Forge's engine built with engine/ember.patch>  ./run.sh
# Optional: GODOT_MONO=<Godot 4.8 .NET> (needs the .NET 10 SDK), KILN_SRC=<Kiln checkout>/src (needs Rust).
set -uo pipefail
cd "$(dirname "$0")"
: "${GODOT:?}" "${FORGE:?}"
play() { timeout 60 "$1" --headless --path "$2" 2>&1 | grep -av '^$'; }

echo "== lines: errors and stack traces, stock Godot"
python3 tools/project.py lines && play "$GODOT" out/lines
echo "== lines: breakpoints, stepping, variables"
timeout 60 python3 lines/test.py "$GODOT"
echo "== lowering: lambdas, set blocks, states"
python3 tools/project.py lowering && play "$GODOT" out/lowering
echo "== interop: Ember and GDScript, patched engine"
python3 tools/project.py interop --patched && play "$FORGE" out/interop-patched
echo "== interop: what the editor sees"
timeout 60 "$FORGE" --headless --editor --path out/interop-patched -- --probe 2>&1 | grep -a PROBE

echo "== hot reload"
timeout 40 python3 reload/test.py "$FORGE" --patched | grep -v '^$'

echo "== export: needs export templates built with the patch: LINUX_TEMPLATE and WEB_TEMPLATE"
python3 tools/project.py export --patched && python3 tools/project.py mod
mkdir -p out/export-patched/build/{linux,web}
sed -i -e "s|^binary_format/architecture|custom_template/release=\"${LINUX_TEMPLATE:-}\"\n&|" \
    -e "s|^variant/thread_support|custom_template/release=\"${WEB_TEMPLATE:-}\"\n&|" out/export-patched/export_presets.cfg
for preset in "Linux linux/game.x86_64" "Web web/index.html"; do
    set -- $preset
    timeout 60 "$FORGE" --headless --path out/export-patched --export-release "$1" "build/$2" 2>&1 | grep -a ERROR
done
"$GODOT" --headless -s "$PWD/tools/pack_mod.gd" -- "$PWD/out/mod" "$PWD/out/export-patched/build/linux/mod.pck" >/dev/null
timeout 20 out/export-patched/build/linux/game.x86_64 --headless
timeout 90 node export/web_test.js out/export-patched/build/web

echo "== faults: mistakes in an exported game, with the official templates"
faults/test.sh "$FORGE"

if [ -n "${GODOT_MONO:-}" ]; then
    echo "== csharp"
    python3 tools/project.py csharp && (cd out/csharp && dotnet build -v q >/dev/null) && play "$GODOT_MONO" out/csharp
fi
if [ -n "${KILN_SRC:-}" ]; then
    echo "== editor: Kiln's language server client"
    (cd editor/client && cargo run -q -- ../ember_server.py ../game 2>/dev/null)
fi
