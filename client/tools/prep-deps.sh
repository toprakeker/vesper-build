#!/usr/bin/env bash
# Fill client/deps/ (gitignored) with the compile-only jars Vesper builds against, taken from a copy of
# Midnight's mods folder. PolyCompose and OneConfig ship their libraries as nested jars (Compose runtime/ui,
# polycompose-core, OneConfig config-impl); those are unpacked to deps/nested/ for plain compileOnly use.
# usage: tools/prep-deps.sh <dir with Midnight's mod jars>
set -euo pipefail
SRC=${1:?dir with Midnight mod jars}
HERE="$(cd "$(dirname "$0")/.." && pwd)"
D="$HERE/deps"
rm -rf "$D"; mkdir -p "$D/nested"
cp "$SRC"/polycompose-1.21.11-fabric-*.jar "$SRC"/OneConfig-1.21.11-fabric-*.jar "$D/"
T=$(mktemp -d)
unzip -q -o "$D"/polycompose-1.21.11-fabric-*.jar 'META-INF/jars/*' -d "$T/pc"
unzip -q -o "$D"/OneConfig-1.21.11-fabric-*.jar 'META-INF/jars/config-*' -d "$T/oc"
# VesperConfig (a frontend over OneConfig's data model) also compiles against its HUD, keybind/UI, utils, events,
# mod-toggle and internal registry modules (plain JVM, nested in the OneConfig jar)
for m in hud ui internal utils events mod-toggles design-ui design-tokens; do
  unzip -q -o "$D"/OneConfig-1.21.11-fabric-*.jar "META-INF/jars/$m-[0-9]*" -d "$T/oc"
done
# Compose + polycore are plain (unmapped) libraries; skip the two Fabric API modules PolyCompose bundles
for j in "$T"/pc/META-INF/jars/*.jar "$T"/oc/META-INF/jars/*.jar; do
  case "$(basename "$j")" in fabric-*) continue ;; esac
  cp "$j" "$D/nested/"
done
rm -rf "$T"
ls "$D" "$D/nested" | wc -l
