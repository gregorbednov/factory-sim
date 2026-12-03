#!/usr/bin/env bash
# Collect the licenses of the packages actually linked into the bridge.
set -euo pipefail
dest=${1:?missing license directory}
mkdir -p "$dest/go" "$dest/nautilus"
goroot=$(go env GOROOT)
license="$goroot/LICENSE"
# Nix packages retain the Go Authors' BSD license in the vendored standard library.
[[ -f "$license" ]] || license="$goroot/src/vendor/golang.org/x/crypto/LICENSE"
cp -f "$license" "$dest/go/LICENSE"
cp -f LICENSE "$dest/nautilus/"
modules=$(go list -deps -f '{{if and .Module (not .Module.Main)}}{{.Module.Path}}|{{.Module.Dir}}{{end}}' ./factorybridge | sort -u)
while IFS='|' read -r module directory; do
    [[ -n "$module" ]] || continue
    [[ -n "$directory" && -d "$directory" ]] || directory="vendor/$module"
    mkdir -p "$dest/$module"
    found=false
    for file in "$directory"/LICENSE* "$directory"/COPYING* "$directory"/NOTICE*; do
        if [[ -f "$file" ]]; then cp -f "$file" "$dest/$module/"; found=true; fi
    done
    if [[ $found == false ]]; then echo "Missing license for $module" >&2; exit 1; fi
done <<< "$modules"
