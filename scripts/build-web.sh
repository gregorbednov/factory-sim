#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
output="${1:-target/pages}"
target_dir="${CARGO_TARGET_DIR:-target}"
wasm_target=wasm32-unknown-unknown
bindgen_version="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/"/, "", $3); print $3; exit }' Cargo.lock)"

if [[ "$(wasm-bindgen --version)" != "wasm-bindgen ${bindgen_version}" ]]; then
    printf 'Expected wasm-bindgen CLI %s (see Cargo.lock).\n' "$bindgen_version" >&2
    exit 1
fi

web_dependencies="$(cargo tree --locked --target "$wasm_target" --no-default-features --features web --edges normal --prefix none)"
if grep -E '^(async-opcua|tokio-modbus|rmcp) v' <<< "$web_dependencies"; then
    printf 'The browser build must exclude PLC and MCP runtimes.\n' >&2
    exit 1
fi

cargo build --locked --release --lib --target "$wasm_target" --no-default-features --features web
mkdir -p -- "$output/app/pkg" "$output/app/production-examples"
cp -- LICENSE "$output/LICENSE.txt"
cp -- NOTICE "$output/NOTICE.txt"
cp -- THIRD_PARTY_LICENSES.txt "$output/"
cp -- web/index.html web/site.css web/tokens.css web/base.css "$output/"
cp -R -- web/assets web/app web/demo web/nixos "$output/"
cp -- examples/des-assembly.factory "$output/app/production-examples/"
cp -- examples/des-line.factory "$output/app/production-examples/example.factory"
cp -- examples/handoff-des.factory examples/handoff-scene.factory examples/handoff-late-script.factory \
    examples/production-cell.factory "$output/app/production-examples/"
wasm-bindgen --target web --no-typescript --out-dir "$output/app/pkg" \
    "$target_dir/$wasm_target/release/factory_sim.wasm"


# Keep the JavaScript loader and WASM on the same release across browser caches.
app="$output/app"
revision="$(cat web/app/index.html "$app/app.css" "$app/app.js" "$app/production.css" "$app/production.js" "$app/production-worker.js" "$app/optimization.js" "$app/admission.js" "$app/planning-calendar.js" "$app/planning-inputs.js" "$app/measurement-review.js" "$app/transfer-review.js" "$app/engine.js" "$app/route-editor.js" "$app/technology-editor.js" "$app/network-editor.js" "$app/route-map.js" \
    "$app"/production-examples/*.factory "$app/pkg/factory_sim.js" "$app/pkg/factory_sim_bg.wasm" | cksum | awk '{print $1}')"
version="$(awk -F'"' '/^version = "/ { print $2; exit }' Cargo.toml)"
commit="${GITHUB_SHA:-}"
if [[ -n "$commit" && ! "$commit" =~ ^[0-9a-f]{40}$ ]]; then
    echo "Invalid GitHub source revision" >&2
    exit 1
fi
printf '{"revision":"%s","version":"%s","commit":"%s"}\n' "$revision" "$version" "$commit" > "$app/build.json"
sed -e "s|content=\"development\"|content=\"$version\"|" \
    -e "s|src=\"./app.js\"|src=\"./app.js?v=$revision\"|" \
    -e "s|href=\"./app.css\"|href=\"./app.css?v=$revision\"|" \
    -e "s|href=\"./production.css\"|href=\"./production.css?v=$revision\"|" web/app/index.html > "$app/index.html"
