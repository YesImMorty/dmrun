#!/usr/bin/env bash
# Safe, atomic, layout-aware deployer for a DMRun web client directory (`DMRUN_CLIENT_DIR`).
#
# Prevents wrong-directory unpacking mistakes (e.g. extracting a flat `dist/` tarball into the
# client root and losing `index.html`, or double-nesting `dist/dist/`) by:
#   1. Auto-detecting tarball/directory layout (full client root, `dist/` subdir, or flat `dist`).
#   2. Validating required files (`index.html`, `dist/entry.js`, `dist/main.js`, `dist/auth.js`)
#      and rejecting nested `dist/dist/` BEFORE touching the live directory.
#   3. Preserving host-specific directories (`brand/`, `tracker/`, `node_modules/`, etc.).
#   4. Performing an atomic swap with `.prev` backup and an optional live HTTP 200 smoke check
#      with automatic rollback if any check fails.
set -euo pipefail

CLIENT_DIR="${DMRUN_CLIENT_DIR:-/opt/dmrun/client}"
TARBALL=""
SOURCE_DIR=""
VERIFY_URL=""
DRY_RUN=0
CURL_TIMEOUT=8

usage() {
    cat <<'EOF'
Usage: deploy-client-web.sh (--tarball FILE | --source-dir DIR) [OPTIONS]

Options:
  --client-dir DIR     Target DMRUN_CLIENT_DIR (default: $DMRUN_CLIENT_DIR or /opt/dmrun/client)
  --tarball FILE       Archive (.tar.gz / .tgz / .tar) containing built web client assets
  --source-dir DIR     Built web client directory (either full client root, dist/ parent, or flat dist/)
  --verify-url URL     Base URL to smoke-check after swap (checks /, /dist/entry.js, /dist/main.js, /dist/auth.js)
  --dry-run            Validate layout and integrity without modifying --client-dir
  -h, --help           Show this help message
EOF
}

log() {
    printf '[deploy-client-web] %s\n' "$*"
}

die() {
    printf '[deploy-client-web] ERROR: %s\n' "$*" >&2
    exit 1
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --client-dir)
            [[ $# -ge 2 ]] || die "--client-dir requires a value"
            CLIENT_DIR="$2"
            shift 2
            ;;
        --tarball)
            [[ $# -ge 2 ]] || die "--tarball requires a value"
            TARBALL="$2"
            shift 2
            ;;
        --source-dir)
            [[ $# -ge 2 ]] || die "--source-dir requires a value"
            SOURCE_DIR="$2"
            shift 2
            ;;
        --verify-url)
            [[ $# -ge 2 ]] || die "--verify-url requires a value"
            VERIFY_URL="$2"
            shift 2
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "Unknown option: $1 (use --help for usage)"
            ;;
    esac
done

if [[ -n "$TARBALL" && -n "$SOURCE_DIR" ]]; then
    die "Specify only one of --tarball or --source-dir"
fi
if [[ -z "$TARBALL" && -z "$SOURCE_DIR" ]]; then
    die "One of --tarball or --source-dir is required"
fi

CLIENT_DIR="${CLIENT_DIR%/}"
[[ -n "$CLIENT_DIR" && "$CLIENT_DIR" != "/" ]] || die "Refusing invalid --client-dir: '$CLIENT_DIR'"

if [[ -n "$TARBALL" ]]; then
    [[ -f "$TARBALL" ]] || die "Tarball not found: $TARBALL"
fi
if [[ -n "$SOURCE_DIR" ]]; then
    [[ -d "$SOURCE_DIR" ]] || die "Source directory not found: $SOURCE_DIR"
fi

is_valid_html() {
    local file="$1"
    [[ -s "$file" ]] && grep -qiE '<!doctype html|<html' "$file"
}

validate_dist_dir() {
    local dir="$1"
    [[ -d "$dir" ]] || die "Staged dist directory missing: $dir"
    if [[ -f "$dir/dist/entry.js" ]]; then
        die "Refusing double-nested dist/dist/entry.js inside staged dist directory"
    fi
    local req
    for req in entry.js main.js auth.js; do
        [[ -s "$dir/$req" ]] || die "Missing or empty required bundle file in dist/: $req"
    done
}

# Stage payload in a temporary directory first so failures never touch CLIENT_DIR.
STAGE_TMP="$(mktemp -d "${TMPDIR:-/tmp}/dmrun-web-stage.XXXXXX")"
LOCK_FD=""
LOCK_FILE=""
NEW_DIST=""
NEW_INDEX=""
cleanup() {
    rm -rf "$STAGE_TMP"
    if [[ -n "$NEW_DIST" && -e "$NEW_DIST" ]]; then
        rm -rf "$NEW_DIST"
    fi
    if [[ -n "$NEW_INDEX" && -e "$NEW_INDEX" ]]; then
        rm -f "$NEW_INDEX"
    fi
}
trap cleanup EXIT

if [[ -n "$TARBALL" ]]; then
    log "Extracting tarball $TARBALL into staging directory..."
    tar -xf "$TARBALL" -C "$STAGE_TMP"
    PAYLOAD_ROOT="$STAGE_TMP"
else
    log "Copying source directory $SOURCE_DIR into staging directory..."
    cp -a "$SOURCE_DIR/." "$STAGE_TMP/"
    PAYLOAD_ROOT="$STAGE_TMP"
fi

# Unwrap a single top-level wrapper folder (e.g. client/ or release-vX/) unless it is already `dist/`.
while true; do
    shopt -s nullglob dotglob
    entries=("$PAYLOAD_ROOT"/*)
    shopt -u nullglob dotglob
    if [[ ${#entries[@]} -eq 1 && -d "${entries[0]}" ]]; then
        base_name="$(basename -- "${entries[0]}")"
        if [[ "$base_name" != "dist" ]]; then
            PAYLOAD_ROOT="${entries[0]}"
            continue
        fi
    fi
    break
done

# Detect layout strictly:
#   full:        index.html + dist/entry.js
#   dist-subdir: dist/entry.js (no index.html)
#   flat-dist:   entry.js directly at payload root (no dist/entry.js)
LAYOUT=""
STAGED_DIST=""
STAGED_INDEX=""

if [[ -f "$PAYLOAD_ROOT/index.html" && -f "$PAYLOAD_ROOT/dist/entry.js" ]]; then
    LAYOUT="full"
    STAGED_DIST="$PAYLOAD_ROOT/dist"
    STAGED_INDEX="$PAYLOAD_ROOT/index.html"
elif [[ -f "$PAYLOAD_ROOT/dist/entry.js" ]]; then
    LAYOUT="dist-subdir"
    STAGED_DIST="$PAYLOAD_ROOT/dist"
elif [[ -f "$PAYLOAD_ROOT/entry.js" ]]; then
    LAYOUT="flat-dist"
    STAGED_DIST="$PAYLOAD_ROOT"
else
    die "Unrecognized web client payload layout in $PAYLOAD_ROOT (expected index.html + dist/entry.js, dist/entry.js, or flat entry.js)"
fi

log "Detected payload layout: $LAYOUT"
validate_dist_dir "$STAGED_DIST"

if [[ -n "$STAGED_INDEX" ]]; then
    is_valid_html "$STAGED_INDEX" || die "Staged index.html is empty or not valid HTML"
else
    [[ -d "$CLIENT_DIR" ]] || die "Target --client-dir $CLIENT_DIR does not exist and payload ($LAYOUT) does not include index.html"
    is_valid_html "$CLIENT_DIR/index.html" || die "Target $CLIENT_DIR/index.html is missing or invalid, and payload ($LAYOUT) does not include index.html"
fi

# Summarize verified bundle contents.
ENTRY_SHA="$(sha256sum "$STAGED_DIST/entry.js" | awk '{print $1}')"
MAIN_SHA="$(sha256sum "$STAGED_DIST/main.js" | awk '{print $1}')"
log "Verified staged dist (entry.js=${ENTRY_SHA:0:12} main.js=${MAIN_SHA:0:12})"

if [[ "$DRY_RUN" == "1" ]]; then
    log "Dry run succeeded (layout=$LAYOUT, target=$CLIENT_DIR). No files modified."
    exit 0
fi

mkdir -p "$CLIENT_DIR"

# Serialize deploys to the same CLIENT_DIR with flock when available.
LOCK_FILE="${CLIENT_DIR}.deploy.lock"
if command -v flock >/dev/null 2>&1; then
    exec 9>"$LOCK_FILE"
    flock -x 9
fi

# Prepare same-filesystem staging copies so swaps are atomic.
NEW_DIST="$CLIENT_DIR/.dist.new.$$"
rm -rf "$NEW_DIST"
mkdir -p "$NEW_DIST"
cp -a "$STAGED_DIST/." "$NEW_DIST/"
validate_dist_dir "$NEW_DIST"

if [[ -n "$STAGED_INDEX" ]]; then
    NEW_INDEX="$CLIENT_DIR/.index.html.new.$$"
    cp -a "$STAGED_INDEX" "$NEW_INDEX"
    is_valid_html "$NEW_INDEX" || die "Failed to stage index.html on target filesystem"
fi

PREV_DIST="$CLIENT_DIR/dist.prev"
PREV_INDEX="$CLIENT_DIR/index.html.prev"
SWAPPED_DIST=0
SWAPPED_INDEX=0
HAD_OLD_DIST=0
HAD_OLD_INDEX=0

supports_mv_exchange() {
    mv --help 2>&1 | grep -q -- '--exchange'
}

rollback() {
    log "ROLLING BACK changes in $CLIENT_DIR..."
    if [[ "$SWAPPED_DIST" == "1" ]]; then
        if [[ "$HAD_OLD_DIST" == "1" && -d "$PREV_DIST" ]]; then
            if supports_mv_exchange && [[ -d "$CLIENT_DIR/dist" ]]; then
                mv -T --exchange "$CLIENT_DIR/dist" "$PREV_DIST" && rm -rf "$PREV_DIST"
            else
                rm -rf "$CLIENT_DIR/dist"
                mv -T "$PREV_DIST" "$CLIENT_DIR/dist"
            fi
        else
            rm -rf "$CLIENT_DIR/dist"
        fi
    fi
    if [[ "$SWAPPED_INDEX" == "1" ]]; then
        if [[ "$HAD_OLD_INDEX" == "1" && -f "$PREV_INDEX" ]]; then
            mv -f "$PREV_INDEX" "$CLIENT_DIR/index.html"
        else
            rm -f "$CLIENT_DIR/index.html"
        fi
    fi
    log "Rollback complete."
}

# Swap dist/ atomically.
rm -rf "$PREV_DIST"
if [[ -d "$CLIENT_DIR/dist" ]]; then
    HAD_OLD_DIST=1
    if supports_mv_exchange; then
        mv -T --exchange "$CLIENT_DIR/dist" "$NEW_DIST"
        mv -T "$NEW_DIST" "$PREV_DIST"
        NEW_DIST=""
    else
        mv -T "$CLIENT_DIR/dist" "$PREV_DIST"
        mv -T "$NEW_DIST" "$CLIENT_DIR/dist"
        NEW_DIST=""
    fi
else
    mv -T "$NEW_DIST" "$CLIENT_DIR/dist"
    NEW_DIST=""
fi
SWAPPED_DIST=1

# Swap index.html atomically when included (Layout A).
if [[ -n "$NEW_INDEX" ]]; then
    rm -f "$PREV_INDEX"
    if [[ -f "$CLIENT_DIR/index.html" ]]; then
        HAD_OLD_INDEX=1
        cp -a "$CLIENT_DIR/index.html" "$PREV_INDEX"
    fi
    mv -f "$NEW_INDEX" "$CLIENT_DIR/index.html"
    NEW_INDEX=""
    SWAPPED_INDEX=1
fi

# Post-swap local integrity verification.
verify_local() {
    is_valid_html "$CLIENT_DIR/index.html" || {
        printf 'Local check failed: %s/index.html missing or invalid\n' "$CLIENT_DIR" >&2
        return 1
    }
    local req
    for req in entry.js main.js auth.js; do
        [[ -s "$CLIENT_DIR/dist/$req" ]] || {
            printf 'Local check failed: %s/dist/%s missing or empty\n' "$CLIENT_DIR" "$req" >&2
            return 1
        }
    done
    if [[ -f "$CLIENT_DIR/dist/dist/entry.js" ]]; then
        printf 'Local check failed: double-nested dist/dist/entry.js detected\n' >&2
        return 1
    fi
}

verify_http() {
    local base="${VERIFY_URL%/}"
    command -v curl >/dev/null 2>&1 || {
        printf 'HTTP verify requested (--verify-url) but curl is not installed\n' >&2
        return 1
    }
    local attempt body code route
    for route in "/" "/dist/entry.js" "/dist/main.js" "/dist/auth.js"; do
        local ok=0
        for attempt in 1 2 3; do
            body="$(mktemp "$STAGE_TMP/http-body.XXXXXX")"
            code="$(curl -sS --max-time "$CURL_TIMEOUT" -o "$body" -w '%{http_code}' \
                -H 'Cache-Control: no-cache' "${base}${route}" || echo '000')"
            if [[ "$code" == "200" && -s "$body" ]]; then
                if [[ "$route" == "/" ]]; then
                    if grep -qiE '<!doctype html|<html' "$body"; then
                        ok=1
                        rm -f "$body"
                        break
                    fi
                else
                    ok=1
                    rm -f "$body"
                    break
                fi
            fi
            rm -f "$body"
            sleep 1
        done
        if [[ "$ok" != "1" ]]; then
            printf 'HTTP smoke check failed for %s%s (last HTTP status: %s)\n' "$base" "$route" "$code" >&2
            return 1
        fi
    done
    log "Live HTTP smoke checks passed (200 OK on /, /dist/entry.js, /dist/main.js, /dist/auth.js)"
}

if ! verify_local; then
    rollback
    die "Post-swap local verification failed; rolled back to previous bundle"
fi

if [[ -n "$VERIFY_URL" ]]; then
    if ! verify_http; then
        rollback
        die "Post-swap live HTTP verification failed for $VERIFY_URL; rolled back to previous bundle"
    fi
fi

if [[ -f "$CLIENT_DIR/entry.js" ]]; then
    log "WARNING: stray root-level $CLIENT_DIR/entry.js exists from an earlier manual extract (harmless, served bundle is $CLIENT_DIR/dist/entry.js)"
fi

log "Deployment complete: layout=$LAYOUT target=$CLIENT_DIR entry.js=${ENTRY_SHA:0:12} backup=${PREV_DIST}"
