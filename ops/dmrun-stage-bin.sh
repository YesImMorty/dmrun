#!/usr/bin/env bash
# Atomically stage a new DMRun server binary for automatic round-end activation.
#
# Copies a verified `dmrun` binary into /opt/dmrun/releases/<tag>/dmrun and flips the
# /opt/dmrun/dmrun symlink atomically (preserving /opt/dmrun/previous for instant rollback).
# Running DMRun v0.1.13+ instances preserve argv[0] (/opt/dmrun/dmrun) on world.Reboot()
# via resolve_reboot_exe(), so the staged binary activates automatically at the end of
# the current round (or when idle if --auto-reboot-idle is enabled) with zero mid-round
# player interruption.
#
# Usage:
#   ops/dmrun-stage-bin.sh /path/to/new/dmrun [release-tag]
set -euo pipefail

NEW_BIN="${1:-}"
TAG="${2:-$(date +%Y%m%d-%H%M%S)}"
OPT_DIR="${DMRUN_OPT_DIR:-/opt/dmrun}"
LINK_PATH="${OPT_DIR}/dmrun"
PREV_LINK="${OPT_DIR}/previous"
REL_DIR="${OPT_DIR}/releases/${TAG}"
TARGET_BIN="${REL_DIR}/dmrun"

if [[ -z "$NEW_BIN" || ! -f "$NEW_BIN" ]]; then
  echo "Usage: $0 <path-to-dmrun-binary> [release-tag]" >&2
  exit 1
fi

chmod 0755 "$NEW_BIN"
# Strictly verify ELF interpreter + executable launch on this host before staging.
if command -v readelf >/dev/null 2>&1; then
  INTERP="$(readelf -l "$NEW_BIN" 2>/dev/null | sed -n 's/.*Requesting program interpreter: \(.*\)\].*/\1/p' | head -n 1)"
  if [[ -n "$INTERP" && ! -x "$INTERP" ]]; then
    echo "ABORT: ELF interpreter does not exist on this host: $INTERP" >&2
    exit 2
  fi
fi
HELP_OUT="$("$NEW_BIN" --help 2>&1 || true)"
if ! grep -q "usage: dmrun" <<<"$HELP_OUT"; then
  echo "ABORT: $NEW_BIN failed --help execution sanity check on this host" >&2
  ldd "$NEW_BIN" >&2 || true
  exit 2
fi
if ldd "$NEW_BIN" 2>&1 | grep -q "not found"; then
  echo "ABORT: missing shared library in $NEW_BIN" >&2
  ldd "$NEW_BIN" >&2
  exit 2
fi

mkdir -p "$REL_DIR"
install -m 0755 -o root -g root "$NEW_BIN" "${TARGET_BIN}.tmp"
mv -f "${TARGET_BIN}.tmp" "$TARGET_BIN"
if [[ -d "${OPT_DIR}/client" && ! -e "${REL_DIR}/client" ]]; then
  ln -sfn "${OPT_DIR}/client" "${REL_DIR}/client"
fi

OLD_TARGET=""
if [[ -L "$LINK_PATH" ]]; then
  OLD_TARGET="$(readlink -f "$LINK_PATH" || true)"
fi

if [[ -n "$OLD_TARGET" && "$OLD_TARGET" != "$TARGET_BIN" && -x "$OLD_TARGET" ]]; then
  ln -sfn "$OLD_TARGET" "$PREV_LINK"
fi

ln -sfn "$TARGET_BIN" "${LINK_PATH}.tmp"
mv -Tf "${LINK_PATH}.tmp" "$LINK_PATH"

echo "[dmrun-stage-bin] staged: ${LINK_PATH} -> ${TARGET_BIN}"
if [[ -n "$OLD_TARGET" ]]; then
  echo "[dmrun-stage-bin] rollback: ${PREV_LINK} -> ${OLD_TARGET}"
fi
echo "[dmrun-stage-bin] active round will automatically switch to ${TARGET_BIN} on next world.Reboot()."
