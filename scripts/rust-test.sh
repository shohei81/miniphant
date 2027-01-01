#!/usr/bin/env bash
# Runs the tests of the Rust workspace: with cargo-nextest where it is installed,
# which has those of all crates run side by side, else with Cargo, one crate after
# another. On GitHub a test that passes only at the second or third go is named
# beside the run, and fails nothing (.config/nextest.toml).
set -euo pipefail
cd "$(dirname "$0")/.."

if ! cargo nextest --version >/dev/null 2>&1; then
    exec cargo test --workspace --locked
fi
if [[ -z ${GITHUB_ACTIONS:-} ]]; then
    exec cargo nextest run --workspace --locked
fi

said=$(mktemp)
trap 'rm -f "$said"' EXIT
status=0
cargo nextest run --workspace --locked --profile ci 2>&1 | tee "$said" || status=$?
sed -nE 's/^ +FLAKY [0-9]+\/[0-9]+ \[[^]]*\] +(\([^)]*\) +)?//p' "$said" | sort -u | while read -r test; do
    echo "::warning title=Passes only at times::$test"
done
exit "$status"
