#!/usr/bin/env bash
set -euo pipefail
unset NIX_LD NIX_LD_LIBRARY_PATH LD_LIBRARY_PATH
root="$1/libexec/dmrun-client"
"$1/bin/dmrun-client" --version
"$root/bin/dmrun-webview-host" --version
"$root/bin/dmrun-webview-host" --check | grep -Fq '"webview_compiled":true'
log=$(mktemp)
trap 'rm -f -- "$log"' EXIT
timeout 10 env -i "$root/bin/dmrun" atelier-preview > "$log" <<'JSON'
{"op":"load","width":2,"height":1,"cells":[{"ground":"floor","props":[{"kind":"spawn","dir":4}]},{"ground":"wall","props":[]}]}
{"op":"move","dir":4}
{"op":"patch","edits":[{"x":2,"y":1,"cell":{"ground":"floor","props":[]}}]}
{"op":"move","dir":4}
JSON
for event in loaded blocked patched moved; do
    grep -Fq "\"event\":\"$event\"" "$log"
done
