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
cp "$here/runtime/prepared.go" "$tmp/runtime/factory_prepared.go"
cp "$here/runtime/watch.go" "$tmp/runtime/factory_watch.go"
cp "$here/runtime/ports.go" "$tmp/runtime/factory_ports.go"
cp "$here/runtime/diagnostics.go" "$tmp/runtime/factory_diagnostics.go"
cp "$here/runtime/timer_clock.go" "$tmp/runtime/factory_timer_clock.go"
git -C "$tmp" apply --unidiff-zero "$here/runtime/compiler.patch"
git -C "$tmp" apply "$here/runtime/timer_precision.patch"
mkdir "$tmp/factorybridge"
cp "$here"/*.go "$tmp/factorybridge/"
cd "$tmp"
export GOFLAGS="${GOFLAGS:-} -buildvcs=false"
if [[ ${3:-} == --race-test ]]; then go test -race ./factorybridge; fi
if [[ ${3:-} == --heap-study ]]; then
    FACTORY_NAUTILUS_HEAP_STUDY=1 go test -mod=readonly -run '^TestPreparedLifecycleHeap$' -v -count=1 ./factorybridge
    exit
fi
if [[ ${3:-} == --benchmark ]]; then
    go test -mod=readonly -run '^$' -bench '^BenchmarkTank' -benchmem -count=5 ./factorybridge
    exit
fi
go build -buildvcs=false -mod=readonly -trimpath -ldflags "-X main.revision=$rev" -buildmode=c-shared -o "$out" ./factorybridge

"$here/licenses.sh" "$(dirname "$out")/factory-nautilus-licenses"
