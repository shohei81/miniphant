#!/bin/sh
# Writes the Kotlin bindings of the client core, which the app's sources and
# its unit tests need, from a build for this machine: uniffi-bindgen reads
# the interface from a library's symbol table, which the stripped Android
# libraries do not have.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
new=$here/build/bindings
rm -rf "$new"
"$here/../scripts/client-bindings.sh" mobile kotlin "$new" --no-format --config "$here/uniffi.toml"
rm -rf "$here/app/src/bindings/kotlin"
mkdir -p "$here/app/src/bindings/kotlin"
mv "$new/uniffi" "$here/app/src/bindings/kotlin/"
rm -rf "$new"
