#!/usr/bin/env bash
# Compare our sound calls with the pinned 32-bit rust-g under BYOND.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
dm=${DM:-$(ls /nix/store/*-DreamMaker*/bin/DreamMaker | head -1)}
dd=${DD:-$(ls /nix/store/*-DreamDaemon*/bin/DreamDaemon | head -1)}
lib=${RUST_G_LIB:-$(ls /nix/store/*-rust-g-6.2.0/lib/librust_g.so | head -1)}
tmp=$(mktemp -d "${TMPDIR:-/tmp}/dmrun-rustg-sound.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
ln -s "$lib" "$tmp/librust_g.so"
if [[ -n ${RUST_G_TEST_OGG:-} ]]; then cp "$RUST_G_TEST_OGG" "$tmp/sample.ogg"; fi
cd "$tmp"
python3 - <<'PY'
import wave
with wave.open('sample.wav', 'wb') as f:
    f.setparams((1, 1, 8000, 8000, 'NONE', 'not compressed'))
    f.writeframes(bytes([128]) * 8000)
with open('invalid.ogg', 'wb') as f:
    f.write(b'not audio')
PY
cat > sound.dme <<'DM'
/world/New()
 var/lib = "./librust_g.so"
 var/wave = call_ext(lib, "sound_len")("sample.wav")
 var/invalid = call_ext(lib, "sound_len")("invalid.ogg")
 var/missing = call_ext(lib, "sound_len")("missing.ogg")
 var/badjson = call_ext(lib, "sound_len_list")("[1]")
 world.log << "wave [wave]"
 world.log << "invalid [invalid]"
 world.log << "missing [missing]"
 world.log << "badjson [badjson]"
 if(fexists("sample.ogg"))
  var/ogg = call_ext(lib, "sound_len")("sample.ogg")
  world.log << "ogg [ogg]"
 var/input = json_encode(list("sample.wav", "missing.ogg", "invalid.ogg", "sample.wav"))
 var/list/result = json_decode(call_ext(lib, "sound_len_list")(input))
 var/list/successes = result["successes"]
 var/list/errors = result["errors"]
 var/success = successes["sample.wav"]
 var/error = errors["missing.ogg"]
 var/invalid_list = errors["invalid.ogg"]
 world.log << "success [success] [successes.len]"
 world.log << "error [error] [errors.len]"
 world.log << "invalid list [invalid_list]"
 del(world)
DM
"$dm" sound.dme > compiler.log 2>&1 || { cat compiler.log; exit 1; }
timeout 60 "$dd" sound.dmb -trusted -close -once -logself > /dev/null 2>&1
sed -n '/^Welcome BYOND!/,$p' sound.log | tail -n +2 > byond.out
timeout 60 "$here/server/target/release/dmrun" run sound.dme --headless --fast --ticks 5000 2> dmrun.err | sed -n 's/^\[world\.log\] //p' > dmrun.out
diff -u byond.out dmrun.out
echo 'PASS rust-g sound differential'
