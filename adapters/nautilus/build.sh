#!/usr/bin/env bash
# Build from a locally available git object. go.sum in that object pins dependencies.
set -euo pipefail
src=${1:?usage: build.sh NAUTILUS_GIT_CHECKOUT OUTPUT_LIBRARY}
out=$(cd "$(dirname "${2:?missing output library path}")" && pwd)/$(basename "$2")
here=$(cd "$(dirname "$0")" && pwd)
rev=$(cat "$here/REVISION")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git -C "$src" archive "$rev" | tar -x -C "$tmp"
cp "$here/runtime/initial.go" "$tmp/runtime/factory_initial.go"
mkdir "$tmp/factorybridge"
cp "$here"/*.go "$tmp/factorybridge/"
cd "$tmp"
export GOFLAGS="${GOFLAGS:-} -buildvcs=false"
if [[ ${3:-} == --race-test ]]; then go test -race ./factorybridge; fi
go build -buildvcs=false -mod=readonly -trimpath -ldflags "-X main.revision=$rev" -buildmode=c-shared -o "$out" ./factorybridge

"$here/licenses.sh" "$(dirname "$out")/factory-nautilus-licenses"
