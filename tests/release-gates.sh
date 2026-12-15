#!/usr/bin/env bash
# Exercise failure paths without an SDK, secrets, network or edits to dist/.
set -euo pipefail
cd "$(dirname "$0")/.."
scratch=$(mktemp -d "${TMPDIR:-/tmp}/dmrun-gates.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

reject() {
    local reason=$1
    shift
    if "$@" >"$scratch/rejection.log" 2>&1 || ! grep -qF "$reason" "$scratch/rejection.log"; then
        cat "$scratch/rejection.log"
        echo "Expected gate rejection containing $reason" >&2
        exit 1
    fi
    echo "PASS blocked: $reason"
}

# Keep synthetic failures independent of previous local stock comparisons.
mkdir -p "$scratch/tools" "$scratch/tests/diff/out"
cp tools/release-check.sh "$scratch/tools/"
for fixture in tests/diff/icons/facings_rect.dmi tests/native/{equipment.dmi,garments.dmi,protocol-probe/beep.wav} \
    tests/savefile/stock-516.1689.{sav,export}; do
    mkdir -p "$scratch/${fixture%/*}"
    cp "$fixture" "$scratch/$fixture"
done
printf '/world/New()\n    shutdown()\n' > "$scratch/tests/diff/probe.dme"
unset DM DD RUST_G_LIB
reject 'provide DM, DD' bash "$scratch/tools/release-check.sh" stock-preflight
export DM=$BASH DD=$BASH RUST_G_LIB=$BASH
reject '32-bit x86 ELF shared library' bash "$scratch/tools/release-check.sh" stock-preflight
touch "$scratch/tests/diff/out/probe.byond.log"
reject 'oracle cache present' bash "$scratch/tools/release-check.sh" stock-preflight

# Copy only the launcher's committed output. A corrupt app.js must stop
# validation before it even gets to the remaining bundles.
mkdir -p "$scratch/client/dist"
cp -R client/{src,brand,index.html,tsconfig.json,build-native-shell.mjs,build-launcher-web.mjs,package.json} "$scratch/client/"
ln -s "$PWD/client/node_modules" "$scratch/client/node_modules"
ln -s "$PWD/studio" "$scratch/studio"
cp -R client/dist/launcher-web "$scratch/client/dist/"
echo '// stale bundle' >> "$scratch/client/dist/launcher-web/app.js"
reject 'stale or unexpected files in client/dist/launcher-web' bash "$scratch/tools/release-check.sh" assets

# Cargo can exit successfully after an --exact filter silently selects zero tests.
mkdir -p "$scratch/mock-bin" "$scratch/target/dev-fast"
cat > "$scratch/mock-bin/cargo" <<'EOF'
#!/usr/bin/env bash
if [[ $1 == test ]]; then echo 'test result: ok. 0 passed; 0 failed; 1 filtered out;'; fi
EOF
chmod +x "$scratch/mock-bin/cargo"
cp "$scratch/mock-bin/cargo" "$scratch/target/dev-fast/dmrun"
reject 'native WGSL validation test was not exercised' env PATH="$scratch/mock-bin:$PATH" \
    CARGO_TARGET_DIR="$scratch/target" DMRUN_PROFILE=dev-fast bash "$scratch/tools/release-check.sh" native
