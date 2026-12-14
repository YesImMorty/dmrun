#!/usr/bin/env bash
# DMRun Client — Universal Cross-Distro Linux One-Click Installer
#
# Usage:
#   ./dmrun-client-linux-x86_64-installer.run [OPTIONS]
#
# Options:
#   --yes, -y               Non-interactive unattended install (or uninstall with --uninstall)
#   --cli                   Force terminal/CLI mode (disable GUI dialog auto-detection)
#   --prefix <dir>          Custom installation directory
#                           (default: ~/.local/share/dmrun-client, or /opt/dmrun-client with --system)
#   --system                Install system-wide into /opt/dmrun-client (requires root/sudo)
#   --uninstall             Cleanly uninstall DMRun Client and all system registrations
#   --no-desktop-shortcut   Skip creating a clickable Desktop shortcut
#   --no-env                Skip updating PATH / DMRUN_CLIENT_HOME shell & environment.d files
#   --extract-only <dir>    Extract payload into <dir> without modifying the system
#   --verify                Verify embedded archive SHA-256 checksum and exit
#   -V, --version           Show installer version and payload metadata
#   -h, --help              Show this help message

set -euo pipefail

DMRUN_VERSION="@DMRUN_VERSION@"
DMRUN_ARCH="@DMRUN_ARCH@"
DMRUN_PAYLOAD_SHA256="@DMRUN_PAYLOAD_SHA256@"
DMRUN_PAYLOAD_BYTES="@DMRUN_PAYLOAD_BYTES@"

SELF=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)/$(basename -- "${BASH_SOURCE[0]}")
ARCHIVE_MARKER="__DMRUN_ARCHIVE""_BELOW__"

# ---------------------------------------------------------------------------
# Localization (auto-detects Zh-Hans vs English)
# ---------------------------------------------------------------------------
IS_ZH=0
_loc="${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}"
if [[ "$_loc" == zh* || "$_loc" == ZH* ]]; then
    IS_ZH=1
fi

tr_msg() {
    if (( IS_ZH )); then
        printf '%s' "$1"
    else
        printf '%s' "$2"
    fi
}

APP_DISPLAY_NAME=$(tr_msg "DMRun 客户端" "DMRun Client")

usage() {
    sed -n '2,20p' "$SELF" | sed 's/^# \{0,1\}//'
}

# ---------------------------------------------------------------------------
# Argument parsing
# ---------------------------------------------------------------------------
MODE="user"
ACTION="install"
FORCE_CLI=0
ASSUME_YES=0
CUSTOM_PREFIX=""
DO_DESKTOP_SHORTCUT=1
DO_ENV=1
EXTRACT_ONLY=""
DO_VERIFY=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        -y|--yes)               ASSUME_YES=1; FORCE_CLI=1; shift ;;
        --cli)                  FORCE_CLI=1; shift ;;
        --system)               MODE="system"; shift ;;
        --user)                 MODE="user"; shift ;;
        --prefix)
            [[ $# -ge 2 ]] || { echo "error: --prefix requires a directory path" >&2; exit 2; }
            CUSTOM_PREFIX="$2"
            shift 2
            ;;
        --prefix=*)
            CUSTOM_PREFIX="${1#--prefix=}"
            shift
            ;;
        --uninstall)            ACTION="uninstall"; shift ;;
        --no-desktop-shortcut)  DO_DESKTOP_SHORTCUT=0; shift ;;
        --no-env)               DO_ENV=0; shift ;;
        --extract-only)
            [[ $# -ge 2 ]] || { echo "error: --extract-only requires a directory path" >&2; exit 2; }
            EXTRACT_ONLY="$2"
            FORCE_CLI=1
            shift 2
            ;;
        --verify)               DO_VERIFY=1; FORCE_CLI=1; shift ;;
        -V|--version)
            printf 'DMRun Client Universal Linux Installer v%s (%s, payload=%s bytes, sha256=%s)\n' \
                "$DMRUN_VERSION" "$DMRUN_ARCH" "$DMRUN_PAYLOAD_BYTES" "$DMRUN_PAYLOAD_SHA256"
            exit 0
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
if [[ "$MODE" == "system" ]]; then
    PREFIX="${CUSTOM_PREFIX:-/opt/dmrun-client}"
else
    PREFIX="${CUSTOM_PREFIX:-$DATA_HOME/dmrun-client}"
fi
[[ "$PREFIX" != "/" ]] && PREFIX="${PREFIX%/}"

# ---------------------------------------------------------------------------
# Embedded archive extraction & verification
# ---------------------------------------------------------------------------
archive_start_line() {
    awk -v marker="$ARCHIVE_MARKER" '$0 == marker { print NR + 1; exit 0 }' "$SELF"
}

stream_payload() {
    local line
    line=$(archive_start_line)
    if [[ -z "$line" ]]; then
        echo "error: corrupted installer (archive marker missing)" >&2
        exit 1
    fi
    tail -n +"$line" "$SELF"
}

verify_payload() {
    if [[ ! "$DMRUN_PAYLOAD_SHA256" =~ ^[0-9a-f]{64}$ ]]; then
        echo "error: invalid or missing installer payload SHA-256" >&2
        return 1
    fi
    local actual=""
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(stream_payload | sha256sum | awk '{print $1}')
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(stream_payload | shasum -a 256 | awk '{print $1}')
    else
        echo "error: SHA-256 verification requires sha256sum or shasum" >&2
        return 1
    fi
    if [[ "$actual" != "$DMRUN_PAYLOAD_SHA256" ]]; then
        echo "error: payload SHA-256 mismatch!" >&2
        echo "  expected: $DMRUN_PAYLOAD_SHA256" >&2
        echo "  actual:   $actual" >&2
        return 1
    fi
    return 0
}

if (( DO_VERIFY )); then
    verify_payload
    echo "$(tr_msg "安装包校验通过" "Installer payload verified OK") (sha256=${DMRUN_PAYLOAD_SHA256})"
    exit 0
fi

if [[ -n "$EXTRACT_ONLY" ]]; then
    verify_payload
    mkdir -p -- "$EXTRACT_ONLY"
    stream_payload | tar -xzf - -C "$EXTRACT_ONLY"
    echo "$(tr_msg "已解压至" "Extracted payload to"): $EXTRACT_ONLY"
    exit 0
fi

# ---------------------------------------------------------------------------
# Core install & uninstall execution (shared by GUI & CLI modes)
# ---------------------------------------------------------------------------
WORK_TMP=""
cleanup_tmp() {
    if [[ -n "$WORK_TMP" && -d "$WORK_TMP" ]]; then
        rm -rf -- "$WORK_TMP"
    fi
}
trap cleanup_tmp EXIT

extract_helper_to_tmp() {
    WORK_TMP=$(mktemp -d)
    stream_payload | tar -xzf - -C "$WORK_TMP" lib/integrate-linux.sh 2>/dev/null || \
        stream_payload | tar -xzf - -C "$WORK_TMP"
}

# Both directories must already exist on the same filesystem. Never emulate
# exchange by deleting the old installation or by copying between mounts.
exchange_install_dirs() {
    if [[ "$(LC_ALL=C mv --help 2>/dev/null)" == *"--exchange"* ]]; then
        mv --exchange --no-copy -T -- "$1" "$2"
    elif command -v python3 >/dev/null 2>&1; then
        # Older GNU coreutils have no --exchange. Use Linux renameat2 directly.
        python3 - "$1" "$2" <<'PY'
import ctypes, os, sys
lib = ctypes.CDLL(None, use_errno=True)
exchange = getattr(lib, "renameat2", None)
if exchange is None:
    sys.exit("error: atomic directory exchange unavailable")
if exchange(-100, os.fsencode(sys.argv[1]), -100, os.fsencode(sys.argv[2]), 2):
    sys.exit("error: atomic directory exchange: " + os.strerror(ctypes.get_errno()))
PY
    else
        echo "error: updating requires mv --exchange or Python 3 with renameat2" >&2
        return 1
    fi
}

# Compare release numbers with pre-release identifiers before a stable
# release, ignoring build metadata. Unknown versions require manual review.
upgrade_allowed() {
    local LC_ALL=C old="$1" new="$2" re
    re='^v?([0-9]+\.[0-9]+\.[0-9]+)(-([0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*))?(\+[0-9A-Za-z.-]+)?$'
    [[ "$old" =~ $re ]] || return 1
    local a="${BASH_REMATCH[1]}" ap="${BASH_REMATCH[3]}"
    [[ "$new" =~ $re ]] || return 1
    local b="${BASH_REMATCH[1]}" bp="${BASH_REMATCH[3]}"
    if [[ "$a" != "$b" ]]; then
        printf '%s\n%s\n' "$a" "$b" | LC_ALL=C sort -V -C
        return $?
    fi
    [[ -n "$bp" ]] || return 0
    [[ -n "$ap" ]] || return 1
    local -a left right
    local i x y
    IFS=. read -ra left <<< "$ap"
    IFS=. read -ra right <<< "$bp"
    for ((i=0; i < ${#left[@]}; i++)); do
        (( i < ${#right[@]} )) || return 1
        x=${left[i]} y=${right[i]}
        [[ "$x" != "$y" ]] || continue
        if [[ "$x" =~ ^[0-9]+$ ]]; then
            [[ "$y" =~ ^[0-9]+$ ]] || return 0
            printf '%s\n%s\n' "$x" "$y" | LC_ALL=C sort -n -C
            return $?
        fi
        [[ ! "$y" =~ ^[0-9]+$ && "$x" < "$y" ]]
        return $?
    done
    return 0
}

check_install_prefix() {
    local manifest="$PREFIX/.dmrun-install-manifest" old
    [[ "$PREFIX" != / && "$PREFIX" != "$HOME" && "$PREFIX" != /opt && "$PREFIX" != /usr &&
       ! -L "$PREFIX" && "$(realpath -sm -- "$PREFIX")" == "$(realpath -m -- "$PREFIX")" ]] || return 1
    [[ -e "$PREFIX" ]] || return 0
    [[ -d "$PREFIX" && -r "$PREFIX" ]] || return 1
    local first
    first=$(find "$PREFIX" -mindepth 1 -maxdepth 1 -print -quit) || return 1
    [[ -n "$first" ]] || return 0
    [[ -f "$manifest" && ! -L "$manifest" && ! -L "$PREFIX/bin" &&
       -f "$PREFIX/bin/dmrun-client" && ! -L "$PREFIX/bin/dmrun-client" &&
       -f "$PREFIX/dmrun-client-launcher.sh" && ! -L "$PREFIX/dmrun-client-launcher.sh" ]] || return 1
    grep -Fxq -- "MODE=$MODE" "$manifest" &&
        grep -Fxq -- "PREFIX=$PREFIX" "$manifest" &&
        grep -Fxq -- "LAUNCHER=$PREFIX/dmrun-client-launcher.sh" "$manifest" || return 1
    old=$(sed -n 's/^VERSION=//p' "$manifest") || return 1
    [[ "$ACTION" == uninstall ]] || upgrade_allowed "$old" "$DMRUN_VERSION" || return 1
}

perform_install() {
    local progress_cb="${1:-}"
    _emit() {
        local pct="$1" msg="$2"
        if [[ -n "$progress_cb" ]]; then
            printf '%s\n# %s\n' "$pct" "$msg"
        else
            echo "[${pct}%] ${msg}"
        fi
    }

    if [[ "$MODE" == "system" && "$(id -u)" -ne 0 ]]; then
        echo "$(tr_msg "错误：--system 系统级安装需要 root 权限（请使用 sudo 运行，或省略 --system 进行当前用户目录安装）。" \
                       "error: --system install requires root privileges (re-run with sudo, or omit --system for current-user directory install).")" >&2
        return 1
    fi

    _emit 10 "$(tr_msg "正在校验安装包完整性..." "Verifying installer integrity...")"
    verify_payload || return 1

    _emit 30 "$(tr_msg "正在解压 DMRun 客户端文件..." "Extracting DMRun Client files...")"
    local stage_parent
    stage_parent=$(dirname -- "$PREFIX")
    check_install_prefix || { echo "error: refusing linked, unrecognized or newer installation at $PREFIX" >&2; return 1; }
    mkdir -p -- "$stage_parent" || return 1
    local stage_dir install_lock
    exec {install_lock}<"$stage_parent" || return 1
    flock -n "$install_lock" || { echo "error: cannot lock installation directory" >&2; return 1; }
    if ! check_install_prefix; then
        echo "error: refusing linked, unrecognized or newer installation at $PREFIX" >&2
        return 1
    fi
    stage_dir=$(mktemp -d -- "${stage_parent}/.dmrun-client-previous.XXXXXXXX") || return 1
    if ! stream_payload | tar -xzf - -C "$stage_dir"; then
        rm -rf -- "$stage_dir"
        return 1
    fi

    if [[ -L "$stage_dir/uninstall.sh" || -L "$stage_dir/lib" || -L "$stage_dir/lib/integrate-linux.sh" ||
          -L "$stage_dir/dmrun-client-launcher.sh" || ! -x "$stage_dir/lib/integrate-linux.sh" ||
          ! -x "$stage_dir/dmrun-client-launcher.sh" ]]; then
        echo "error: invalid installer helpers" >&2
        rm -rf -- "$stage_dir"
        return 1
    fi
    # Write standalone uninstall.sh inside the install directory so users can uninstall later.
    cat > "$stage_dir/uninstall.sh" <<'UNINST_EOF' || return 1
#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
INTEGRATE="$SCRIPT_DIR/lib/integrate-linux.sh"
if [[ -L "$SCRIPT_DIR/.dmrun-install-manifest" ]] ||
    ! grep -Fxq -- "PREFIX=$SCRIPT_DIR" "$SCRIPT_DIR/.dmrun-install-manifest"; then
    echo "error: refusing to uninstall from a moved or unrecognized installation" >&2
    exit 1
fi
if [[ ! -x "$INTEGRATE" ]]; then
    echo "error: integrate-linux.sh missing under $SCRIPT_DIR/lib/" >&2
    exit 1
fi

MODE="user"
if [[ -r "$SCRIPT_DIR/.dmrun-install-manifest" ]]; then
    m=$(awk -F= '/^MODE=/{print $2; exit}' "$SCRIPT_DIR/.dmrun-install-manifest" || true)
    [[ -n "$m" ]] && MODE="$m"
fi

FORCE_CLI=0
ASSUME_YES=0
for arg in "$@"; do
    case "$arg" in
        -y|--yes) ASSUME_YES=1; FORCE_CLI=1 ;;
        --cli)    FORCE_CLI=1 ;;
        --system) MODE="system" ;;
        --user)   MODE="user" ;;
    esac
done

IS_ZH=0
_uninst_loc="${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}"
if [[ "$_uninst_loc" == zh* || "$_uninst_loc" == ZH* ]]; then
    IS_ZH=1
fi
APP_TITLE=$( (( IS_ZH )) && echo "DMRun 客户端" || echo "DMRun Client" )

if (( ! FORCE_CLI )) && [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then
    Q=$( (( IS_ZH )) && echo "确定要彻底卸载 DMRun 客户端（包括桌面图标、环境变量与 dmrun:// 协议注册）吗？" \
                      || echo "Uninstall DMRun Client (including desktop icons, environment variables, and dmrun:// handlers)?" )
    if command -v zenity >/dev/null 2>&1; then
        zenity --question --width=440 --title="$APP_TITLE" --text="$Q" || exit 0
        ASSUME_YES=1
    elif command -v kdialog >/dev/null 2>&1; then
        kdialog --yesno "$Q" --title "$APP_TITLE" || exit 0
        ASSUME_YES=1
    elif command -v yad >/dev/null 2>&1; then
        yad --question --width=440 --title="$APP_TITLE" --text="$Q" || exit 0
        ASSUME_YES=1
    fi
fi

if (( ! ASSUME_YES )) && [[ -t 0 ]]; then
    if (( IS_ZH )); then
        read -r -p "确定要卸载 DMRun 客户端 ($SCRIPT_DIR)？[y/N] " ans
    else
        read -r -p "Uninstall DMRun Client ($SCRIPT_DIR)? [y/N] " ans
    fi
    [[ "$ans" =~ ^[Yy]$ ]] || exit 0
fi

# Copy integrate-linux.sh to a temp file so removing $SCRIPT_DIR does not race with running it.
TMP_INT=$(mktemp)
cp -f -- "$INTEGRATE" "$TMP_INT"
chmod 0755 -- "$TMP_INT"
"$TMP_INT" uninstall "--$MODE" --prefix "$SCRIPT_DIR" --remove-prefix
rm -f -- "$TMP_INT"

if (( ! FORCE_CLI )) && [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then
    DONE_MSG=$( (( IS_ZH )) && echo "DMRun 客户端已彻底卸载。" || echo "DMRun Client has been completely uninstalled." )
    if command -v zenity >/dev/null 2>&1; then
        zenity --info --width=360 --title="$APP_TITLE" --text="$DONE_MSG" 2>/dev/null || true
    elif command -v kdialog >/dev/null 2>&1; then
        kdialog --msgbox "$DONE_MSG" --title "$APP_TITLE" 2>/dev/null || true
    elif command -v yad >/dev/null 2>&1; then
        yad --info --width=360 --title="$APP_TITLE" --text="$DONE_MSG" 2>/dev/null || true
    fi
fi
UNINST_EOF
    chmod 0755 -- "$stage_dir/uninstall.sh" || return 1

    _emit 60 "$(tr_msg "正在写入安装目录..." "Installing payload to target directory...")"
    # Confirm an upgrade is runnable before exposing it. Fresh installations
    # still allow the dependency diagnostics to help set up missing libraries.
    local upgrading=0 version_output
    if [[ ! -x "$stage_dir/bin/dmrun-client" || ! -f "$stage_dir/bin/dmrun-client" ||
          -L "$stage_dir/bin/dmrun-client" || -L "$stage_dir/bin" || -L "$stage_dir/.dmrun-install-manifest" ]]; then
        echo "error: invalid client payload" >&2
        rm -rf -- "$stage_dir"
        return 1
    fi
    if [[ -f "$PREFIX/.dmrun-install-manifest" ]]; then
        if ! version_output=$(DMRUN_CLIENT_HOME="$stage_dir" timeout 20 "$stage_dir/dmrun-client-launcher.sh" --version) ||
            [[ "$version_output" != "dmrun-client ${DMRUN_VERSION#v}" ]]; then
            echo "error: staged client version check failed; old installation preserved" >&2
            rm -rf -- "$stage_dir"
            return 1
        fi
        cp -f -- "$PREFIX/.dmrun-install-manifest" "$stage_dir/.dmrun-install-manifest" || return 1
        upgrading=1
        exchange_install_dirs "$stage_dir" "$PREFIX" || return 1
        echo "Previous installation retained at $stage_dir" >&2
    else
        mv -T -- "$stage_dir" "$PREFIX" || return 1
    fi

    _emit 80 "$(tr_msg "正在注册桌面图标、环境变量与 dmrun:// 协议..." "Registering desktop icons, environment, and dmrun:// handlers...")"
    local int_args=(
        install
        "--$MODE"
        --prefix "$PREFIX"
        --launcher "$PREFIX/dmrun-client-launcher.sh"
        --icons-src "$PREFIX/share/icons/hicolor"
        --bin "$PREFIX/bin/dmrun-client"
        --uninstall-cmd "$PREFIX/uninstall.sh"
        --version "$DMRUN_VERSION"
    )
    (( ! DO_DESKTOP_SHORTCUT )) && int_args+=(--no-desktop-shortcut)
    (( ! DO_ENV )) && int_args+=(--no-env)
    [[ -n "$progress_cb" ]] && int_args+=(--quiet)

    if ! "$PREFIX/lib/integrate-linux.sh" "${int_args[@]}"; then
        if (( upgrading )); then
            if exchange_install_dirs "$stage_dir" "$PREFIX"; then
                echo "error: integration failed; previous installation restored" >&2
                rm -rf -- "$stage_dir"
            else
                echo "error: automatic recovery failed; previous installation retained at $stage_dir" >&2
            fi
        else
            # Do not leave a failed first install shadowing future retries.
            # Keep the candidate for diagnosis, without deleting the prefix.
            mv -nT -- "$PREFIX" "$stage_dir" || return 1
            echo "error: first install failed; candidate retained at $stage_dir" >&2
        fi
        return 1
    fi
    flock -u "$install_lock" || return 1
    exec {install_lock}<&-

    _emit 95 "$(tr_msg "正在检测系统运行库依赖..." "Checking system runtime dependencies...")"
    local dep_rc=0
    local dep_out=""
    set +e
    dep_out=$("$PREFIX/lib/integrate-linux.sh" check-deps "$PREFIX/bin/dmrun-client" 2>&1)
    dep_rc=$?
    set -e

    if [[ -z "$progress_cb" ]]; then
        [[ -n "$dep_out" ]] && printf '%s\n' "$dep_out"
    elif [[ -n "${DEP_OUT_FILE:-}" ]]; then
        printf '%s\n' "$dep_out" > "$DEP_OUT_FILE"
        printf '%s\n' "$dep_rc" > "${DEP_OUT_FILE}.rc"
    fi

    _emit 100 "$(tr_msg "安装完成！" "Installation complete!")"
}

perform_uninstall() {
    local progress_cb="${1:-}"
    _emit() {
        local pct="$1" msg="$2"
        if [[ -n "$progress_cb" ]]; then
            printf '%s\n# %s\n' "$pct" "$msg"
        else
            echo "[${pct}%] ${msg}"
        fi
    }

    if [[ "$MODE" == "system" && "$(id -u)" -ne 0 ]]; then
        echo "$(tr_msg "错误：卸载 --system 安装需要 root 权限（请使用 sudo 运行）。" \
                       "error: uninstalling a --system install requires root privileges (re-run with sudo).")" >&2
        return 1
    fi

    if [[ ! -r "$PREFIX/.dmrun-install-manifest" ]] || ! check_install_prefix; then
        echo "error: refusing to uninstall an unrecognized installation at $PREFIX" >&2
        return 1
    fi
    local install_lock
    exec {install_lock}<"$(dirname -- "$PREFIX")" || return 1
    flock -n "$install_lock" || return 1
    _emit 25 "$(tr_msg "正在移除桌面图标、环境变量与 dmrun:// 协议..." "Removing desktop icons, environment, and dmrun:// handlers...")"
    local helper=""
    if [[ -x "$PREFIX/lib/integrate-linux.sh" ]]; then
        WORK_TMP=$(mktemp -d)
        cp -f -- "$PREFIX/lib/integrate-linux.sh" "$WORK_TMP/integrate-linux.sh"
        chmod 0755 -- "$WORK_TMP/integrate-linux.sh"
        helper="$WORK_TMP/integrate-linux.sh"
    else
        extract_helper_to_tmp
        helper="$WORK_TMP/lib/integrate-linux.sh"
        chmod 0755 -- "$helper"
    fi

    local uninst_args=(uninstall "--$MODE" --prefix "$PREFIX" --remove-prefix)
    [[ -n "$progress_cb" ]] && uninst_args+=(--quiet)
    "$helper" "${uninst_args[@]}" || return 1

    _emit 100 "$(tr_msg "卸载完成！" "Uninstall complete!")"
}

# ---------------------------------------------------------------------------
# GUI Mode (zenity / kdialog / yad auto-detected)
# ---------------------------------------------------------------------------
detect_gui_tool() {
    for t in zenity kdialog yad; do
        if command -v "$t" >/dev/null 2>&1; then
            printf '%s\n' "$t"
            return 0
        fi
    done
    return 1
}

run_gui() {
    local tool="$1"
    local title
    title=$(tr_msg "DMRun 客户端安装程序 v${DMRUN_VERSION}" "DMRun Client Installer v${DMRUN_VERSION}")

    local already_installed=0
    [[ -f "$PREFIX/.dmrun-install-manifest" || -x "$PREFIX/bin/dmrun-client" ]] && already_installed=1

    # Choose install vs uninstall when invoked interactively via GUI.
    if [[ "$ACTION" == "install" ]]; then
        local summary
        if (( IS_ZH )); then
            summary="欢迎安装 DMRun 客户端 v${DMRUN_VERSION} (${DMRUN_ARCH})

安装目录：${PREFIX}
点击“安装”开始安装并完成桌面集成。"
        else
            summary="Welcome to DMRun Client v${DMRUN_VERSION} (${DMRUN_ARCH})

Install directory: ${PREFIX}
Click Install to set up DMRun Client and desktop integration."
        fi

        if (( already_installed )); then
            local prompt_exist
            prompt_exist=$(tr_msg "检测到系统已安装 DMRun 客户端 (${PREFIX})。\n请选择操作：" \
                                  "DMRun Client is already installed (${PREFIX}).\nChoose an action:")
            case "$tool" in
                zenity)
                    local choice=""
                    choice=$(zenity --list --radiolist --width=500 --height=280 \
                        --title="$title" --text="$prompt_exist" \
                        --column="" --column="$(tr_msg "操作" "Action")" \
                        TRUE  "$(tr_msg "更新 / 重新安装" "Reinstall / Update")" \
                        FALSE "$(tr_msg "卸载 DMRun 客户端" "Uninstall DMRun Client")" \
                        2>/dev/null) || exit 0
                    [[ "$choice" == *"卸载"* || "$choice" == *"Uninstall"* ]] && ACTION="uninstall"
                    ;;
                yad)
                    local choice=""
                    choice=$(yad --list --radiolist --width=500 --height=260 \
                        --title="$title" --text="$prompt_exist" \
                        --column="" --column="$(tr_msg "操作" "Action")" \
                        TRUE  "$(tr_msg "更新 / 重新安装" "Reinstall / Update")" \
                        FALSE "$(tr_msg "卸载 DMRun 客户端" "Uninstall DMRun Client")" \
                        --print-column=2 --separator="" 2>/dev/null) || exit 0
                    [[ "$choice" == *"卸载"* || "$choice" == *"Uninstall"* ]] && ACTION="uninstall"
                    ;;
                kdialog)
                    local choice=""
                    choice=$(kdialog --radiolist "$prompt_exist" \
                        install   "$(tr_msg "更新 / 重新安装" "Reinstall / Update")" on \
                        uninstall "$(tr_msg "卸载 DMRun 客户端" "Uninstall DMRun Client")" off \
                        --title "$title" 2>/dev/null) || exit 0
                    [[ "$choice" == "uninstall" ]] && ACTION="uninstall"
                    ;;
            esac
        else
            case "$tool" in
                zenity)
                    zenity --question --width=480 --title="$title" \
                        --ok-label="$(tr_msg "安装" "Install")" \
                        --cancel-label="$(tr_msg "取消" "Cancel")" \
                        --text="$summary" 2>/dev/null || exit 0
                    ;;
                yad)
                    yad --question --width=480 --title="$title" \
                        --button="$(tr_msg "取消" "Cancel"):1" \
                        --button="$(tr_msg "安装" "Install"):0" \
                        --text="$summary" 2>/dev/null || exit 0
                    ;;
                kdialog)
                    kdialog --yesno "$summary" --title "$title" \
                        --yes-label "$(tr_msg "安装" "Install")" \
                        --no-label "$(tr_msg "取消" "Cancel")" 2>/dev/null || exit 0
                    ;;
            esac
        fi
    else
        local uninst_q
        uninst_q=$(tr_msg "确定要彻底卸载 DMRun 客户端 (${PREFIX})，并清理桌面图标、环境变量与 dmrun:// 协议吗？" \
                          "Uninstall DMRun Client (${PREFIX}) and remove desktop icons, environment variables, and dmrun:// handlers?")
        case "$tool" in
            zenity)  zenity --question --width=480 --title="$title" --text="$uninst_q" 2>/dev/null || exit 0 ;;
            yad)     yad --question --width=480 --title="$title" --text="$uninst_q" 2>/dev/null || exit 0 ;;
            kdialog) kdialog --yesno "$uninst_q" --title "$title" 2>/dev/null || exit 0 ;;
        esac
    fi

    local log_dir
    log_dir=$(mktemp -d)
    export DEP_OUT_FILE="$log_dir/deps.txt"
    local err_file="$log_dir/err.log"
    local rc=0

    run_action_stream() {
        if [[ "$ACTION" == "uninstall" ]]; then
            perform_uninstall progress 2>"$err_file"
        else
            perform_install progress 2>"$err_file"
        fi
    }

    set +e
    case "$tool" in
        zenity)
            run_action_stream | zenity --progress --width=460 --title="$title" \
                --percentage=0 --auto-close --no-cancel 2>/dev/null
            rc=${PIPESTATUS[0]}
            ;;
        yad)
            run_action_stream | yad --progress --width=460 --title="$title" \
                --percentage=0 --auto-close --no-buttons 2>/dev/null
            rc=${PIPESTATUS[0]}
            ;;
        kdialog)
            local dbus_ref=""
            dbus_ref=$(kdialog --progressbar "$(tr_msg "正在处理..." "Working...")" 100 --title "$title" 2>/dev/null || true)
            rc=0
            while IFS= read -r line; do
                if [[ "$line" == RC=* ]]; then
                    rc="${line#RC=}"
                elif [[ "$line" =~ ^[0-9]+$ && -n "$dbus_ref" ]] && command -v qdbus >/dev/null 2>&1; then
                    # shellcheck disable=SC2086
                    qdbus $dbus_ref Set "" value "$line" >/dev/null 2>&1 || true
                elif [[ "$line" == "# "* && -n "$dbus_ref" ]] && command -v qdbus >/dev/null 2>&1; then
                    # shellcheck disable=SC2086
                    qdbus $dbus_ref setLabelText "${line#\# }" >/dev/null 2>&1 || true
                fi
            done < <(run_action_stream; echo "RC=$?")
            if [[ -n "$dbus_ref" ]] && command -v qdbus >/dev/null 2>&1; then
                # shellcheck disable=SC2086
                qdbus $dbus_ref close >/dev/null 2>&1 || true
            fi
            ;;
    esac
    set -e

    if (( rc != 0 )); then
        local err_msg
        err_msg=$(cat "$err_file" 2>/dev/null || true)
        err_msg="${err_msg:-$(tr_msg "执行过程中发生未知错误。" "An unexpected error occurred.")}"
        case "$tool" in
            zenity)  zenity --error --width=520 --title="$title" --text="$err_msg" 2>/dev/null || true ;;
            yad)     yad --error --width=520 --title="$title" --text="$err_msg" 2>/dev/null || true ;;
            kdialog) kdialog --error "$err_msg" --title "$title" 2>/dev/null || true ;;
        esac
        rm -rf -- "$log_dir"
        exit "$rc"
    fi

    if [[ "$ACTION" == "uninstall" ]]; then
        local done_u
        done_u=$(tr_msg "DMRun 客户端已彻底卸载，所有桌面图标、环境变量与协议均已清理干净。" \
                        "DMRun Client has been cleanly uninstalled.")
        case "$tool" in
            zenity)  zenity --info --width=440 --title="$title" --text="$done_u" 2>/dev/null || true ;;
            yad)     yad --info --width=440 --title="$title" --text="$done_u" 2>/dev/null || true ;;
            kdialog) kdialog --msgbox "$done_u" --title "$title" 2>/dev/null || true ;;
        esac
        rm -rf -- "$log_dir"
        exit 0
    fi

    local dep_rc=0 dep_note=""
    [[ -f "${DEP_OUT_FILE}.rc" ]] && dep_rc=$(cat "${DEP_OUT_FILE}.rc")
    [[ -f "$DEP_OUT_FILE" ]] && dep_note=$(cat "$DEP_OUT_FILE")

    local done_msg
    if (( IS_ZH )); then
        done_msg="DMRun 客户端 v${DMRUN_VERSION} 安装完成！

安装路径：${PREFIX}"
        if (( dep_rc != 0 )) && [[ -n "$dep_note" ]]; then
            done_msg="${done_msg}

⚠ 依赖提示：
${dep_note}"
        fi
        done_msg="${done_msg}

是否现在启动 DMRun 客户端？"
    else
        done_msg="DMRun Client v${DMRUN_VERSION} installed successfully!

Install path: ${PREFIX}"
        if (( dep_rc != 0 )) && [[ -n "$dep_note" ]]; then
            done_msg="${done_msg}

Warning (missing system libs):
${dep_note}"
        fi
        done_msg="${done_msg}

Launch DMRun Client now?"
    fi

    local launch_now=0
    case "$tool" in
        zenity)
            zenity --question --width=520 --title="$title" \
                --ok-label="$(tr_msg "立即启动" "Launch Now")" \
                --cancel-label="$(tr_msg "完成" "Close")" \
                --text="$done_msg" 2>/dev/null && launch_now=1 || true
            ;;
        yad)
            yad --question --width=520 --title="$title" \
                --button="$(tr_msg "完成" "Close"):1" \
                --button="$(tr_msg "立即启动" "Launch Now"):0" \
                --text="$done_msg" 2>/dev/null && launch_now=1 || true
            ;;
        kdialog)
            kdialog --yesno "$done_msg" --title "$title" \
                --yes-label "$(tr_msg "立即启动" "Launch Now")" \
                --no-label "$(tr_msg "完成" "Close")" 2>/dev/null && launch_now=1 || true
            ;;
    esac

    rm -rf -- "$log_dir"
    if (( launch_now )) && [[ -x "$PREFIX/dmrun-client-launcher.sh" ]]; then
        nohup "$PREFIX/dmrun-client-launcher.sh" >/dev/null 2>&1 &
    fi
    exit 0
}

# ---------------------------------------------------------------------------
# Entry dispatch: GUI when desktop session present, graceful CLI fallback
# ---------------------------------------------------------------------------
if (( ! FORCE_CLI )) && [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then
    if GUI_TOOL=$(detect_gui_tool); then
        run_gui "$GUI_TOOL"
    elif [[ ! -t 0 ]]; then
        # Double-clicked from file manager without zenity/kdialog/yad: open terminal or run unattended.
        for term in x-terminal-emulator gnome-terminal konsole xfce4-terminal kitty alacritty xterm; do
            if command -v "$term" >/dev/null 2>&1; then
                case "$term" in
                    gnome-terminal) exec "$term" -- "$SELF" --cli ;;
                    *)              exec "$term" -e "$SELF" --cli ;;
                esac
            fi
        done
        ASSUME_YES=1
    fi
fi

# CLI Mode
echo "================================================================"
if (( IS_ZH )); then
    echo " DMRun 客户端 Linux 安装程序 v${DMRUN_VERSION} (${DMRUN_ARCH})"
else
    echo " DMRun Client Linux Installer v${DMRUN_VERSION} (${DMRUN_ARCH})"
fi
echo "================================================================"

if [[ "$ACTION" == "uninstall" ]]; then
    if (( ! ASSUME_YES )) && [[ -t 0 ]]; then
        if (( IS_ZH )); then
            read -r -p "确定卸载 DMRun 客户端 ($PREFIX)？[y/N] " reply
        else
            read -r -p "Uninstall DMRun Client ($PREFIX)? [y/N] " reply
        fi
        [[ "$reply" =~ ^[Yy]$ ]] || { echo "$(tr_msg "已取消。" "Cancelled.")"; exit 0; }
    fi
    perform_uninstall
else
    if (( ! ASSUME_YES )) && [[ -t 0 ]]; then
        if (( IS_ZH )); then
            echo "安装模式: $MODE"
            echo "安装目录: $PREFIX"
            read -r -p "按回车或输入 y 开始安装 [Y/n] " reply
        else
            echo "Mode:       $MODE"
            echo "Prefix:     $PREFIX"
            read -r -p "Proceed with installation? [Y/n] " reply
        fi
        [[ -z "$reply" || "$reply" =~ ^[Yy]$ ]] || { echo "$(tr_msg "已取消。" "Cancelled.")"; exit 0; }
    fi
    perform_install
    if [[ ! -t 1 && -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]] && command -v notify-send >/dev/null 2>&1; then
        notify-send "$APP_DISPLAY_NAME" "$(tr_msg "安装完成！可在桌面或应用菜单中启动。" "Installation complete! Launch from Desktop or Application Menu.")" 2>/dev/null || true
    fi
fi
exit 0
__DMRUN_ARCHIVE_BELOW__
