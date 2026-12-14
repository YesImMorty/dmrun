#!/usr/bin/env bash
# Offline Linux x86_64 rehearsal, from a disposable checkout with cached Cargo deps:
#   unshare -Urn sh -ec 'ip link set lo up; bash tests/linux-update/check.sh'
# Needs the repository Rust toolchain, Python 3.11+, Node 22.6+ with TypeScript
# stripping, Bubblewrap with private PID namespaces, GNU coreutils, flock, tar,
# gzip, sha256sum and executable temporary storage. No GUI, live installer,
# signing secrets, account, SDK or public endpoint. Never installs system-wide.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ $(uname -sm) != 'Linux x86_64' || $(ip -o link | wc -l) != 1 || $(ip -o link | awk '{print $2}') != lo: ]]; then
    echo "Run this check in a Linux x86_64 network namespace with only lo." >&2
    exit 2
fi
umask 077
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
target=$(realpath -m "${CARGO_TARGET_DIR:-native-client/target}")
cargo build --manifest-path native-client/Cargo.toml --locked --offline --no-default-features \
    --profile dev-fast --target-dir "$target" --lib --bin dmrun-delta
rustc --edition=2024 tests/linux-update/driver.rs -o "$scratch/driver" \
    -L "dependency=$target/dev-fast/deps" --extern "dmrun_client=$target/dev-fast/libdmrun_client.rlib"
cp "$target/dev-fast/dmrun-delta" "$scratch/"
mkdir "$scratch/home"

# Desktop integration runs only against the disposable HOME. No host DBus,
# XDG or proxy variables. The checkout and system are mounted read-only.
env -i PATH="$PATH" HOME="$scratch/home" TMPDIR="$scratch" LANG=C \
    GSETTINGS_BACKEND=memory DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/no-session \
    DBUS_SYSTEM_BUS_ADDRESS=unix:path=/tmp/no-system \
    bwrap --die-with-parent --unshare-pid --ro-bind / / --proc /proc --dev /dev \
    --bind "$scratch" "$scratch" --chdir "$PWD" -- python3 -B tests/linux-update/check.py
