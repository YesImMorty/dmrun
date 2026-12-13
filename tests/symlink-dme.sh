#!/usr/bin/env bash
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d "${SMOKE_TMP:-/tmp}/dmrun-symlink.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/source/data" "$tmp/game/data"
cat > "$tmp/source/test.dme" <<'EOF'
/world/New()
	text2file("sandbox", "data/probe.txt")
	del world
EOF
ln -s "$tmp/source/test.dme" "$tmp/game/test.dme"
(cd "$tmp/game" && "$root/server/target/release/dmrun" run test.dme --headless --fast --ticks 2 > "$tmp/run.log" 2>&1)
if [ "$(cat "$tmp/game/data/probe.txt")" != sandbox ] || [ -e "$tmp/source/data/probe.txt" ]; then
	echo "FAIL symlinked DME game directory"
	exit 1
fi
echo "PASS symlinked DME game directory"
