#!/usr/bin/env bash
# Failed commits stay pending even after the last savefile handle is deleted.
set -eu
dmrun=$(realpath "${1:-server/target/release/dmrun}")
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
cat > retry.dme <<'EOF'
/world/New()
    var/savefile/F = new("store/player.sav")
    F["role"] << "Janitor"
    text2file("block directory creation", "store")
    try
        F.Flush()
    catch
        world.log << "flush failed"
    del(F)
    fdel("store")
    sleep(1)
    shutdown()
EOF
"$dmrun" run retry.dme --headless --fast --ticks 20 >test.log 2>&1
grep -Fq '[world.log] flush failed' test.log
grep -Fq '"Janitor"' store/player.sav
echo 'PASS savefile retry after last handle closes'
