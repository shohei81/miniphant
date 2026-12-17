#!/bin/sh
# Deploys the relay to your Cloudflare account as
# miniphant-relay.<your workers.dev subdomain>.workers.dev and prints the
# host to give `mphd relay`. Run `npx wrangler login` once before.
#
#   ./deploy.sh [--dry-run] [hub id ...]
#
# The relay serves only the hubs it lists (HUBS). Give their ids
# (`mphd relay id` on each machine) as arguments or in HUBS, separated by
# commas or spaces; without either, the ids of the last deploy are used,
# kept in .hubs, or else this machine's hub. To add a hub later, run it
# again with every id.
#
# A relay deployed with this script is yours, so it is marked
# SELF_DEPLOYED: a hub it lists may then turn on remote MCP through it
# (`mphd relay mcp on`), which is off until a hub does.
set -eu

cd "$(dirname "$0")"
list=.hubs

dry=
if [ "${1:-}" = --dry-run ]; then
    dry=--dry-run
    shift
fi

if [ $# -gt 0 ]; then
    given="$*"
elif [ -n "${HUBS:-}" ]; then
    given=$HUBS
elif [ -s "$list" ]; then
    given=$(cat "$list")
elif command -v mphd >/dev/null 2>&1; then
    given=$(mphd relay id)
else
    echo "Which hubs should the relay serve? Give their ids: ./deploy.sh <id> ..." >&2
    echo "Each machine prints its own with: mphd relay id" >&2
    exit 1
fi

hubs=
for id in $(printf '%s\n' "$given" | tr ',' ' '); do
    if ! printf '%s\n' "$id" | grep -Eq '^[0-9a-f]{64}$'; then
        echo "\`$id\` is not a hub id; \`mphd relay id\` prints one: 64 lowercase hex characters." >&2
        exit 1
    fi
    case ",$hubs," in
    *",$id,"*) ;;
    *) hubs=${hubs:+$hubs,}$id ;;
    esac
done
if [ -z "$hubs" ]; then
    echo "No hub ids given." >&2
    exit 1
fi

[ -d node_modules ] || npm ci --no-audit --no-fund

if [ -z "$dry" ] && ! npx wrangler whoami 2>/dev/null | grep -q "You are logged in"; then
    echo "Not logged in to Cloudflare. Run \`npx wrangler login\` here first." >&2
    exit 1
fi

# The list is not secret, but it is yours: it stays out of wrangler.jsonc
# and the repository, and goes in with every deploy. Wrangler keeps the
# terminal, for the question about a workers.dev subdomain on a new
# account, and writes where it deployed to a file of its own.
output=$(mktemp)
trap 'rm -f "$output"' EXIT
WRANGLER_OUTPUT_FILE_PATH=$output npx wrangler deploy $dry --var "HUBS:$hubs" --var SELF_DEPLOYED:true
[ -z "$dry" ] || exit 0
printf '%s\n' "$hubs" | tr ',' '\n' >"$list"

host=$(grep -Eo 'https://[A-Za-z0-9.-]+\.workers\.dev' "$output" | head -n 1 | sed 's,^https://,,')
if [ -z "$host" ]; then
    echo "Deployed, but Wrangler named no workers.dev address; see above." >&2
    exit 1
fi
count=$(tr ',' '\n' <"$list" | wc -l | tr -d ' ')
echo
echo "The relay is at $host and serves $count hub(s)."
echo "On each of those machines: mphd relay $host"
echo "or, in the Mac app: Settings › This Mac › Relay › Change."
echo "$host"
