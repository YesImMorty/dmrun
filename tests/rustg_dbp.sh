#!/usr/bin/env bash
# Compare deterministic noise and invalid arguments with rust-g 6.2.0.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
dm=${DM:-$(ls /nix/store/*-DreamMaker*/bin/DreamMaker | head -1)}
dd=${DD:-$(ls /nix/store/*-DreamDaemon*/bin/DreamDaemon | head -1)}
lib=${RUST_G_LIB:-$(ls /nix/store/*-rust-g-6.2.0/lib/librust_g.so | head -1)}
tmp=$(mktemp -d "${TMPDIR:-/tmp}/dmrun-rustg-dbp.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
ln -s "$lib" "$tmp/librust_g.so"
cd "$tmp"
cat > dbp.dme <<'DM'
/world/New()
 var/lib = "./librust_g.so"
 var/a = call_ext(lib, "dbp_generate")("seed", "8", "4", "12", "0.2", "0.8")
 var/b = call_ext(lib, "dbp_generate")("another", "8", "4", "12", "0", "1.1")
 var/c = call_ext(lib, "dbp_generate")("12345", "60", "5", "13", "-0.2", "0.1")
 var/invalid = call_ext(lib, "dbp_generate")("seed", "no", "4", "12", "0", "1")
 world.log << "a [a]"
 world.log << "b [b]"
 world.log << "c [c]"
 world.log << "invalid [isnull(invalid)]"
 del(world)
DM
"$dm" dbp.dme > compiler.log 2>&1 || { cat compiler.log; exit 1; }
timeout 60 "$dd" dbp.dmb -trusted -close -once -logself > /dev/null 2>&1
sed -n '/^Welcome BYOND!/,$p' dbp.log | tail -n +2 > byond.out
timeout 60 "$here/server/target/release/dmrun" run dbp.dme --headless --fast --ticks 5000 2> dmrun.err | sed -n 's/^\[world\.log\] //p' > dmrun.out
diff -u byond.out dmrun.out
echo 'PASS rust-g dbp differential'
