#!/usr/bin/env bash
# Checks that the demo in the app tells the story of the pictures.
set -euo pipefail
exec "$(dirname "$0")/pictures/demo.py" --check
