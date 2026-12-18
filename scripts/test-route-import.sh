#!/usr/bin/env bash
# Browser regression for route map placement: renders the real map with the
# production stylesheet in headless Chrome, reads the painted card rectangles and
# exits non-zero when a card overlaps another one or an invariant breaks.
#
# Usage: scripts/test-route-import.sh [web-root]
#   web-root  directory served as the web root (default: web). Pass a copy outside
#             the repository to compare against an older module.
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
root="$(realpath -- "${1:-web}")"
page="test/route-import.html"
port="${PORT:-8791}"
chrome="${CHROME:-}"
if [[ -z "$chrome" ]]; then
    chrome="$(command -v google-chrome || command -v google-chrome-stable || command -v chromium || true)"
fi
if [[ -z "$chrome" ]]; then
    printf 'Headless Chrome is required for this regression.\n' >&2
    exit 2
fi
if [[ ! -f "$root/$page" ]]; then
    printf 'Missing %s under %s.\n' "$page" "$root" >&2
    exit 2
fi

work="$(mktemp -d)"
server=""
cleanup() {
    [[ -n "$server" ]] && kill "$server" 2>/dev/null || true
    rm -rf -- "$work"
}
trap cleanup EXIT

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$root" >"$work/http.log" 2>&1 &
server=$!
for _ in $(seq 1 100); do
    if curl -sf -o /dev/null "http://127.0.0.1:$port/$page"; then break; fi
    sleep 0.1
done
if ! curl -sf -o /dev/null "http://127.0.0.1:$port/$page"; then
    printf 'Test page is not served on port %s.\n' "$port" >&2
    cat "$work/http.log" >&2
    exit 2
fi

"$chrome" --headless=new --no-sandbox --disable-gpu --disable-extensions --no-first-run \
    --user-data-dir="$work/profile" --virtual-time-budget=20000 --dump-dom \
    "http://127.0.0.1:$port/$page" >"$work/dom.html" 2>"$work/chrome.log" || true

title="$(sed -n 's:.*<title>\(.*\)</title>.*:\1:p' "$work/dom.html" | head -1)"
printf 'route-import: %s\n' "${title:-NO TITLE}"
sed -n '/<pre id="result">/,/<\/pre>/p' "$work/dom.html" | sed -e '1s/^<pre id="result">//' -e '$s:</pre>$::'
if [[ "$title" != "PASS" ]]; then
    printf 'route-import FAILED (page title: %s).\n' "${title:-none}" >&2
    tail -20 "$work/chrome.log" >&2 || true
    exit 1
fi
printf 'route-import PASSED.\n'
