#!/usr/bin/env bash
# Compares the tools each connector's live server lists with what the
# catalogue says of them (`reads` and `outward` in
# crates/mphantd/connectors.toml), as the GitHub check of #18 did by hand.
#
#   scripts/connectors-drift.sh [name…]
#
# For the browser, the tools its `[connector.screen]` table lets a bot use
# (`free`, `judged`) and its `ask` are compared instead, and its `refuse`
# counts as named; the hub lists no others, so a new tool of the server
# shows only once one of them is gone.
#
# Run it signed in: `mph` logged in to a hub (MPHANT_HOME picks which, see
# docs/connectors-live.md) on which the connectors are added and signed in
# to. It asks the hub for each server's tools with `mph app tools <name>`;
# the hub reaches the service with the user's own sign-in, and nothing is
# called. Without names it goes through the whole catalogue and passes over
# the connectors the hub cannot reach yet.
#
# For each connector it prints the tools the server lists that the catalogue
# does not name (decide whether each reads or is outward, and check the
# entry's `ask` and `refuse`), and the ones the catalogue names that the
# server no longer lists. It exits 1 if anything differs.
#
#   MPH=path/to/mph       the CLI to use (default: mph on PATH)
#   CATALOGUE=file.toml   the catalogue to compare with
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export MPH="${MPH:-mph}"
export CATALOGUE="${CATALOGUE:-$here/../crates/mphantd/connectors.toml}"
command -v "$MPH" >/dev/null || { echo "connectors-drift: no \`$MPH\`; set MPH" >&2; exit 2; }

exec python3 - "$@" <<'PY'
import fnmatch, json, os, re, subprocess, sys

# The catalogue's own layout, read without a TOML library (macOS ships an
# older Python): each entry starts at `[[connector]]`, and its plain keys
# come before its tables.
text = open(os.environ["CATALOGUE"]).read()
entries = {}
for block in re.split(r"^\[\[connector\]\]\s*$", text, flags=re.M)[1:]:
    plain = re.split(r"^\[", block, flags=re.M)[0]
    name = re.search(r'^name\s*=\s*"([^"]+)"', plain, re.M).group(1)
    def listed(key):
        found = re.search(r"^" + key + r"\s*=\s*\[(.*?)\]", plain, re.M | re.S)
        return re.findall(r'"([^"]+)"', found.group(1)) if found else []
    entry = {"reads": listed("reads"), "outward": listed("outward")}
    screen = re.search(r"^\[connector\.screen\]\s*$(.*?)(?=^\[|\Z)", block, re.M | re.S)
    if screen:
        def table(key):
            found = re.search(r"^" + key + r"\s*=\s*\[(.*?)\]", screen.group(1), re.M | re.S)
            return re.findall(r'"([^"]+)"', found.group(1)) if found else []
        entry["screen"] = table("free") + table("judged") + listed("ask")
        entry["refused"] = table("refuse")
    entries[name] = entry

names = sys.argv[1:] or list(entries)
unknown = [name for name in names if name not in entries]
if unknown:
    sys.exit("connectors-drift: not in the catalogue: " + ", ".join(unknown))

def matches(pattern, tool):
    # As the hub matches: whole names, any case, `*` for any run.
    return fnmatch.fnmatchcase(tool.lower(), pattern.lower())

drift = False
for name in names:
    entry = entries[name]
    ran = subprocess.run([os.environ["MPH"], "app", "tools", name], stdin=subprocess.DEVNULL,
                         capture_output=True, text=True)
    if ran.returncode != 0:
        why = (ran.stderr.strip().splitlines() or ["it failed"])[-1]
        print("%s: not checked: %s" % (name, why))
        continue
    live = sorted(tool["name"] for tool in json.loads(ran.stdout))
    named = entry.get("screen") or entry["reads"] + entry["outward"]
    unnamed = [tool for tool in live
               if not any(matches(p, tool) for p in named + entry.get("refused", []))]
    gone = [p for p in named if not any(matches(p, tool) for tool in live)]
    counted = "%d tool%s" % (len(live), "" if len(live) == 1 else "s")
    if not unnamed and not gone:
        print("%s: matches the catalogue (%s)" % (name, counted))
        continue
    drift = True
    print("%s: differs from the catalogue (%s)" % (name, counted))
    if unnamed:
        print("  listed, not in reads or outward: " + ", ".join(unnamed))
    if gone:
        print("  in the catalogue, not listed: " + ", ".join(gone))
sys.exit(1 if drift else 0)
PY
