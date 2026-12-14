#!/usr/bin/env bash
# ==============================================================================
# DMRun Release Binary & Manifest Mirror Sync (`ops/sync-dmrun-releases.sh`)
# ==============================================================================
# Pulls the latest release manifest & installer binaries from:
#   1) https://dmrun.org/api/v1/releases + https://dmrun.org/releases/<file>
#   2) OR GitHub Releases API (supports private repos when GITHUB_TOKEN is set)
#
# Verifies every SHA-256 checksum atomically before publishing to:
#   - /var/www/dmrun-mirror/releases/<file>
#   - /var/www/dmrun-mirror/api/v1/releases      (rewritten to local CN VPS URLs)
#   - /var/www/dmrun-mirror/releases/latest.json (alias of rewritten manifest)
#   - /var/www/dmrun-mirror/releases/SHA256SUMS
#
# Usage:
#   bash ops/sync-dmrun-releases.sh
#   GITHUB_TOKEN=ghp_... bash ops/sync-dmrun-releases.sh --source github
#   bash ops/sync-dmrun-releases.sh --mirror-root /var/www/dmrun-mirror --prune
# ==============================================================================

set -euo pipefail

MIRROR_ROOT="${MIRROR_ROOT:-/var/www/dmrun-mirror}"
UPSTREAM_HUB_ORIGIN="${UPSTREAM_HUB_ORIGIN:-https://dmrun.org}"
MIRROR_ORIGIN="${MIRROR_ORIGIN:-https://mirror.example.org}"
GITHUB_REPO="${GITHUB_REPO:-sernseek/dmrun}"
GITHUB_TAG="${GITHUB_TAG:-latest}"
GITHUB_TOKEN="${GITHUB_TOKEN:-}"
MIRROR_SYNC_SECRET="${MIRROR_SYNC_SECRET:-}"
SYNC_SOURCE="${SYNC_SOURCE:-auto}" # auto | hub | github
SYNC_JOBS="${SYNC_JOBS:-4}"
CURL_CONNECT_TIMEOUT="${CURL_CONNECT_TIMEOUT:-15}"
CURL_MAX_TIME="${CURL_MAX_TIME:-600}"
PRUNE_OLD="${PRUNE_OLD:-0}"
KEEP_HISTORY="${KEEP_HISTORY:-5}"
DRY_RUN="${DRY_RUN:-0}"
REQUIRE_CHECKSUM="${REQUIRE_CHECKSUM:-1}"
SYNC_WEB="${SYNC_WEB:-1}"

usage() {
  cat <<'EOF'
Usage: sync-dmrun-releases.sh [options]

Options:
  --mirror-root <dir>     Target mirror root (default: /var/www/dmrun-mirror)
  --upstream <url>        Upstream Global Hub origin (default: https://dmrun.org)
  --mirror-origin <url>   Public mirror origin (default: https://mirror.example.org)
  --source <mode>         Sync source: auto | hub | github (default: auto)
  --github-repo <o/r>     GitHub repo for --source github/auto fallback (default: sernseek/dmrun)
  --github-tag <tag>      GitHub release tag or 'latest' (default: latest)
  --jobs <N>              Parallel download workers, integer 1..16 (default: 4)
  --require-checksum      Fail if an artifact has no upstream SHA-256 digest (default)
  --allow-missing-checksum Allow syncing artifacts without an upstream SHA-256 digest
  --prune                 Remove stale binaries in releases/ not in the latest manifest (and old v* history dirs)
  --keep-history <N>      Number of recent releases to mirror under releases/<tag>/ (default: 5, 0 to disable)
  --sync-web              Sync Web Launcher static assets into <mirror-root>/web/ (default)
  --no-sync-web           Skip syncing Web Launcher static assets
  --dry-run               Fetch manifest & print planned downloads without writing files
  -h, --help              Show this help message

Environment variables:
  MIRROR_ROOT, UPSTREAM_HUB_ORIGIN, MIRROR_ORIGIN, GITHUB_REPO, GITHUB_TAG,
  GITHUB_TOKEN (enables private GitHub Releases API downloads), SYNC_SOURCE,
  SYNC_JOBS, CURL_CONNECT_TIMEOUT, CURL_MAX_TIME, PRUNE_OLD, REQUIRE_CHECKSUM,
  HTTP_PROXY, HTTPS_PROXY, ALL_PROXY, NO_PROXY.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --mirror-root)
      [[ $# -ge 2 ]] || { echo "[sync] ERROR: --mirror-root requires a path" >&2; exit 2; }
      MIRROR_ROOT="$2"
      shift 2
      ;;
    --upstream)
      [[ $# -ge 2 ]] || { echo "[sync] ERROR: --upstream requires a URL" >&2; exit 2; }
      UPSTREAM_HUB_ORIGIN="$2"
      shift 2
      ;;
    --mirror-origin)
      [[ $# -ge 2 ]] || { echo "[sync] ERROR: --mirror-origin requires a URL" >&2; exit 2; }
      MIRROR_ORIGIN="$2"
      shift 2
      ;;
    --source)
      [[ $# -ge 2 ]] || { echo "[sync] ERROR: --source requires auto|hub|github" >&2; exit 2; }
      SYNC_SOURCE="$2"
      shift 2
      ;;
    --github-repo)
      [[ $# -ge 2 ]] || { echo "[sync] ERROR: --github-repo requires owner/repo" >&2; exit 2; }
      GITHUB_REPO="$2"
      shift 2
      ;;
    --github-tag)
      [[ $# -ge 2 ]] || { echo "[sync] ERROR: --github-tag requires a tag" >&2; exit 2; }
      GITHUB_TAG="$2"
      shift 2
      ;;
    --jobs)
      [[ $# -ge 2 ]] || { echo "[sync] ERROR: --jobs requires an integer (1..16)" >&2; exit 2; }
      SYNC_JOBS="$2"
      shift 2
      ;;
    --require-checksum)
      REQUIRE_CHECKSUM=1
      shift
      ;;
    --allow-missing-checksum)
      REQUIRE_CHECKSUM=0
      shift
      ;;
    --prune)
      PRUNE_OLD=1
      shift
      ;;
    --keep-history)
      [[ $# -ge 2 ]] || { echo "[sync] ERROR: --keep-history requires an integer (0..10)" >&2; exit 2; }
      KEEP_HISTORY="$2"
      shift 2
      ;;
    --sync-web)
      SYNC_WEB=1
      shift
      ;;
    --no-sync-web)
      SYNC_WEB=0
      shift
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
      echo "[sync] ERROR: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$SYNC_SOURCE" in
  auto|hub|github) ;;
  *)
    echo "[sync] ERROR: invalid --source '$SYNC_SOURCE' (expected auto, hub, or github)" >&2
    exit 2
    ;;
esac

if ! [[ "$SYNC_JOBS" =~ ^[1-9][0-9]*$ ]] || (( 10#$SYNC_JOBS < 1 || 10#$SYNC_JOBS > 16 )); then
  echo "[sync] ERROR: invalid --jobs '${SYNC_JOBS}' (expected integer 1..16)" >&2
  exit 2
fi
SYNC_JOBS=$((10#$SYNC_JOBS))

if ! [[ "$KEEP_HISTORY" =~ ^[0-9]+$ ]] || (( 10#$KEEP_HISTORY > 10 )); then
  echo "[sync] ERROR: invalid --keep-history '${KEEP_HISTORY}' (expected integer 0..10)" >&2
  exit 2
fi
KEEP_HISTORY=$((10#$KEEP_HISTORY))

for bin in curl python3; do
  if ! command -v "$bin" >/dev/null 2>&1; then
    echo "[sync] ERROR: required dependency '$bin' not found in PATH" >&2
    exit 1
  fi
done

UPSTREAM_HUB_ORIGIN="${UPSTREAM_HUB_ORIGIN%/}"
MIRROR_ORIGIN="${MIRROR_ORIGIN%/}"
RELEASES_DIR="${MIRROR_ROOT}/releases"
API_V1_DIR="${MIRROR_ROOT}/api/v1"

if [[ "$DRY_RUN" != "1" ]]; then
  mkdir -p "$RELEASES_DIR" "$API_V1_DIR"
fi

if [[ "$DRY_RUN" != "1" ]] && command -v flock >/dev/null 2>&1; then
  LOCK_FILE="${MIRROR_ROOT}/.sync.lock"
  exec 9>"$LOCK_FILE"
  if ! flock -n 9; then
    echo "[sync] another release sync is already running (${LOCK_FILE}); exiting cleanly"
    exit 0
  fi
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/dmrun-release-sync.XXXXXX")"
cleanup() {
  rm -rf "$WORK_DIR"
  if [[ -d "$RELEASES_DIR" ]]; then
    find "$RELEASES_DIR" -maxdepth 1 -type f -name ".*.tmp.$$" -delete 2>/dev/null || true
  fi
  if [[ -d "$API_V1_DIR" ]]; then
    find "$API_V1_DIR" -maxdepth 1 -type f -name ".*.tmp.$$" -delete 2>/dev/null || true
  fi
}
trap cleanup EXIT

log() {
  printf '[sync] %s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*"
}

file_sha256() {
  python3 - "$1" <<'PY'
import hashlib, sys
h = hashlib.sha256()
with open(sys.argv[1], "rb") as f:
    for chunk in iter(lambda: f.read(1024 * 1024), b""):
        h.update(chunk)
print(h.hexdigest())
PY
}

file_size_bytes() {
  python3 - "$1" <<'PY'
import os, sys
print(os.path.getsize(sys.argv[1]))
PY
}

is_safe_filename() {
  local name="$1"
  [[ "$name" =~ ^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$ ]] && [[ "$name" != *".."* ]]
}

is_safe_tag() {
  local tag="$1"
  [[ "$tag" =~ ^v?[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9._-]{1,32})?$ ]] && [[ "$tag" != *".."* ]]
}

# Fetch a release manifest from UPSTREAM_HUB_ORIGIN/api/v1/releases
fetch_hub_manifest() {
  local out_file="$1"
  local url="${UPSTREAM_HUB_ORIGIN}/api/v1/releases?prefer=global"
  local -a headers=(
    -H "Accept: application/json"
    -H "User-Agent: dmrun-cn-mirror-sync/1.0"
  )
  if [[ -n "$MIRROR_SYNC_SECRET" ]]; then
    url="${url}&fresh=1"
    headers+=(-H "X-DMRun-Mirror-Secret: ${MIRROR_SYNC_SECRET}")
  fi
  log "fetching manifest from Hub: ${url}"
  curl --fail --silent --show-error --location \
    --retry 3 --retry-delay 2 \
    --connect-timeout "$CURL_CONNECT_TIMEOUT" \
    --max-time 30 \
    "${headers[@]}" \
    -o "$out_file" \
    "$url"
}

# Fetch a release manifest from GitHub Releases API (supports private repos via GITHUB_TOKEN)
fetch_github_release() {
  local out_file="$1"
  local api_url
  if [[ "$GITHUB_TAG" == "latest" ]]; then
    api_url="https://api.github.com/repos/${GITHUB_REPO}/releases/latest"
  else
    api_url="https://api.github.com/repos/${GITHUB_REPO}/releases/tags/${GITHUB_TAG}"
  fi
  log "fetching release metadata from GitHub API: ${api_url}"
  local -a headers=(
    -H "Accept: application/vnd.github+json"
    -H "User-Agent: dmrun-cn-mirror-sync/1.0"
  )
  if [[ -n "$GITHUB_TOKEN" ]]; then
    headers+=(-H "Authorization: Bearer ${GITHUB_TOKEN}")
  fi
  curl --fail --silent --show-error --location \
    --retry 3 --retry-delay 2 \
    --connect-timeout "$CURL_CONNECT_TIMEOUT" \
    --max-time 30 \
    "${headers[@]}" \
    -o "$out_file" \
    "$api_url"
}

# Download a binary either from Hub CDN or GitHub Releases API (never leaking GITHUB_TOKEN across 302!)
download_artifact() {
  local source_kind="$1"
  local download_url="$2"
  local dest_tmp="$3"
  local artifact_name="${4:-$(basename "$dest_tmp")}"

  if [[ "$source_kind" == "github" && -n "$GITHUB_TOKEN" ]]; then
    local header_file="${WORK_DIR}/gh-redirect-${artifact_name}.headers"
    local http_code
    rm -f "$header_file"
    http_code="$(curl --silent --show-error \
      --connect-timeout "$CURL_CONNECT_TIMEOUT" \
      --max-time 60 \
      -H "Accept: application/octet-stream" \
      -H "Authorization: Bearer ${GITHUB_TOKEN}" \
      -H "User-Agent: dmrun-cn-mirror-sync/1.0" \
      -D "$header_file" \
      -o "$dest_tmp" \
      -w '%{http_code}' \
      "$download_url")"
    if [[ "$http_code" =~ ^30[12378]$ ]]; then
      local signed_url
      signed_url="$(awk 'tolower($1)=="location:"{sub(/^[^:]+:[[:space:]]*/, ""); sub(/\r$/, ""); print; exit}' "$header_file")"
      rm -f "$header_file"
      if [[ -z "$signed_url" ]]; then
        echo "[sync] ERROR: GitHub asset API returned HTTP ${http_code} without Location header" >&2
        return 1
      fi
      rm -f "$dest_tmp"
      curl --fail --silent --show-error --location \
        --retry 3 --retry-delay 2 \
        --connect-timeout "$CURL_CONNECT_TIMEOUT" \
        --max-time "$CURL_MAX_TIME" \
        -H "User-Agent: dmrun-cn-mirror-sync/1.0" \
        -o "$dest_tmp" \
        "$signed_url"
      return 0
    elif [[ "$http_code" == "200" ]]; then
      rm -f "$header_file"
      return 0
    else
      rm -f "$header_file"
      echo "[sync] ERROR: GitHub asset download returned HTTP ${http_code} for ${download_url}" >&2
      return 1
    fi
  fi

  curl --fail --silent --show-error --location \
    --retry 3 --retry-delay 2 \
    --connect-timeout "$CURL_CONNECT_TIMEOUT" \
    --max-time "$CURL_MAX_TIME" \
    -H "User-Agent: dmrun-cn-mirror-sync/1.0" \
    -o "$dest_tmp" \
    "$download_url"
}

RAW_MANIFEST="${WORK_DIR}/upstream-raw.json"
NORMALIZED_PLAN="${WORK_DIR}/sync-plan.json"
ACTIVE_SOURCE=""

if [[ "$SYNC_SOURCE" == "github" ]]; then
  fetch_github_release "$RAW_MANIFEST"
  ACTIVE_SOURCE="github"
elif [[ "$SYNC_SOURCE" == "hub" ]]; then
  fetch_hub_manifest "$RAW_MANIFEST"
  ACTIVE_SOURCE="hub"
else
  if fetch_hub_manifest "$RAW_MANIFEST"; then
    ACTIVE_SOURCE="hub"
  elif [[ -n "$GITHUB_TOKEN" || "$SYNC_SOURCE" == "auto" ]]; then
    log "upstream Hub manifest fetch failed; falling back to GitHub Releases API (${GITHUB_REPO})"
    fetch_github_release "$RAW_MANIFEST"
    ACTIVE_SOURCE="github"
  else
    echo "[sync] ERROR: failed to fetch release manifest from ${UPSTREAM_HUB_ORIGIN}" >&2
    exit 1
  fi
fi

# Parse upstream Hub manifest OR GitHub Releases API payload into a canonical sync plan.
python3 - "$ACTIVE_SOURCE" "$RAW_MANIFEST" "$NORMALIZED_PLAN" "$UPSTREAM_HUB_ORIGIN" "$MIRROR_ORIGIN" "$KEEP_HISTORY" <<'PY'
import json
import os
import re
import sys
import urllib.parse
import urllib.request

source_kind, raw_path, plan_path, global_origin, cn_origin, keep_history_s = sys.argv[1:7]
keep_history = max(0, min(10, int(keep_history_s)))
gh_token = os.environ.get("GITHUB_TOKEN", "").strip()

SAFE_NAME_RE = re.compile(r"^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$")
SAFE_TAG_RE = re.compile(r"^v?\d+\.\d+\.\d+(?:-[a-zA-Z0-9._-]{1,32})?$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$", re.IGNORECASE)

def is_safe_name(name: str) -> bool:
    return bool(SAFE_NAME_RE.match(name)) and ".." not in name

def is_safe_tag(tag: str) -> bool:
    return bool(SAFE_TAG_RE.match(tag)) and ".." not in tag and "/" not in tag

def is_aux(name: str) -> bool:
    low = name.lower()
    return (
        low.endswith((".sha256", ".sha256sum", ".sig", ".asc", ".dmrpatch", ".dmrpatch.json"))
        or low in ("sha256sums", "sha256sums.txt", "checksums.txt", "latest.json", "deltas.json")
    )

def parse_sha256_field(raw) -> str:
    if not isinstance(raw, str):
        return ""
    s = raw.strip()
    if s.lower().startswith("sha256:"):
        s = s[7:].strip()
    return s.lower() if SHA256_RE.match(s) else ""

def parse_checksums_text(text: str, fallback_name: str = "") -> dict:
    out = {}
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        m = re.match(r"^([0-9a-fA-F]{64})\s+\*?(.+)$", line)
        if m:
            digest = m.group(1).lower()
            base = os.path.basename(m.group(2).strip().replace("\\", "/"))
            if is_safe_name(base):
                out[base] = digest
        elif fallback_name and SHA256_RE.match(line):
            out[fallback_name] = line.lower()
    return out

def infer_meta(filename: str) -> dict:
    low = filename.lower()
    arch = "arm64" if ("arm64" in low or "aarch64" in low) else ("x86" if ("i686" in low or "win32" in low) else "x86_64")
    if low.endswith(".exe"):
        return dict(id=f"windows-setup-{arch}", platform="windows", arch=arch, format="exe",
                    label="Windows Installer (.exe)", label_zh="Windows 一键安装程序 (.exe)")
    if low.endswith(".msi"):
        return dict(id=f"windows-msi-{arch}", platform="windows", arch=arch, format="msi",
                    label="Windows MSI Installer (.msi)", label_zh="Windows MSI 安装包 (.msi)")
    if low.endswith(".zip") and ("win" in low or "windows" in low):
        return dict(id=f"windows-portable-{arch}", platform="windows", arch=arch, format="zip",
                    label="Windows Portable (.zip)", label_zh="Windows 绿色便携版 (.zip)")
    if low.endswith(".run"):
        return dict(id=f"linux-installer-{arch}", platform="linux", arch=arch, format="run",
                    label="Linux Universal Installer (.run)", label_zh="Linux 通用一键安装程序 (.run)")
    if low.endswith(".deb"):
        return dict(id=f"linux-deb-{'amd64' if arch == 'x86_64' else arch}", platform="linux", arch=arch, format="deb",
                    label="Debian / Ubuntu (.deb)", label_zh="Debian / Ubuntu 安装包 (.deb)")
    if low.endswith(".rpm"):
        return dict(id=f"linux-rpm-{arch}", platform="linux", arch=arch, format="rpm",
                    label="Fedora / RHEL / openSUSE (.rpm)", label_zh="Fedora / RHEL 安装包 (.rpm)")
    if low.endswith(".appimage"):
        return dict(id=f"linux-appimage-{arch}", platform="linux", arch=arch, format="AppImage",
                    label="Linux AppImage (.AppImage)", label_zh="Linux 便携镜像 (.AppImage)")
    if low.endswith((".dmg", ".pkg")):
        fmt = "dmg" if low.endswith(".dmg") else "pkg"
        return dict(id=f"macos-{fmt}-{arch}", platform="macos", arch=arch, format=fmt,
                    label=f"macOS Installer (.{fmt})", label_zh=f"macOS 安装包 (.{fmt})")
    if low.endswith((".tar.gz", ".tgz")):
        plat = "macos" if ("darwin" in low or "macos" in low) else ("windows" if "win" in low else "linux")
        is_srv = "server" in low or low.startswith("dmrun-linux")
        return dict(id=f"{plat}-tar-{arch}", platform=plat, arch=arch, format="tar.gz",
                    label="Linux Server Archive (.tar.gz)" if is_srv else "Linux Portable Archive (.tar.gz)",
                    label_zh="Linux 服务端压缩包 (.tar.gz)" if is_srv else "Linux 便携压缩包 (.tar.gz)")
    plat = "windows" if "win" in low else ("macos" if ("darwin" in low or "macos" in low) else ("linux" if "linux" in low else "other"))
    fmt = filename.rsplit(".", 1)[-1] if "." in filename else "bin"
    return dict(id=re.sub(r"[^a-z0-9._-]+", "-", low), platform=plat, arch=arch, format=fmt,
                label=filename, label_zh=filename)

def fetch_github_text_asset(asset: dict) -> str:
    url = asset.get("url") if gh_token else asset.get("browser_download_url")
    if not url:
        return ""
    class NoAuthRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            new_req = super().redirect_request(req, fp, code, msg, headers, newurl)
            if new_req is not None:
                new_req.remove_header("Authorization")
            return new_req
    opener = urllib.request.build_opener(NoAuthRedirect())
    req = urllib.request.Request(url, headers={
        "Accept": "application/octet-stream" if gh_token else "*/*",
        "User-Agent": "dmrun-cn-mirror-sync/1.0",
        **({"Authorization": f"Bearer {gh_token}"} if gh_token else {}),
    })
    try:
        with opener.open(req, timeout=20) as resp:
            return resp.read(65536).decode("utf-8", errors="replace")
    except Exception:
        return ""

with open(raw_path, "r", encoding="utf-8") as f:
    raw = json.load(f)

if not isinstance(raw, dict):
    raise SystemExit("Upstream JSON must be an object")

artifacts = []
deltas = []
signature = None

def parse_signature_obj(raw_sig):
    if not isinstance(raw_sig, dict):
        return None
    alg = raw_sig.get("alg")
    schema = raw_sig.get("schema")
    iss = raw_sig.get("iss")
    kid = raw_sig.get("kid")
    sig = raw_sig.get("sig")
    if (
        alg != "Ed25519"
        or schema != "dmrrel1"
        or not isinstance(iss, str) or not iss.strip()
        or not isinstance(kid, str) or not kid.strip()
        or not isinstance(sig, str) or not sig.strip()
    ):
        return None
    return {
        "alg": alg,
        "schema": schema,
        "iss": iss,
        "kid": kid,
        "sig": sig,
    }

def platform_key_for_delta(entry: dict, filename: str) -> str:
    pk = str(entry.get("platform_key") or "").strip().lower()
    if pk in ("windows-x86_64", "linux-x86_64", "macos-x86_64", "macos-arm64"):
        return pk
    plat = str(entry.get("platform") or "").strip().lower()
    arch = str(entry.get("arch") or "").strip().lower()
    low = filename.lower()
    if not plat:
        plat = "windows" if "win" in low else ("macos" if ("darwin" in low or "macos" in low) else "linux")
    if not arch:
        arch = "arm64" if ("arm64" in low or "aarch64" in low) else "x86_64"
    return f"{plat}-{arch}"

if source_kind == "github":
    tag = str(raw.get("tag_name") or "").strip() or "v0.1.0"
    version = re.sub(r"^v(?=\d)", "", tag, flags=re.IGNORECASE)
    published_at = str(raw.get("published_at") or raw.get("created_at") or "").strip()
    release_notes = str(raw.get("body") or "")
    raw_assets = [a for a in (raw.get("assets") or []) if isinstance(a, dict) and is_safe_name(str(a.get("name") or "").strip())]
    asset_by_name = {str(a["name"]).strip(): a for a in raw_assets}
    digest_map = {}
    for a in raw_assets:
        nm = str(a["name"]).strip()
        if nm.lower() in ("sha256sums", "sha256sums.txt", "checksums.txt"):
            digest_map.update(parse_checksums_text(fetch_github_text_asset(a)))
    seen_artifacts = set()
    for a in raw_assets:
        nm = str(a["name"]).strip()
        if is_aux(nm) or nm in seen_artifacts:
            continue
        seen_artifacts.add(nm)
        sha = parse_sha256_field(a.get("digest")) or digest_map.get(nm, "")
        if not sha:
            sidecar = next((x for x in raw_assets if str(x["name"]).strip() == f"{nm}.sha256"), None)
            if sidecar:
                sha = parse_checksums_text(fetch_github_text_asset(sidecar), nm).get(nm, "")
        meta = infer_meta(nm)
        dl_url = str(a.get("url") if gh_token else a.get("browser_download_url") or "").strip()
        if not dl_url:
            continue
        artifacts.append({
            **meta,
            "filename": nm,
            "sha256": sha,
            "size_bytes": int(a.get("size") or 0),
            "download_url": dl_url,
        })
    # Collect incremental delta manifests from deltas.json or *.dmrpatch.json sidecars
    seen_deltas = set()
    raw_delta_entries = []
    if "deltas.json" in asset_by_name:
        try:
            dj = json.loads(fetch_github_text_asset(asset_by_name["deltas.json"]) or "{}")
            if isinstance(dj, dict):
                raw_delta_entries.extend(dj.get("deltas") or [])
                for pk, pval in (dj.get("platforms") or {}).items():
                    if isinstance(pval, dict):
                        for d in (pval.get("deltas") or []):
                            if isinstance(d, dict):
                                raw_delta_entries.append({**d, "platform_key": pk})
        except Exception:
            pass
    for nm, a in asset_by_name.items():
        if nm.lower().endswith(".dmrpatch.json"):
            try:
                dj = json.loads(fetch_github_text_asset(a) or "{}")
                if isinstance(dj, dict):
                    raw_delta_entries.append(dj)
            except Exception:
                pass
    for d in raw_delta_entries:
        if not isinstance(d, dict):
            continue
        fn = os.path.basename(str(d.get("filename") or d.get("url") or "").strip())
        if not is_safe_name(fn) or not fn.lower().endswith(".dmrpatch") or fn not in asset_by_name:
            continue
        if fn in seen_deltas:
            continue
        seen_deltas.add(fn)
        a = asset_by_name[fn]
        dl_url = str(a.get("url") if gh_token else a.get("browser_download_url") or "").strip()
        if not dl_url:
            continue
        psha = parse_sha256_field(d.get("patch_sha256") or d.get("sha256")) or parse_sha256_field(a.get("digest")) or digest_map.get(fn, "")
        deltas.append({
            "platform_key": platform_key_for_delta(d, fn),
            "from_version": str(d.get("from_version") or "").strip(),
            "from_sha256": parse_sha256_field(d.get("from_sha256")),
            "to_sha256": parse_sha256_field(d.get("to_sha256")),
            "patch_sha256": psha,
            "size": int(d.get("size") or d.get("size_bytes") or a.get("size") or 0),
            "format": str(d.get("format") or "dmrpatch-v1").strip(),
            "filename": fn,
            "download_url": dl_url,
        })
else:
    version = str(raw.get("version") or "0.1.0").strip()
    tag = str(raw.get("tag") or f"v{version}").strip()
    published_at = str(raw.get("published_at") or "").strip()
    release_notes = raw.get("release_notes")
    signature = parse_signature_obj(raw.get("signature"))
    seen_artifacts = set()
    for item in (raw.get("artifacts") or []):
        if not isinstance(item, dict):
            continue
        nm = str(item.get("filename") or "").strip()
        if not is_safe_name(nm) or is_aux(nm) or nm in seen_artifacts:
            continue
        seen_artifacts.add(nm)
        meta = infer_meta(nm)
        encoded = urllib.parse.quote(nm, safe="")
        urls_obj = item.get("urls") if isinstance(item.get("urls"), dict) else {}
        dl_url = str(urls_obj.get("global") or f"{global_origin}/releases/{encoded}").strip()
        artifacts.append({
            "id": str(item.get("id") or meta["id"]).strip(),
            "platform": str(item.get("platform") or meta["platform"]).strip().lower(),
            "arch": str(item.get("arch") or meta["arch"]).strip(),
            "format": str(item.get("format") or meta["format"]).strip(),
            "label": str(item.get("label") or meta["label"]).strip(),
            "label_zh": str(item.get("label_zh") or meta["label_zh"]).strip(),
            "filename": nm,
            "sha256": parse_sha256_field(item.get("sha256")),
            "size_bytes": int(item.get("size_bytes") or 0),
            "download_url": dl_url,
        })
    seen_deltas = set()
    raw_delta_entries = []
    for d in (raw.get("deltas") or []):
        if isinstance(d, dict):
            raw_delta_entries.append(d)
    for pk, pval in (raw.get("platforms") or {}).items():
        if isinstance(pval, dict):
            for d in (pval.get("deltas") or []):
                if isinstance(d, dict):
                    raw_delta_entries.append({**d, "platform_key": pk})
    for d in raw_delta_entries:
        fn = str(d.get("filename") or "").strip()
        if not fn:
            url_s = str(d.get("url") or "").strip()
            fn = os.path.basename(urllib.parse.urlparse(url_s).path)
        if not is_safe_name(fn) or not fn.lower().endswith(".dmrpatch") or fn in seen_deltas:
            continue
        seen_deltas.add(fn)
        encoded = urllib.parse.quote(fn, safe="")
        urls_obj = d.get("urls") if isinstance(d.get("urls"), dict) else {}
        dl_url = str(urls_obj.get("global") or f"{global_origin}/releases/{encoded}").strip()
        deltas.append({
            "platform_key": platform_key_for_delta(d, fn),
            "from_version": str(d.get("from_version") or "").strip(),
            "from_sha256": parse_sha256_field(d.get("from_sha256")),
            "to_sha256": parse_sha256_field(d.get("to_sha256")),
            "patch_sha256": parse_sha256_field(d.get("patch_sha256") or d.get("sha256")),
            "size": int(d.get("size") or d.get("size_bytes") or 0),
            "format": str(d.get("format") or "dmrpatch-v1").strip(),
            "filename": fn,
            "download_url": dl_url,
        })

if not artifacts:
    raise SystemExit("No valid release artifacts found in upstream manifest")

history_plan = []
if source_kind == "hub" and keep_history > 0 and isinstance(raw.get("history"), list):
    seen_tags = set()
    for h in raw.get("history") or []:
        if len(history_plan) >= keep_history:
            break
        if not isinstance(h, dict):
            continue
        h_ver = str(h.get("version") or "").strip()
        h_tag = str(h.get("tag") or (f"v{h_ver}" if h_ver else "")).strip()
        if not is_safe_tag(h_tag) or h_tag in seen_tags:
            continue
        seen_tags.add(h_tag)
        if not h_ver:
            h_ver = re.sub(r"^v(?=\d)", "", h_tag, flags=re.IGNORECASE)
        h_arts = []
        seen_h_fn = set()
        for item in (h.get("artifacts") or []):
            if not isinstance(item, dict):
                continue
            nm = str(item.get("filename") or "").strip()
            if not is_safe_name(nm) or is_aux(nm) or nm in seen_h_fn:
                continue
            seen_h_fn.add(nm)
            meta = infer_meta(nm)
            enc_tag = urllib.parse.quote(h_tag, safe="")
            enc_fn = urllib.parse.quote(nm, safe="")
            urls_obj = item.get("urls") if isinstance(item.get("urls"), dict) else {}
            dl_url = str(urls_obj.get("global") or f"{global_origin}/releases/{enc_tag}/{enc_fn}").strip()
            h_arts.append({
                "id": str(item.get("id") or meta["id"]).strip(),
                "platform": str(item.get("platform") or meta["platform"]).strip().lower(),
                "arch": str(item.get("arch") or meta["arch"]).strip(),
                "format": str(item.get("format") or meta["format"]).strip(),
                "label": str(item.get("label") or meta["label"]).strip(),
                "label_zh": str(item.get("label_zh") or meta["label_zh"]).strip(),
                "filename": nm,
                "sha256": parse_sha256_field(item.get("sha256")),
                "size_bytes": int(item.get("size_bytes") or 0),
                "download_url": dl_url,
            })
        if not h_arts:
            continue
        history_plan.append({
            "version": h_ver,
            "tag": h_tag,
            "published_at": str(h.get("published_at") or "").strip(),
            "release_notes": h.get("release_notes"),
            "is_latest": bool(h.get("is_latest") or h_ver == version or h_tag == tag),
            "artifacts": h_arts,
        })

plan = {
    "source": source_kind,
    "version": version,
    "tag": tag,
    "published_at": published_at,
    "release_notes": release_notes,
    "artifacts": artifacts,
    "deltas": deltas,
    **({"history": history_plan} if history_plan else {}),
    **({"signature": signature} if signature is not None else {}),
}
with open(plan_path, "w", encoding="utf-8") as f:
    json.dump(plan, f, ensure_ascii=False, indent=2)
PY

ITEMS_TSV="${WORK_DIR}/items.tsv"
RESULTS_DIR="${WORK_DIR}/results"
SYNCED_RESULTS="${WORK_DIR}/synced-results.tsv"
mkdir -p "$RESULTS_DIR"
: > "$SYNCED_RESULTS"

python3 - "$NORMALIZED_PLAN" > "$ITEMS_TSV" <<'PY'
import json, sys
plan = json.load(open(sys.argv[1], "r", encoding="utf-8"))
seen = set()
for a in plan["artifacts"]:
    fn = a["filename"]
    if fn in seen:
        continue
    seen.add(fn)
    print(f"{fn}\t{a.get('sha256','')}\t{a.get('size_bytes',0)}\t{a['download_url']}")
for d in plan.get("deltas") or []:
    fn = d["filename"]
    if fn in seen:
        continue
    seen.add(fn)
    print(f"{fn}\t{d.get('patch_sha256','')}\t{d.get('size',0)}\t{d['download_url']}")
PY

VERSION="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(d["version"])' "$NORMALIZED_PLAN")"
log "syncing DMRun release v${VERSION} from ${ACTIVE_SOURCE} -> ${MIRROR_ROOT} (jobs=${SYNC_JOBS})"

# Upfront safety validation & dry-run reporting before spawning parallel workers.
total_items=0
while IFS=$'\t' read -r filename expected_sha expected_size download_url; do
  [[ -n "$filename" ]] || continue
  if ! is_safe_filename "$filename"; then
    echo "[sync] ERROR: refusing unsafe artifact filename '${filename}'" >&2
    exit 1
  fi
  if [[ "$REQUIRE_CHECKSUM" == "1" && -z "$expected_sha" ]]; then
    echo "[sync] ERROR: missing upstream SHA-256 for '${filename}' (--require-checksum)" >&2
    exit 1
  fi
  total_items=$((total_items + 1))
  if [[ "$DRY_RUN" == "1" ]]; then
    log "[dry-run] would sync ${filename} (expected_sha=${expected_sha:-none}, url=${download_url})"
  fi
done < "$ITEMS_TSV"

if [[ "$DRY_RUN" == "1" ]]; then
  log "dry-run complete; no files modified"
  exit 0
fi

# Per-artifact worker: inherits HTTP_PROXY/HTTPS_PROXY cleanly and writes atomic result file.
sync_one_item() {
  local padded_idx="$1"
  local filename="$2"
  local expected_sha="$3"
  local expected_size="$4"
  local download_url="$5"

  local target_path="${RELEASES_DIR}/${filename}"
  local need_download=1
  local actual_sha=""
  local actual_size=0

  if [[ -f "$target_path" ]]; then
    actual_size="$(file_size_bytes "$target_path")"
    if [[ "$actual_size" -gt 0 ]]; then
      actual_sha="$(file_sha256 "$target_path")"
      if [[ -n "$expected_sha" && "$actual_sha" == "$expected_sha" ]]; then
        log "up-to-date (SHA-256 verified): ${filename} (${actual_size} bytes)"
        need_download=0
      elif [[ -z "$expected_sha" && "$expected_size" -gt 0 && "$actual_size" == "$expected_size" ]]; then
        log "up-to-date (size match): ${filename} (${actual_size} bytes)"
        need_download=0
      fi
    fi
  fi

  if [[ "$need_download" == "1" ]]; then
    local tmp_path="${RELEASES_DIR}/.${filename}.tmp.$$"
    log "downloading ${filename} from ${download_url}"
    if ! download_artifact "$ACTIVE_SOURCE" "$download_url" "$tmp_path" "$filename"; then
      rm -f "$tmp_path"
      echo "[sync] ERROR: failed to download '${filename}' from ${download_url}" >&2
      return 1
    fi

    actual_size="$(file_size_bytes "$tmp_path")"
    if [[ "$actual_size" -le 0 ]]; then
      rm -f "$tmp_path"
      echo "[sync] ERROR: downloaded empty file for '${filename}'" >&2
      return 1
    fi

    actual_sha="$(file_sha256 "$tmp_path")"
    if [[ -n "$expected_sha" && "$actual_sha" != "$expected_sha" ]]; then
      rm -f "$tmp_path"
      echo "[sync] ERROR: SHA-256 mismatch for '${filename}'! expected=${expected_sha} actual=${actual_sha}" >&2
      return 1
    fi

    chmod 0644 "$tmp_path"
    mv -f "$tmp_path" "$target_path"
    log "installed ${filename} (${actual_size} bytes, sha256=${actual_sha})"
  fi

  local result_tmp="${RESULTS_DIR}/.${padded_idx}-${filename}.tsv.tmp"
  local result_file="${RESULTS_DIR}/${padded_idx}-${filename}.tsv"
  printf '%s\t%s\t%s\n' "$filename" "$actual_sha" "$actual_size" > "$result_tmp"
  mv -f "$result_tmp" "$result_file"
}

HAS_WAIT_N=0
if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 3) )); then
  HAS_WAIT_N=1
fi

active_count=0
declare -a worker_pids=()
failed=0
item_idx=0

while IFS=$'\t' read -r filename expected_sha expected_size download_url; do
  [[ -n "$filename" ]] || continue
  item_idx=$((item_idx + 1))
  printf -v padded_idx '%04d' "$item_idx"

  sync_one_item "$padded_idx" "$filename" "$expected_sha" "$expected_size" "$download_url" &
  worker_pid=$!

  if [[ "$HAS_WAIT_N" == "1" ]]; then
    active_count=$((active_count + 1))
    if (( active_count >= SYNC_JOBS )); then
      if ! wait -n; then
        failed=1
      fi
      active_count=$((active_count - 1))
    fi
  else
    worker_pids+=("$worker_pid")
    if (( ${#worker_pids[@]} >= SYNC_JOBS )); then
      if ! wait "${worker_pids[0]}"; then
        failed=1
      fi
      worker_pids=("${worker_pids[@]:1}")
    fi
  fi
done < "$ITEMS_TSV"

if [[ "$HAS_WAIT_N" == "1" ]]; then
  while (( active_count > 0 )); do
    if ! wait -n; then
      failed=1
    fi
    active_count=$((active_count - 1))
  done
else
  for p in ${worker_pids[@]+"${worker_pids[@]}"}; do
    if ! wait "$p"; then
      failed=1
    fi
  done
fi

if (( failed != 0 )); then
  echo "[sync] ERROR: one or more artifact downloads/verifications failed; aborting manifest publish" >&2
  exit 1
fi

result_count=0
for rf in "$RESULTS_DIR"/*.tsv; do
  [[ -f "$rf" ]] || continue
  cat "$rf" >> "$SYNCED_RESULTS"
  result_count=$((result_count + 1))
done

if (( result_count != total_items )); then
  echo "[sync] ERROR: expected ${total_items} verified items, got ${result_count}; aborting manifest publish" >&2
  exit 1
fi

# Sync historical releases (recent KEEP_HISTORY releases) under releases/<tag>/<filename>.
# Best-effort per historical artifact so a transient error on an old version never blocks latest release publishing.
HISTORY_ITEMS_TSV="${WORK_DIR}/history-items.tsv"
HISTORY_RESULTS="${WORK_DIR}/history-results.tsv"
HISTORY_RESULTS_DIR="${WORK_DIR}/history-results"
mkdir -p "$HISTORY_RESULTS_DIR"
: > "$HISTORY_RESULTS"

python3 - "$NORMALIZED_PLAN" > "$HISTORY_ITEMS_TSV" <<'PY'
import json, sys
plan = json.load(open(sys.argv[1], "r", encoding="utf-8"))
for h in plan.get("history") or []:
    tag = h["tag"]
    for a in h.get("artifacts") or []:
        print(f"{tag}\t{a['filename']}\t{a.get('sha256','')}\t{a.get('size_bytes',0)}\t{a['download_url']}")
PY

sync_one_history_item() {
  local padded_idx="$1"
  local htag="$2"
  local filename="$3"
  local expected_sha="$4"
  local expected_size="$5"
  local download_url="$6"

  is_safe_tag "$htag" && is_safe_filename "$filename" || return 0
  local tag_dir="${RELEASES_DIR}/${htag}"
  mkdir -p "$tag_dir"
  local target_path="${tag_dir}/${filename}"
  local flat_path="${RELEASES_DIR}/${filename}"
  local actual_sha=""
  local actual_size=0
  local need_download=1

  if [[ -f "$target_path" ]]; then
    actual_size="$(file_size_bytes "$target_path")"
    if [[ "$actual_size" -gt 0 ]]; then
      actual_sha="$(file_sha256 "$target_path")"
      if [[ -n "$expected_sha" && "$actual_sha" == "$expected_sha" ]]; then
        need_download=0
      elif [[ -z "$expected_sha" && "$expected_size" -gt 0 && "$actual_size" == "$expected_size" ]]; then
        need_download=0
      fi
    fi
  fi

  # Fast zero-copy hardlink when latest release already verified the identical binary!
  if [[ "$need_download" == "1" && -n "$expected_sha" && -f "$flat_path" ]]; then
    local flat_sha
    flat_sha="$(file_sha256 "$flat_path")"
    if [[ "$flat_sha" == "$expected_sha" ]]; then
      ln -f "$flat_path" "$target_path"
      actual_sha="$flat_sha"
      actual_size="$(file_size_bytes "$target_path")"
      need_download=0
      log "history hardlinked ${htag}/${filename} (${actual_size} bytes)"
    fi
  fi

  if [[ "$need_download" == "1" ]]; then
    local tmp_path="${tag_dir}/.${filename}.tmp.$$"
    log "downloading history ${htag}/${filename} from ${download_url}"
    if ! download_artifact "$ACTIVE_SOURCE" "$download_url" "$tmp_path" "${htag}-${filename}"; then
      rm -f "$tmp_path"
      log "WARN: skipping history artifact ${htag}/${filename} (download failed)"
      return 0
    fi
    actual_size="$(file_size_bytes "$tmp_path")"
    actual_sha="$(file_sha256 "$tmp_path")"
    if [[ "$actual_size" -le 0 ]] || { [[ -n "$expected_sha" && "$actual_sha" != "$expected_sha" ]]; }; then
      rm -f "$tmp_path"
      log "WARN: skipping history artifact ${htag}/${filename} (checksum/size mismatch)"
      return 0
    fi
    chmod 0644 "$tmp_path"
    mv -f "$tmp_path" "$target_path"
    log "installed history ${htag}/${filename} (${actual_size} bytes)"
  fi

  local res_file="${HISTORY_RESULTS_DIR}/${padded_idx}.tsv"
  printf '%s\t%s\t%s\t%s\n' "$htag" "$filename" "$actual_sha" "$actual_size" > "$res_file"
}

if [[ -s "$HISTORY_ITEMS_TSV" ]]; then
  h_active=0
  declare -a h_pids=()
  h_idx=0
  while IFS=$'\t' read -r htag hfn hsha hsize hurl; do
    [[ -n "$htag" && -n "$hfn" ]] || continue
    h_idx=$((h_idx + 1))
    printf -v h_pad '%04d' "$h_idx"
    sync_one_history_item "$h_pad" "$htag" "$hfn" "$hsha" "$hsize" "$hurl" &
    h_pid=$!
    if [[ "$HAS_WAIT_N" == "1" ]]; then
      h_active=$((h_active + 1))
      if (( h_active >= SYNC_JOBS )); then
        wait -n || true
        h_active=$((h_active - 1))
      fi
    else
      h_pids+=("$h_pid")
      if (( ${#h_pids[@]} >= SYNC_JOBS )); then
        wait "${h_pids[0]}" || true
        h_pids=("${h_pids[@]:1}")
      fi
    fi
  done < "$HISTORY_ITEMS_TSV"
  if [[ "$HAS_WAIT_N" == "1" ]]; then
    while (( h_active > 0 )); do
      wait -n || true
      h_active=$((h_active - 1))
    done
  else
    for p in ${h_pids[@]+"${h_pids[@]}"}; do
      wait "$p" || true
    done
  fi
  for rf in "$HISTORY_RESULTS_DIR"/*.tsv; do
    [[ -f "$rf" ]] || continue
    cat "$rf" >> "$HISTORY_RESULTS"
  done
fi

# Atomically write rewritten /api/v1/releases, /releases/latest.json, and /releases/SHA256SUMS.
MANIFEST_TMP="${API_V1_DIR}/.releases.tmp.$$"
LATEST_TMP="${RELEASES_DIR}/.latest.json.tmp.$$"
SUMS_TMP="${RELEASES_DIR}/.SHA256SUMS.tmp.$$"

python3 - "$NORMALIZED_PLAN" "$SYNCED_RESULTS" "$HISTORY_RESULTS" "$UPSTREAM_HUB_ORIGIN" "$MIRROR_ORIGIN" "$MANIFEST_TMP" "$SUMS_TMP" <<'PY'
import json
import sys
import urllib.parse

plan_path, synced_path, hist_synced_path, global_origin, cn_origin, manifest_out, sums_out = sys.argv[1:8]

with open(plan_path, "r", encoding="utf-8") as f:
    plan = json.load(f)

verified = {}
with open(synced_path, "r", encoding="utf-8") as f:
    for line in f:
        line = line.rstrip("\n")
        if not line:
            continue
        name, sha, size_s = line.split("\t")
        verified[name] = (sha.lower(), int(size_s))

hist_verified = {}
with open(hist_synced_path, "r", encoding="utf-8") as f:
    for line in f:
        line = line.rstrip("\n")
        if not line:
            continue
        htag, name, sha, size_s = line.split("\t")
        hist_verified[(htag, name)] = (sha.lower(), int(size_s))

artifacts = []
cn_files = []
global_files = []
checksum_lines = []

for a in plan["artifacts"]:
    fn = a["filename"]
    if fn not in verified:
        continue
    sha, size_bytes = verified[fn]
    enc = urllib.parse.quote(fn, safe="")
    global_url = f"{global_origin}/releases/{enc}"
    cn_url = f"{cn_origin}/releases/{enc}"

    art = {
        "id": a["id"],
        "platform": a["platform"],
        "arch": a["arch"],
        "format": a["format"],
        "label": a["label"],
        "label_zh": a["label_zh"],
        "filename": fn,
        "sha256": sha,
        "size_bytes": size_bytes,
        "url": cn_url,
        "urls": {
            "global": global_url,
            "cn": cn_url,
        },
    }
    artifacts.append(art)
    cn_files.append({
        "os": a["platform"],
        "label": a["label_zh"],
        "label_zh": a["label_zh"],
        "filename": fn,
        "url": cn_url,
        "sha256": sha,
        "sizeBytes": size_bytes,
    })
    global_files.append({
        "os": a["platform"],
        "label": a["label"],
        "label_zh": a["label_zh"],
        "filename": fn,
        "url": global_url,
        "sha256": sha,
        "sizeBytes": size_bytes,
    })
    checksum_lines.append(f"{sha}  {fn}")

deltas_out = []
platforms_out = {}
for d in plan.get("deltas") or []:
    fn = d["filename"]
    if fn not in verified:
        continue
    sha, size_bytes = verified[fn]
    enc = urllib.parse.quote(fn, safe="")
    global_url = f"{global_origin}/releases/{enc}"
    cn_url = f"{cn_origin}/releases/{enc}"
    pk = d.get("platform_key") or "linux-x86_64"
    entry = {
        "from_version": d.get("from_version") or "",
        "from_sha256": d.get("from_sha256") or "",
        "to_sha256": d.get("to_sha256") or "",
        "patch_sha256": sha,
        "size": size_bytes,
        "size_bytes": size_bytes,
        "format": d.get("format") or "dmrpatch-v1",
        "filename": fn,
        "url": cn_url,
        "urls": {
            "global": global_url,
            "cn": cn_url,
        },
    }
    deltas_out.append(entry)
    platforms_out.setdefault(pk, {"deltas": []})["deltas"].append(entry)
    checksum_lines.append(f"{sha}  {fn}")

sig_obj = plan.get("signature")
valid_sig = (
    isinstance(sig_obj, dict)
    and sig_obj.get("alg") == "Ed25519"
    and sig_obj.get("schema") == "dmrrel1"
    and isinstance(sig_obj.get("iss"), str) and bool(sig_obj["iss"].strip())
    and isinstance(sig_obj.get("kid"), str) and bool(sig_obj["kid"].strip())
    and isinstance(sig_obj.get("sig"), str) and bool(sig_obj["sig"].strip())
)

history_out = []
for h in plan.get("history") or []:
    htag = h["tag"]
    enc_tag = urllib.parse.quote(htag, safe="")
    h_arts = []
    h_cn_files = []
    h_global_files = []
    for a in h.get("artifacts") or []:
        fn = a["filename"]
        enc_fn = urllib.parse.quote(fn, safe="")
        global_url = f"{global_origin}/releases/{enc_tag}/{enc_fn}"
        local_hit = hist_verified.get((htag, fn))
        sha = local_hit[0] if local_hit else a.get("sha256", "")
        size_bytes = local_hit[1] if local_hit else int(a.get("size_bytes") or 0)
        cn_url = f"{cn_origin}/releases/{enc_tag}/{enc_fn}" if local_hit else global_url
        h_arts.append({
            "id": a["id"],
            "platform": a["platform"],
            "arch": a["arch"],
            "format": a["format"],
            "label": a["label"],
            "label_zh": a["label_zh"],
            "filename": fn,
            "sha256": sha,
            "size_bytes": size_bytes,
            "url": cn_url,
            "urls": {
                "global": global_url,
                "cn": cn_url,
            },
        })
        h_cn_files.append({
            "os": a["platform"],
            "label": a["label_zh"],
            "label_zh": a["label_zh"],
            "filename": fn,
            "url": cn_url,
            "sha256": sha,
            "sizeBytes": size_bytes,
        })
        h_global_files.append({
            "os": a["platform"],
            "label": a["label"],
            "label_zh": a["label_zh"],
            "filename": fn,
            "url": global_url,
            "sha256": sha,
            "sizeBytes": size_bytes,
        })
    if not h_arts:
        continue
    history_out.append({
        "version": h["version"],
        "tag": htag,
        "published_at": h.get("published_at") or "",
        **({"release_notes": h["release_notes"]} if h.get("release_notes") else {}),
        "is_latest": bool(h.get("is_latest")),
        "mirrors": {
            "global": {
                "label": f"Global CDN ({urllib.parse.urlparse(global_origin).netloc})",
                "base_url": f"{global_origin}/releases/{enc_tag}",
                "baseUrl": global_origin,
                "files": h_global_files,
            },
            "cn": {
                "label": f"中国直连镜像 ({urllib.parse.urlparse(cn_origin).netloc})",
                "base_url": f"{cn_origin}/releases/{enc_tag}",
                "baseUrl": cn_origin,
                "files": h_cn_files,
            },
        },
        "artifacts": h_arts,
    })

manifest = {
    "schema_version": 1,
    "version": plan["version"],
    "tag": plan.get("tag") or f"v{plan['version']}",
    "published_at": plan.get("published_at") or "",
    **({"release_notes": plan["release_notes"]} if plan.get("release_notes") is not None else {}),
    "default_mirror": "cn",
    "mirrors": {
        "global": {
            "label": f"Global CDN ({urllib.parse.urlparse(global_origin).netloc})",
            "base_url": f"{global_origin}/releases",
            "baseUrl": global_origin,
            "files": global_files,
        },
        "cn": {
            "label": f"中国直连镜像 ({urllib.parse.urlparse(cn_origin).netloc})",
            "base_url": f"{cn_origin}/releases",
            "baseUrl": cn_origin,
            "files": cn_files,
        },
    },
    "artifacts": artifacts,
    **({"deltas": deltas_out} if deltas_out else {}),
    **({"platforms": platforms_out} if platforms_out else {}),
    **({"history": history_out} if history_out else {}),
    **({"signature": sig_obj} if valid_sig else {}),
}

with open(manifest_out, "w", encoding="utf-8") as f:
    json.dump(manifest, f, ensure_ascii=False, indent=2)
    f.write("\n")

with open(sums_out, "w", encoding="utf-8") as f:
    f.write("\n".join(checksum_lines) + ("\n" if checksum_lines else ""))
PY

cp -f "$MANIFEST_TMP" "$LATEST_TMP"
chmod 0644 "$MANIFEST_TMP" "$LATEST_TMP" "$SUMS_TMP"
mv -f "$MANIFEST_TMP" "${API_V1_DIR}/releases"
mv -f "$LATEST_TMP" "${RELEASES_DIR}/latest.json"
mv -f "$SUMS_TMP" "${RELEASES_DIR}/SHA256SUMS"

if [[ "$PRUNE_OLD" == "1" ]]; then
  while IFS= read -r -d '' existing; do
    base="$(basename "$existing")"
    [[ "$base" == "latest.json" || "$base" == "SHA256SUMS" || "$base" == .* ]] && continue
    if ! awk -F'\t' -v f="$base" '$1 == f { found=1 } END { exit !found }' "$SYNCED_RESULTS"; then
      log "pruning stale release file: ${base}"
      rm -f "$existing"
    fi
  done < <(find "$RELEASES_DIR" -maxdepth 1 -type f -print0)

  KEPT_TAGS_FILE="${WORK_DIR}/kept-tags.txt"
  python3 - "$NORMALIZED_PLAN" > "$KEPT_TAGS_FILE" <<'PY'
import json, sys
plan = json.load(open(sys.argv[1], "r", encoding="utf-8"))
for h in plan.get("history") or []:
    print(h["tag"])
PY
  while IFS= read -r -d '' existing_dir; do
    base_dir="$(basename "$existing_dir")"
    if ! grep -Fxq "$base_dir" "$KEPT_TAGS_FILE"; then
      log "pruning stale release history dir: ${base_dir}"
      rm -rf "$existing_dir"
    fi
  done < <(find "$RELEASES_DIR" -mindepth 1 -maxdepth 1 -type d -print0)
fi

sync_web_launcher() {
  local web_dir="${MIRROR_ROOT}/web"
  local stage_dir="${WORK_DIR}/web-stage"
  local -a web_files=(
    "index.html"
    "app.js"
    "style.css"
    "brand/dmrun-icon.png"
    "brand/dmrun-icon.svg"
    "brand/hero-station.webp"
  )

  if [[ "$DRY_RUN" == "1" ]]; then
    log "[dry-run] would sync ${#web_files[@]} Web Launcher assets from ${UPSTREAM_HUB_ORIGIN} -> ${web_dir} (preserving launcher-presets.json)"
    return 0
  fi

  mkdir -p "${stage_dir}/brand" "${web_dir}/brand"
  local rel url dst
  for rel in "${web_files[@]}"; do
    url="${UPSTREAM_HUB_ORIGIN}/${rel}"
    dst="${stage_dir}/${rel}"
    if ! curl --fail --silent --show-error --location \
      --retry 3 --retry-delay 2 \
      --connect-timeout "$CURL_CONNECT_TIMEOUT" \
      --max-time 60 \
      -H "Cache-Control: no-cache" \
      -H "User-Agent: dmrun-cn-mirror-sync/1.0" \
      -o "$dst" \
      "$url"; then
      log "WARN: failed to fetch Web Launcher asset ${url}; keeping existing ${web_dir}"
      return 0
    fi
    if [[ ! -s "$dst" ]]; then
      log "WARN: empty Web Launcher asset ${url}; keeping existing ${web_dir}"
      return 0
    fi
  done

  if ! python3 - "$stage_dir" <<'PY'
import os, sys
root = sys.argv[1]
def read_bytes(rel):
    with open(os.path.join(root, rel), "rb") as f:
        return f.read()

idx = read_bytes("index.html").lstrip().lower()
if not (idx.startswith(b"<!doctype html") or idx.startswith(b"<html")):
    raise SystemExit("index.html is not HTML")
for asset in ("app.js", "style.css"):
    head = read_bytes(asset)[:256].lstrip().lower()
    if head.startswith(b"<!doctype html") or head.startswith(b"<html"):
        raise SystemExit(f"{asset} looks like an HTML error page")
png = read_bytes("brand/dmrun-icon.png")
if not png.startswith(b"\x89PNG\r\n\x1a\n"):
    raise SystemExit("dmrun-icon.png is not PNG")
svg = read_bytes("brand/dmrun-icon.svg").lower()
if b"<svg" not in svg:
    raise SystemExit("dmrun-icon.svg is not SVG")
webp = read_bytes("brand/hero-station.webp")
if not (len(webp) >= 12 and webp[:4] == b"RIFF" and webp[8:12] == b"WEBP"):
    raise SystemExit("hero-station.webp is not WebP")
PY
  then
    log "WARN: staged Web Launcher assets failed validation; keeping existing ${web_dir}"
    return 0
  fi

  local updated=0
  for rel in "${web_files[@]}"; do
    local src="${stage_dir}/${rel}"
    local target="${web_dir}/${rel}"
    local new_sha old_sha=""
    new_sha="$(file_sha256 "$src")"
    if [[ -f "$target" ]]; then
      old_sha="$(file_sha256 "$target")"
    fi
    if [[ "$new_sha" != "$old_sha" ]]; then
      local tmp="${target}.tmp.$$"
      cp -f "$src" "$tmp"
      chmod 0644 "$tmp"
      mv -f "$tmp" "$target"
      updated=$((updated + 1))
    fi
  done
  log "web launcher sync complete: ${updated} updated, $((${#web_files[@]} - updated)) unchanged in ${web_dir}"
}

if [[ "$SYNC_WEB" == "1" ]]; then
  sync_web_launcher
fi

ARTIFACT_COUNT="$(wc -l < "$SYNCED_RESULTS" | tr -d ' ')"
log "sync complete: v${VERSION} (${ARTIFACT_COUNT} artifacts) -> ${API_V1_DIR}/releases"
