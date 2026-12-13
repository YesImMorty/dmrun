#!/usr/bin/env bash
# Compare deterministic prefab results and validation with rust-g 6.2.0.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
dm=${DM:-$(ls /nix/store/*-DreamMaker*/bin/DreamMaker | head -1)}
dd=${DD:-$(ls /nix/store/*-DreamDaemon*/bin/DreamDaemon | head -1)}
lib=${RUST_G_LIB:-$(ls /nix/store/*-rust-g-6.2.0/lib/librust_g.so | head -1)}
tmp=$(mktemp -d "${TMPDIR:-/tmp}/dmrun-rustg-cave.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
ln -s "$lib" "$tmp/librust_g.so"
cd "$tmp"
cat > cave.dme <<'DM'
/world/New()
 var/lib = "./librust_g.so"
 var/prefabs = json_encode(list(list("x"=1, "y"=1, "w"=2, "h"=4, "isEnclosed"=1), list("x"=3, "y"=1, "w"=3, "h"=4, "isEnclosed"=0)))
 var/empty = json_encode(list())
 var/map = call_ext(lib, "cave_system_generator_generate")("5", "4", prefabs, "20", "2.5", "2", "80", "1", "15", "48", "6", "5", "4", "0")
 var/defaults = call_ext(lib, "cave_system_generator_generate")("5", "4", prefabs)
 var/badsize = call_ext(lib, "cave_system_generator_generate")("bad", "4", empty)
 var/badjson = call_ext(lib, "cave_system_generator_generate")("5", "4", "bad")
 var/zero = call_ext(lib, "cave_system_generator_generate")("0", "4", empty)
 var/random = call_ext(lib, "cave_system_generator_generate")("30", "20", empty, "20", "2.5", "2", "80", "1", "15", "48", "6", "5", "4", "0")
 var/remainder = replacetext(replacetext(random, "0", ""), "1", "")
 world.log << "fixed [map]"
 world.log << "defaults [defaults]"
 world.log << "invalid [length(badsize)] [length(badjson)] [length(zero)]"
 world.log << "random [length(random)] [length(remainder)]"
 del(world)
DM
"$dm" cave.dme > compiler.log 2>&1 || { cat compiler.log; exit 1; }
timeout 60 "$dd" cave.dmb -trusted -close -once -logself > /dev/null 2>&1
sed -n '/^Welcome BYOND!/,$p' cave.log | tail -n +2 > byond.out
timeout 60 "$here/server/target/release/dmrun" run cave.dme --headless --fast --ticks 5000 2> dmrun.err | sed -n 's/^\[world\.log\] //p' > dmrun.out
diff -u byond.out dmrun.out
echo 'PASS rust-g cave differential'
