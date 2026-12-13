#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXT_ID="dmrun.vscode-dmrun-0.1.0"
MODE="symlink"
TARGET="auto"

usage() {
  cat <<'EOF'
Usage: install-local.sh [--editor auto|vscode|cursor|vscodium|windsurf|all] [--copy]

Builds dist/extension.js (if needed) and installs vscode-dmrun into local IDE extension directories.
  --editor <name>  Target editor (default: auto — installs into every detected editor dir, or ~/.vscode/extensions)
  --copy           Copy files instead of creating a symlink (useful on filesystems without symlinks)
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --editor)
      TARGET="${2:-}"
      shift 2
      ;;
    --copy)
      MODE="copy"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ ! -f "${SCRIPT_DIR}/dist/extension.js" ]]; then
  echo "Building dist/extension.js..."
  node "${SCRIPT_DIR}/build.mjs"
fi

declare -a DESTS=()

add_dest() {
  local dir="$1"
  DESTS+=("${dir}/${EXT_ID}")
}

case "${TARGET}" in
  vscode)
    add_dest "${HOME}/.vscode/extensions"
    ;;
  cursor)
    add_dest "${HOME}/.cursor/extensions"
    ;;
  vscodium)
    add_dest "${HOME}/.vscode-oss/extensions"
    ;;
  windsurf)
    add_dest "${HOME}/.windsurf/extensions"
    ;;
  all)
    add_dest "${HOME}/.vscode/extensions"
    add_dest "${HOME}/.cursor/extensions"
    add_dest "${HOME}/.vscode-oss/extensions"
    add_dest "${HOME}/.windsurf/extensions"
    ;;
  auto)
    for base in \
      "${HOME}/.vscode/extensions" \
      "${HOME}/.cursor/extensions" \
      "${HOME}/.vscode-oss/extensions" \
      "${HOME}/.windsurf/extensions"
    do
      if [[ -d "$(dirname "${base}")" ]]; then
        add_dest "${base}"
      fi
    done
    if [[ ${#DESTS[@]} -eq 0 ]]; then
      add_dest "${HOME}/.vscode/extensions"
    fi
    ;;
  *)
    echo "Unsupported --editor value: ${TARGET}" >&2
    exit 2
    ;;
esac

for dest in "${DESTS[@]}"; do
  mkdir -p "$(dirname "${dest}")"
  rm -rf "${dest}"
  if [[ "${MODE}" == "symlink" ]]; then
    ln -s "${SCRIPT_DIR}" "${dest}"
    echo "Linked ${dest} -> ${SCRIPT_DIR}"
  else
    mkdir -p "${dest}/dist" "${dest}/syntaxes"
    cp "${SCRIPT_DIR}/package.json" "${SCRIPT_DIR}/language-configuration.json" "${SCRIPT_DIR}/README.md" "${dest}/"
    cp "${SCRIPT_DIR}/syntaxes/dm.tmLanguage.json" "${dest}/syntaxes/"
    cp "${SCRIPT_DIR}/dist/extension.js" "${dest}/dist/"
    echo "Copied extension files to ${dest}"
  fi
done

echo "Done! Reload your IDE window (Developer: Reload Window) to activate DMRun."
