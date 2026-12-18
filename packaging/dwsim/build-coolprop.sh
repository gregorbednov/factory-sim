#!/usr/bin/env bash
# From the extracted dependency kit or checkout. All inputs are checked before use.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
exec python3 -B "$here/build_coolprop.py" "$@"
