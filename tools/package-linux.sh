#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != Linux || $# -gt 2 ]]; then
    echo "Usage on Linux: $0 [output.tar.gz] [prebuilt-dmrun]" >&2
    exit 2
fi

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
requested=${1:-$root/server/target/dmrun-linux.tar.gz}
output_dir=$(realpath -m -- "$(dirname -- "$requested")")
output="$output_dir/$(basename -- "$requested")"
if [[ "$output" != *.tar.gz || -e "$output" || -L "$output" ]]; then
    echo "Output must be a new .tar.gz file: $output" >&2
    exit 2
fi

if [[ $# -eq 2 ]]; then
    binary=$(realpath -e -- "$2")
else
    features=()
    package_features=${DMRUN_PACKAGE_FEATURES-}
    if [[ -n $package_features ]]; then
        features=(--features "$package_features")
    fi
    binary=$(
        cargo build --locked --release --bin dmrun --manifest-path "$root/server/Cargo.toml" \
            "${features[@]}" --message-format=json-render-diagnostics |
        python3 -c '
import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    if msg["reason"] == "compiler-message":
        print(msg["message"]["rendered"] or "", file=sys.stderr, end="")
    if msg["reason"] == "compiler-artifact" and msg["target"]["name"] == "dmrun" and msg.get("executable"):
        print(msg["executable"])
'
    )
fi
if [[ ! -f "$binary" || ! -x "$binary" || "$(head -c 4 -- "$binary")" != $'\x7fELF' ]]; then
    echo "Expected a Linux dmrun executable: $binary" >&2
    exit 2
fi

work=$(mktemp -d)
pending=
cleanup() {
    if [[ -n "$pending" ]]; then rm -f -- "$pending"; fi
    rm -rf -- "$work"
}
trap cleanup EXIT

web="$work/package/client"
vendor="$web/node_modules/chiptune3"
mkdir -p -- "$vendor"
install -m 755 -- "$binary" "$work/package/dmrun"
cp -- "$root/client/index.html" "$web/"
cp -R -- "$root/client/brand" "$root/client/tracker" "$web/"

cp -R -- "$root/client/src" "$root/client/tsconfig.json" \
    "$root/client/package.json" "$root/client/package-lock.json" "$root/client/build-entry.mjs" "$work/"
(
    cd -- "$work"
    npm ci --include=dev --ignore-scripts --no-audit --no-fund >&2
    node node_modules/typescript/bin/tsc -p . --removeComments --outDir "$web/dist"
    node build-entry.mjs "$web/dist"
    cp -- node_modules/chiptune3/{LICENSE,libopenmpt.worklet.js} "$vendor/"
)
test -s "$web/dist/entry.js"

mkdir -p -- "$output_dir"
pending=$(mktemp -- "$output_dir/.dmrun-package.XXXXXXXX")
tar -C "$work/package" -czf "$pending" -- dmrun client
chmod 644 -- "$pending"
ln -T -- "$pending" "$output"
printf '%s\n' "$output"
