#!/usr/bin/env bash
# Starts the jobs of a run on GitHub again that ended because there was no
# machine for them (.github/workflows/again.yml):
#
#   scripts/again.sh [--dry-run] <run>
#
# After about a quarter of an hour without a machine GitHub calls a job cancelled.
# A run that a newer push ended stays as it is, and so does one in which something
# failed: that has to be mended first.
set -euo pipefail

dry=
if [[ ${1:-} == --dry-run ]]; then
    dry=yes
    shift
fi
run=${1:?usage: scripts/again.sh [--dry-run] <run>}
repo=${GITHUB_REPOSITORY:-shohei81/miniphant}

waited=0
other=0
while read -r id steps conclusion name; do
    [[ -n $id ]] || continue
    said=
    [[ $steps != 0 ]] || said=$(gh api "repos/$repo/check-runs/$id/annotations" --jq '.[].message')
    if [[ $said == *"not acquired by Runner"* ]]; then
        echo "no machine: $name"
        waited=$((waited + 1))
    else
        echo "$conclusion: $name"
        other=$((other + 1))
    fi
done < <(gh api "repos/$repo/actions/runs/$run/jobs?filter=latest&per_page=100" --jq '
    .jobs[] | select(.conclusion | IN("success", "skipped", "neutral") | not)
    | "\(.id) \(.steps | length) \(.conclusion) \(.name)"')

if [[ $waited == 0 || $other != 0 ]]; then
    echo "left as it is"
elif [[ -n $dry ]]; then
    echo "would start again"
else
    gh run rerun "$run" --failed --repo "$repo"
    echo "started again"
fi
