#!/usr/bin/env bash
# The old positional form silently moved every service using /opt/dmrun/dmrun.
# Keep this entry point, but require the destination and an explicit operation.
set -euo pipefail
if [[ "$#" == 0 || "$1" != -* ]]; then
    echo 'Shared activation disabled. Use --root DIR --role game|hub|verify --instance NAME stage ... then activate TAG. See docs/role-release.md.' >&2
    exit 2
fi
exec python3 -I "$(dirname -- "$0")/role-release.py" "$@"
