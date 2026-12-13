#!/usr/bin/env bash
# Universal Cross-Distro Linux System Integration & Dependency Checker for DMRun Client.
#
# Shared by:
#   - dmrun-client-linux-x86_64-installer.run (self-extracting one-click installer)
#   - DMRun-Client-x86_64.AppImage (AppRun --install / --uninstall)
#   - Standalone portable installs & uninstall.sh
#
# Subcommands:
#   install     Register desktop entry, desktop shortcut, multi-size icons, PATH/env,
#               and dmrun:// + dmruns:// URL protocol handlers (idempotent).
#   uninstall   Cleanly remove every registered artifact and shell block (optionally
#               removing the install prefix with --remove-prefix).
#   check-deps  Inspect distro + ELF shared library availability and print exact
#               one-line distro install command if any runtime library is missing.
#   detect-distro
#               Print "<family>|<id>|<pretty_name>".

set -euo pipefail

APP_ID="dmrun-client"
APP_NAME="DMRun Client"
APP_NAME_ZH="DMRun 客户端"
APP_COMMENT="Cross-platform Vulkan / wgpu desktop client for DMRun & SS13"
APP_COMMENT_ZH="DMRun / SS13 跨平台桌面客户端（支持 dmrun:// 与 dmruns:// 协议）"
MARKER_BEGIN="# >>> dmrun-client >>>"
MARKER_END="# <<< dmrun-client <<<"
ICON_SIZES=(32 48 64 128 256 512 1024)

is_zh_locale() {
    local loc="${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}"
    [[ "$loc" == zh* || "$loc" == ZH* ]]
}

# ---------------------------------------------------------------------------
# Distro detection & runtime dependency diagnostics
# ---------------------------------------------------------------------------
detect_distro() {
    local id="unknown" id_like="" pretty="Linux"
    if [[ -r /etc/os-release ]]; then
        id=$(awk -F= '/^ID=/{sub(/^[^=]*=/,""); gsub(/^"|"$/,""); print; exit}' /etc/os-release 2>/dev/null || echo "unknown")
        id_like=$(awk -F= '/^ID_LIKE=/{sub(/^[^=]*=/,""); gsub(/^"|"$/,""); print; exit}' /etc/os-release 2>/dev/null || true)
        pretty=$(awk -F= '/^PRETTY_NAME=/{sub(/^[^=]*=/,""); gsub(/^"|"$/,""); print; exit}' /etc/os-release 2>/dev/null || echo "Linux")
    fi
    local combined=" ${id,,} ${id_like,,} "
    local family="generic"
    if [[ "$id" == "nixos" || -d /run/current-system/sw || -d /etc/nixos ]]; then
        family="nixos"
    elif [[ "$combined" == *" debian "* || "$combined" == *" ubuntu "* || "$combined" == *" linuxmint "* || "$combined" == *" pop "* ]]; then
        family="debian"
    elif [[ "$combined" == *" fedora "* || "$combined" == *" rhel "* || "$combined" == *" centos "* || "$combined" == *" rocky "* || "$combined" == *" almalinux "* || "$combined" == *" nobara "* ]]; then
        family="fedora"
    elif [[ "$combined" == *" arch "* || "$combined" == *" manjaro "* || "$combined" == *" endeavouros "* || "$combined" == *" cachyos "* || "$combined" == *" steamos "* ]]; then
        family="arch"
    elif [[ "$combined" == *" suse "* || "$combined" == *" opensuse "* || "$combined" == *" sles "* ]]; then
        family="suse"
    elif [[ "$combined" == *" alpine "* ]]; then
        family="alpine"
    fi
    printf '%s|%s|%s\n' "$family" "$id" "$pretty"
}

distro_install_cmd() {
    local family="$1"
    shift
    # Remaining args are logical tags: webkit, gtk3, alsa, vulkan, xdg
    local need_webkit=0 need_gtk=0 need_alsa=0 need_vulkan=0 need_xdg=0
    local tag
    for tag in "$@"; do
        case "$tag" in
            webkit) need_webkit=1 ;;
            gtk3)   need_gtk=1 ;;
            alsa)   need_alsa=1 ;;
            vulkan) need_vulkan=1 ;;
            xdg)    need_xdg=1 ;;
        esac
    done

    local pkgs=()
    case "$family" in
        debian)
            (( need_webkit )) && pkgs+=(libwebkit2gtk-4.1-0)
            (( need_gtk ))    && pkgs+=(libgtk-3-0)
            (( need_alsa ))   && pkgs+=(libasound2)
            (( need_vulkan )) && pkgs+=(libvulkan1 mesa-vulkan-drivers)
            (( need_xdg ))    && pkgs+=(xdg-utils)
            (( ${#pkgs[@]} > 0 )) && printf 'sudo apt update && sudo apt install -y %s\n' "${pkgs[*]}"
            ;;
        fedora)
            (( need_webkit )) && pkgs+=(webkit2gtk4.1)
            (( need_gtk ))    && pkgs+=(gtk3)
            (( need_alsa ))   && pkgs+=(alsa-lib)
            (( need_vulkan )) && pkgs+=(vulkan-loader mesa-vulkan-drivers)
            (( need_xdg ))    && pkgs+=(xdg-utils)
            (( ${#pkgs[@]} > 0 )) && printf 'sudo dnf install -y %s\n' "${pkgs[*]}"
            ;;
        arch)
            (( need_webkit )) && pkgs+=(webkit2gtk-4.1)
            (( need_gtk ))    && pkgs+=(gtk3)
            (( need_alsa ))   && pkgs+=(alsa-lib)
            (( need_vulkan )) && pkgs+=(vulkan-icd-loader)
            (( need_xdg ))    && pkgs+=(xdg-utils)
            (( ${#pkgs[@]} > 0 )) && printf 'sudo pacman -S --needed %s\n' "${pkgs[*]}"
            ;;
        suse)
            (( need_webkit )) && pkgs+=(libwebkit2gtk-4_1-0)
            (( need_gtk ))    && pkgs+=(libgtk-3-0)
            (( need_alsa ))   && pkgs+=(libasound2)
            (( need_vulkan )) && pkgs+=(libvulkan1 Mesa-vulkan-device-select)
            (( need_xdg ))    && pkgs+=(xdg-utils)
            (( ${#pkgs[@]} > 0 )) && printf 'sudo zypper install -y %s\n' "${pkgs[*]}"
            ;;
        alpine)
            (( need_webkit )) && pkgs+=(webkit2gtk-4.1)
            (( need_gtk ))    && pkgs+=(gtk+3.0)
            (( need_alsa ))   && pkgs+=(alsa-lib)
            (( need_vulkan )) && pkgs+=(vulkan-loader)
            (( need_xdg ))    && pkgs+=(xdg-utils)
            (( ${#pkgs[@]} > 0 )) && printf 'sudo apk add %s\n' "${pkgs[*]}"
            ;;
        nixos)
            printf 'NixOS: run via installed dmrun-client launcher (auto-detects /run/opengl-driver/lib and /nix/store ELF64 libs; enable programs.nix-ld.enable = true for FHS binaries)\n'
            ;;
        *)
            (( need_webkit )) && pkgs+=(webkit2gtk-4.1)
            (( need_gtk ))    && pkgs+=(gtk3)
            (( need_alsa ))   && pkgs+=(alsa-lib)
            (( need_vulkan )) && pkgs+=(vulkan-loader)
            (( need_xdg ))    && pkgs+=(xdg-utils)
            (( ${#pkgs[@]} > 0 )) && printf 'Install runtime packages for your distro: %s\n' "${pkgs[*]}"
            ;;
    esac
}

check_deps() {
    local bin_path="${1:-}"
    local quiet="${2:-0}"

    local distro_info family id pretty
    distro_info=$(detect_distro)
    IFS='|' read -r family id pretty <<< "$distro_info"

    local missing_libs=()
    local missing_tags=()
    _add_tag() {
        local t="$1" e
        for e in "${missing_tags[@]+"${missing_tags[@]}"}"; do
            [[ "$e" == "$t" ]] && return 0
        done
        missing_tags+=("$t")
    }

    if [[ "$family" == "nixos" ]]; then
        if (( ! quiet )); then
            if is_zh_locale; then
                echo "[dmrun-client] 检测到 NixOS (${pretty})：启动器将自动启用 /run/opengl-driver/lib 与 ELF64 运行库自动发现。"
            else
                echo "[dmrun-client] Detected NixOS (${pretty}): launcher auto-discovers /run/opengl-driver/lib and ELF64 runtime libs."
            fi
        fi
        # Still check if the binary itself has unresolved libs on NixOS
        if [[ -n "$bin_path" && -x "$bin_path" ]] && command -v ldd >/dev/null 2>&1; then
            local ldd_out=""
            ldd_out=$(ldd "$bin_path" 2>/dev/null || true)
            while IFS= read -r line; do
                if [[ "$line" == *"not found"* ]]; then
                    local soname
                    soname=$(awk '{print $1}' <<< "$line")
                    missing_libs+=("$soname")
                fi
            done <<< "$ldd_out"
        fi
        if (( ${#missing_libs[@]} > 0 )); then
            if (( ! quiet )); then
                echo "[dmrun-client] warning: unresolved ELF libs in plain env: ${missing_libs[*]}"
                echo "[dmrun-client] note: run-dmrun-client.sh auto-injects NixOS runtime library paths at launch."
            fi
            return 0
        fi
        return 0
    fi

    # Standard FHS Linux distributions (Debian/Ubuntu, Fedora/RHEL, Arch, openSUSE, Alpine, etc.)
    if [[ -n "$bin_path" && -x "$bin_path" ]] && command -v ldd >/dev/null 2>&1; then
        local ldd_out=""
        ldd_out=$(ldd "$bin_path" 2>/dev/null || true)
        while IFS= read -r line; do
            if [[ "$line" == *"not found"* ]]; then
                local soname
                soname=$(awk '{print $1}' <<< "$line")
                missing_libs+=("$soname")
                case "$soname" in
                    libwebkit2gtk-4.1*|libjavascriptcoregtk-4.1*|libsoup-3.0*) _add_tag webkit ;;
                    libgtk-3*|libgdk-3*) _add_tag gtk3 ;;
                    libasound*) _add_tag alsa ;;
                    libvulkan*) _add_tag vulkan ;;
                esac
            fi
        done <<< "$ldd_out"
    else
        # Fallback check via ldconfig cache when binary is not yet extracted or ldd unavailable.
        if command -v ldconfig >/dev/null 2>&1; then
            local cache=""
            cache=$(ldconfig -p 2>/dev/null || true)
            if [[ -n "$cache" ]]; then
                grep -q 'libwebkit2gtk-4\.1\.so\.0' <<< "$cache" || { missing_libs+=(libwebkit2gtk-4.1.so.0); _add_tag webkit; }
                grep -q 'libgtk-3\.so\.0' <<< "$cache"           || { missing_libs+=(libgtk-3.so.0); _add_tag gtk3; }
                grep -q 'libasound\.so\.2' <<< "$cache"          || { missing_libs+=(libasound.so.2); _add_tag alsa; }
            fi
        fi
    fi

    if (( ${#missing_libs[@]} > 0 )); then
        local cmd
        cmd=$(distro_install_cmd "$family" "${missing_tags[@]}")
        if [[ -z "$cmd" ]]; then
            cmd=$(distro_install_cmd "$family" webkit gtk3 alsa)
        fi
        if is_zh_locale; then
            echo "[dmrun-client] 警告 (${pretty}): 缺少以下系统运行库: ${missing_libs[*]}"
            echo "[dmrun-client] 请执行以下一键安装命令补齐依赖:"
            echo "  $cmd"
        else
            echo "[dmrun-client] warning (${pretty}): missing system runtime libraries: ${missing_libs[*]}"
            echo "[dmrun-client] Install them with:"
            echo "  $cmd"
        fi
        return 1
    fi

    if (( ! quiet )); then
        if is_zh_locale; then
            echo "[dmrun-client] 依赖检查通过 (${pretty})：所有运行库均已就绪。"
        else
            echo "[dmrun-client] Dependency check passed (${pretty}): all linked runtime libraries are present."
        fi
    fi
    return 0
}

# ---------------------------------------------------------------------------
# Path & XDG helpers
# ---------------------------------------------------------------------------
resolve_desktop_dir() {
    # Honor explicit XDG_DESKTOP_DIR (critical for isolated HOME verification!).
    if [[ -n "${XDG_DESKTOP_DIR:-}" ]]; then
        printf '%s\n' "$XDG_DESKTOP_DIR"
        return 0
    fi
    local cfg_home="${XDG_CONFIG_HOME:-$HOME/.config}"
    local user_dirs="$cfg_home/user-dirs.dirs"
    if [[ -r "$user_dirs" ]]; then
        local val=""
        val=$(awk -F= '/^[[:space:]]*XDG_DESKTOP_DIR=/ {
            sub(/^[^=]*=/, "");
            gsub(/^"|"$|\r$/, "");
            print;
            exit
        }' "$user_dirs" 2>/dev/null || true)
        if [[ -n "$val" ]]; then
            val="${val/\$HOME/$HOME}"
            printf '%s\n' "$val"
            return 0
        fi
    fi
    if command -v xdg-user-dir >/dev/null 2>&1; then
        local d=""
        d=$(xdg-user-dir DESKTOP 2>/dev/null || true)
        if [[ -n "$d" && "$d" != "$HOME" ]]; then
            printf '%s\n' "$d"
            return 0
        fi
    fi
    printf '%s\n' "$HOME/Desktop"
}

desktop_escape_exec_arg() {
    # Freedesktop Desktop Entry Spec Exec quoting for paths with spaces/special chars.
    local s="$1"
    if [[ "$s" =~ [[:space:]\"\`\$\\\'\&\|\;\<\>\(\)\*\?\~\[\]\#] ]]; then
        s="${s//\\/\\\\}"
        s="${s//\"/\\\"}"
        s="${s//\`/\\\`}"
        s="${s//\$/\\\$}"
        printf '"%s"' "$s"
    else
        printf '%s' "$s"
    fi
}

# ---------------------------------------------------------------------------
# Idempotent shell RC block & mimeapps.list editors (pure POSIX/awk, zero deps)
# ---------------------------------------------------------------------------
update_shell_rc_block() {
    local rc_file="$1"
    local prefix_dir="$2"
    local bin_dir="$3"
    local created_out_var="${4:-}"

    local existed=1
    if [[ ! -f "$rc_file" ]]; then
        existed=0
        mkdir -p -- "$(dirname -- "$rc_file")"
        : > "$rc_file"
    fi

    local tmp
    tmp=$(mktemp)
    awk -v begin="$MARKER_BEGIN" -v end="$MARKER_END" '
        $0 == begin { skip = 1; next }
        $0 == end   { skip = 0; next }
        !skip       { print }
    ' "$rc_file" > "$tmp"

    # Trim trailing blank lines cleanly before appending the managed block.
    if [[ -s "$tmp" ]]; then
        printf '\n' >> "$tmp"
    fi
    cat >> "$tmp" <<EOF
${MARKER_BEGIN}
export DMRUN_CLIENT_HOME="${prefix_dir}"
case ":\${PATH}:" in
    *":${bin_dir}:"*) ;;
    *) export PATH="${bin_dir}:\${PATH}" ;;
esac
${MARKER_END}
EOF
    mv -f -- "$tmp" "$rc_file"
    if [[ -n "$created_out_var" && "$existed" == "0" ]]; then
        printf -v "$created_out_var" '%s' "1"
    fi
}

remove_shell_rc_block() {
    local rc_file="$1"
    local created_by_installer="${2:-0}"

    [[ -f "$rc_file" ]] || return 0
    local tmp
    tmp=$(mktemp)
    awk -v begin="$MARKER_BEGIN" -v end="$MARKER_END" '
        $0 == begin { skip = 1; next }
        $0 == end   { skip = 0; next }
        !skip       { print }
    ' "$rc_file" > "$tmp"

    # Remove trailing empty lines left behind by our block.
    awk '
        { lines[NR] = $0 }
        /[^[:space:]]/ { last_nonempty = NR }
        END {
            for (i = 1; i <= last_nonempty; i++) print lines[i]
        }
    ' "$tmp" > "${tmp}.clean"
    mv -f -- "${tmp}.clean" "$tmp"

    if [[ ! -s "$tmp" && "$created_by_installer" == "1" ]]; then
        rm -f -- "$tmp" "$rc_file"
    else
        mv -f -- "$tmp" "$rc_file"
    fi
}

register_mimeapps_entries() {
    local mime_file="$1"
    local desktop_id="$2"
    mkdir -p -- "$(dirname -- "$mime_file")"

    local tmp
    tmp=$(mktemp)
    if [[ -f "$mime_file" ]]; then
        awk -v desk="$desktop_id" '
            BEGIN {
                in_def = 0
                saw_def = 0
                saw_dmrun = 0
                saw_dmruns = 0
            }
            /^\[Default Applications\][[:space:]]*$/ {
                in_def = 1
                saw_def = 1
                print
                next
            }
            /^\[/ {
                if (in_def) {
                    if (!saw_dmrun)  print "x-scheme-handler/dmrun=" desk
                    if (!saw_dmruns) print "x-scheme-handler/dmruns=" desk
                    saw_dmrun = 1
                    saw_dmruns = 1
                    in_def = 0
                }
                print
                next
            }
            in_def && /^x-scheme-handler\/dmrun=/ {
                print "x-scheme-handler/dmrun=" desk
                saw_dmrun = 1
                next
            }
            in_def && /^x-scheme-handler\/dmruns=/ {
                print "x-scheme-handler/dmruns=" desk
                saw_dmruns = 1
                next
            }
            { print }
            END {
                if (in_def) {
                    if (!saw_dmrun)  print "x-scheme-handler/dmrun=" desk
                    if (!saw_dmruns) print "x-scheme-handler/dmruns=" desk
                } else if (!saw_def) {
                    if (NR > 0) print ""
                    print "[Default Applications]"
                    print "x-scheme-handler/dmrun=" desk
                    print "x-scheme-handler/dmruns=" desk
                }
            }
        ' "$mime_file" > "$tmp"
    else
        cat > "$tmp" <<EOF
[Default Applications]
x-scheme-handler/dmrun=${desktop_id}
x-scheme-handler/dmruns=${desktop_id}
EOF
    fi
    mv -f -- "$tmp" "$mime_file"
}

unregister_mimeapps_entries() {
    local mime_file="$1"
    local desktop_id="$2"
    [[ -f "$mime_file" ]] || return 0

    local tmp
    tmp=$(mktemp)
    # Remove dmrun-client.desktop from x-scheme-handler/dmrun and x-scheme-handler/dmruns lines,
    # preserving any other handlers on the same line, and drop empty sections afterward.
    awk -v desk="$desktop_id" '
        /^x-scheme-handler\/dmruns?=/ {
            eq = index($0, "=")
            key = substr($0, 1, eq)
            val = substr($0, eq + 1)
            n = split(val, parts, ";")
            out = ""
            for (i = 1; i <= n; i++) {
                if (parts[i] != "" && parts[i] != desk) {
                    out = (out == "" ? parts[i] : out ";" parts[i])
                }
            }
            if (out != "") {
                if (substr(val, length(val), 1) == ";") out = out ";"
                print key out
            }
            next
        }
        { print }
    ' "$mime_file" > "$tmp"

    # Drop any [Default Applications] or [Added Associations] section that became completely empty.
    awk '
        function flush_sec() {
            if (!have_sec) return
            if (sec_nonempty || (sec_header != "[Default Applications]" && sec_header != "[Added Associations]")) {
                print sec_header
                for (i = 1; i <= sec_len; i++) print sec_lines[i]
            }
        }
        /^\[.*\]$/ {
            flush_sec()
            have_sec = 1
            sec_header = $0
            sec_len = 0
            sec_nonempty = 0
            delete sec_lines
            next
        }
        {
            if (!have_sec) {
                if ($0 ~ /[^[:space:]]/) print
            } else {
                sec_lines[++sec_len] = $0
                if ($0 ~ /[^[:space:]]/) sec_nonempty = 1
            }
        }
        END { flush_sec() }
    ' "$tmp" > "${tmp}.clean"
    mv -f -- "${tmp}.clean" "$tmp"

    if [[ ! -s "$tmp" ]] || ! grep -q '[^[:space:]]' "$tmp"; then
        rm -f -- "$tmp" "$mime_file"
    else
        mv -f -- "$tmp" "$mime_file"
    fi
}

# ---------------------------------------------------------------------------
# Desktop entry writer
# ---------------------------------------------------------------------------
write_desktop_file() {
    local dst="$1"
    local exec_launcher="$2"
    local uninstall_cmd="${3:-}"
    local uninstall_args="${4:-}"

    local escaped_exec escaped_uninst
    escaped_exec=$(desktop_escape_exec_arg "$exec_launcher")

    mkdir -p -- "$(dirname -- "$dst")"
    cat > "$dst" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=${APP_NAME}
Name[zh_CN]=${APP_NAME_ZH}
GenericName=Space Station 13 Client
GenericName[zh_CN]=13 号空间站客户端
Comment=${APP_COMMENT}
Comment[zh_CN]=${APP_COMMENT_ZH}
Exec=${escaped_exec} %u
TryExec=${exec_launcher}
Icon=${APP_ID}
Terminal=false
Categories=Game;
Keywords=SS13;Space Station 13;BYOND;DMRun;
MimeType=x-scheme-handler/dmrun;x-scheme-handler/dmruns;
StartupNotify=true
StartupWMClass=${APP_ID}
Actions=LaunchGI;$( [[ -n "$uninstall_cmd" ]] && printf 'Uninstall;' )

[Desktop Action LaunchGI]
Name=Launch with 2D Radiance Cascades GI
Name[zh_CN]=开启 2D 全局光照 (GI) 启动
Exec=${escaped_exec} --gi
EOF

    if [[ -n "$uninstall_cmd" ]]; then
        escaped_uninst=$(desktop_escape_exec_arg "$uninstall_cmd")
        cat >> "$dst" <<EOF

[Desktop Action Uninstall]
Name=Uninstall DMRun Client
Name[zh_CN]=卸载 DMRun 客户端
Exec=${escaped_uninst}${uninstall_args:+ ${uninstall_args}}
EOF
    fi
    chmod 0644 -- "$dst"
}

# ---------------------------------------------------------------------------
# Icon installer (copies pre-rendered hicolor icons or invokes make-icons.py)
# ---------------------------------------------------------------------------
install_icons() {
    local icons_src="$1"
    local target_hicolor="$2"

    mkdir -p -- "$target_hicolor"
    local installed=0
    local sz src_png dst_png
    for sz in "${ICON_SIZES[@]}"; do
        src_png="$icons_src/${sz}x${sz}/apps/${APP_ID}.png"
        if [[ -f "$src_png" ]]; then
            dst_png="$target_hicolor/${sz}x${sz}/apps/${APP_ID}.png"
            mkdir -p -- "$(dirname -- "$dst_png")"
            install -m 0644 -- "$src_png" "$dst_png"
            installed=$((installed + 1))
        fi
    done

    # Fallback: generate multi-size icons on the fly if only a single PNG was provided.
    if (( installed < 5 )); then
        local single_png=""
        for cand in \
            "$icons_src/1024x1024/apps/${APP_ID}.png" \
            "$icons_src/app-icon.png" \
            "$icons_src"
        do
            if [[ -f "$cand" ]]; then
                single_png="$cand"
                break
            fi
        done
        local script_dir
        script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
        if [[ -n "$single_png" && -f "$script_dir/make-icons.py" ]] && command -v python3 >/dev/null 2>&1; then
            python3 "$script_dir/make-icons.py" "$single_png" "$target_hicolor" \
                --name "$APP_ID" --sizes 32,48,64,128,256 >/dev/null 2>&1 || true
        elif [[ -n "$single_png" ]]; then
            for sz in 32 48 64 128 256; do
                dst_png="$target_hicolor/${sz}x${sz}/apps/${APP_ID}.png"
                if [[ ! -f "$dst_png" ]]; then
                    mkdir -p -- "$(dirname -- "$dst_png")"
                    install -m 0644 -- "$single_png" "$dst_png"
                fi
            done
        fi
    fi
}

refresh_desktop_caches() {
    local apps_dir="$1"
    local hicolor_dir="$2"
    if command -v update-desktop-database >/dev/null 2>&1 && [[ -d "$apps_dir" ]]; then
        update-desktop-database -q "$apps_dir" 2>/dev/null || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1 && [[ -d "$hicolor_dir" ]]; then
        gtk-update-icon-cache -q -f -t "$hicolor_dir" 2>/dev/null || true
    fi
}

# ---------------------------------------------------------------------------
# Subcommand: install
# ---------------------------------------------------------------------------
cmd_install() {
    local mode="user"
    local prefix=""
    local launcher=""
    local icons_src=""
    local bin_path=""
    local uninstall_cmd=""
    local uninstall_args=""
    local version="0.1.0"
    local do_desktop_shortcut=1
    local do_env=1
    local do_mime=1
    local quiet=0

    while [[ $# -gt 0 ]]; do
        case "$1" in
            --system) mode="system"; shift ;;
            --user) mode="user"; shift ;;
            --prefix) prefix="$2"; shift 2 ;;
            --launcher) launcher="$2"; shift 2 ;;
            --icons-src) icons_src="$2"; shift 2 ;;
            --bin) bin_path="$2"; shift 2 ;;
            --uninstall-cmd) uninstall_cmd="$2"; shift 2 ;;
            --uninstall-args) uninstall_args="$2"; shift 2 ;;
            --version) version="$2"; shift 2 ;;
            --no-desktop-shortcut) do_desktop_shortcut=0; shift ;;
            --no-env) do_env=0; shift ;;
            --no-mime) do_mime=0; shift ;;
            --quiet|-q) quiet=1; shift ;;
            *) echo "error: unknown install option: $1" >&2; return 2 ;;
        esac
    done

    local data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    local config_home="${XDG_CONFIG_HOME:-$HOME/.config}"

    local bin_dir apps_dir hicolor_dir desktop_shortcut=""
    if [[ "$mode" == "system" ]]; then
        prefix="${prefix:-/opt/dmrun-client}"
        bin_dir="/usr/local/bin"
        apps_dir="/usr/share/applications"
        hicolor_dir="/usr/share/icons/hicolor"
        do_desktop_shortcut=0
    else
        prefix="${prefix:-$data_home/dmrun-client}"
        bin_dir="$HOME/.local/bin"
        apps_dir="$data_home/applications"
        hicolor_dir="$data_home/icons/hicolor"
    fi

    launcher="${launcher:-$prefix/run-dmrun-client.sh}"
    icons_src="${icons_src:-$prefix/share/icons/hicolor}"
    bin_path="${bin_path:-$prefix/bin/dmrun-client}"
    if [[ -z "$uninstall_cmd" && -x "$prefix/uninstall.sh" ]]; then
        uninstall_cmd="$prefix/uninstall.sh"
    fi

    # 1. Multi-size Freedesktop hicolor icons
    install_icons "$icons_src" "$hicolor_dir"

    # 2. Application menu .desktop entry (includes dmrun:// & dmruns:// MimeType)
    local app_desktop="$apps_dir/${APP_ID}.desktop"
    write_desktop_file "$app_desktop" "$launcher" "$uninstall_cmd" "$uninstall_args"

    # 3. Clickable Desktop shortcut (user install)
    if (( do_desktop_shortcut )) && [[ "$mode" == "user" ]]; then
        local desktop_dir
        desktop_dir=$(resolve_desktop_dir)
        mkdir -p -- "$desktop_dir"
        desktop_shortcut="$desktop_dir/${APP_ID}.desktop"
        cp -f -- "$app_desktop" "$desktop_shortcut"
        chmod 0755 -- "$desktop_shortcut"
        if command -v gio >/dev/null 2>&1; then
            gio set --type=string "$desktop_shortcut" metadata::trusted true 2>/dev/null \
                || gio set "$desktop_shortcut" metadata::trusted true 2>/dev/null \
                || true
        fi
    fi

    # 4. PATH symlink & Environment Variables (DMRUN_CLIENT_HOME + PATH)
    local bin_link="$bin_dir/${APP_ID}"
    mkdir -p -- "$bin_dir"
    ln -sfn -- "$launcher" "$bin_link"

    local envd_file="" fish_file="" profile_d_file=""
    local created_profile=0 created_bashrc=0 created_zshrc=0
    local touched_rcs=()

    # Preserve created_* flags across idempotent reinstalls so uninstall still knows
    # whether a shell RC file originally belonged to the user or was created by us.
    if [[ -r "$prefix/.dmrun-install-manifest" ]]; then
        while IFS='=' read -r mk mv; do
            case "$mk" in
                CREATED_PROFILE) created_profile="$mv" ;;
                CREATED_BASHRC)  created_bashrc="$mv" ;;
                CREATED_ZSHRC)   created_zshrc="$mv" ;;
            esac
        done < "$prefix/.dmrun-install-manifest"
    fi

    if (( do_env )); then
        if [[ "$mode" == "system" ]]; then
            profile_d_file="/etc/profile.d/${APP_ID}.sh"
            mkdir -p -- /etc/profile.d
            cat > "$profile_d_file" <<EOF
# Managed by dmrun-client installer
export DMRUN_CLIENT_HOME="${prefix}"
case ":\${PATH}:" in
    *":${bin_dir}:"*) ;;
    *) export PATH="${bin_dir}:\${PATH}" ;;
esac
EOF
            chmod 0644 -- "$profile_d_file"

            envd_file="/etc/environment.d/${APP_ID}.conf"
            mkdir -p -- /etc/environment.d
            cat > "$envd_file" <<EOF
# Managed by dmrun-client installer
DMRUN_CLIENT_HOME=${prefix}
PATH=${bin_dir}:\${PATH}
EOF
            chmod 0644 -- "$envd_file"
        else
            # systemd / Wayland / X11 desktop session environment.d
            envd_file="$config_home/environment.d/${APP_ID}.conf"
            mkdir -p -- "$(dirname -- "$envd_file")"
            cat > "$envd_file" <<EOF
# Managed by dmrun-client installer
DMRUN_CLIENT_HOME=${prefix}
PATH=${bin_dir}:\${PATH}
EOF
            chmod 0644 -- "$envd_file"

            # POSIX / Bash / Zsh rc blocks (idempotent)
            update_shell_rc_block "$HOME/.profile" "$prefix" "$bin_dir" created_profile
            touched_rcs+=("$HOME/.profile")
            update_shell_rc_block "$HOME/.bashrc" "$prefix" "$bin_dir" created_bashrc
            touched_rcs+=("$HOME/.bashrc")
            if [[ -f "$HOME/.zshrc" || "${SHELL:-}" == */zsh ]]; then
                update_shell_rc_block "$HOME/.zshrc" "$prefix" "$bin_dir" created_zshrc
                touched_rcs+=("$HOME/.zshrc")
            fi

            # Fish shell (when Fish config dir exists or fish is installed)
            if [[ -d "$config_home/fish" ]] || command -v fish >/dev/null 2>&1; then
                fish_file="$config_home/fish/conf.d/${APP_ID}.fish"
                mkdir -p -- "$(dirname -- "$fish_file")"
                cat > "$fish_file" <<EOF
# Managed by dmrun-client installer
set -gx DMRUN_CLIENT_HOME "${prefix}"
if not contains -- "${bin_dir}" \$PATH
    set -gx PATH "${bin_dir}" \$PATH
end
EOF
                chmod 0644 -- "$fish_file"
            fi
        fi
    fi

    # 5. dmrun:// & dmruns:// URL protocol registration
    local mime_file=""
    if (( do_mime )); then
        if [[ "$mode" == "user" ]]; then
            mime_file="$config_home/mimeapps.list"
            if command -v xdg-mime >/dev/null 2>&1; then
                xdg-mime default "${APP_ID}.desktop" x-scheme-handler/dmrun 2>/dev/null || true
                xdg-mime default "${APP_ID}.desktop" x-scheme-handler/dmruns 2>/dev/null || true
            fi
            # Always guarantee ~/.config/mimeapps.list records both handlers cleanly.
            register_mimeapps_entries "$mime_file" "${APP_ID}.desktop"
        else
            mime_file="/etc/xdg/mimeapps.list"
            if [[ -w /etc/xdg || -w /etc ]]; then
                register_mimeapps_entries "$mime_file" "${APP_ID}.desktop"
            fi
        fi
    fi

    refresh_desktop_caches "$apps_dir" "$hicolor_dir"

    # 6. Write installation manifest so uninstall is 100% deterministic & clean.
    if [[ -d "$prefix" ]]; then
        local manifest="$prefix/.dmrun-install-manifest"
        cat > "$manifest" <<EOF
MODE=${mode}
VERSION=${version}
PREFIX=${prefix}
LAUNCHER=${launcher}
BIN_LINK=${bin_link}
APP_DESKTOP=${app_desktop}
DESKTOP_SHORTCUT=${desktop_shortcut}
HICOLOR_DIR=${hicolor_dir}
APPS_DIR=${apps_dir}
ENVD_FILE=${envd_file}
FISH_FILE=${fish_file}
PROFILE_D_FILE=${profile_d_file}
MIME_FILE=${mime_file}
DATA_MIME_FILE=${data_home}/applications/mimeapps.list
CREATED_PROFILE=${created_profile}
CREATED_BASHRC=${created_bashrc}
CREATED_ZSHRC=${created_zshrc}
EOF
        chmod 0644 -- "$manifest"
    fi

    if (( ! quiet )); then
        if is_zh_locale; then
            echo "[dmrun-client] 系统集成完成 (${mode}):"
            echo "  启动命令: $bin_link"
            echo "  应用菜单: $app_desktop"
            [[ -n "$desktop_shortcut" ]] && echo "  桌面图标: $desktop_shortcut"
            [[ -n "$envd_file" ]] && echo "  环境变量: $envd_file (DMRUN_CLIENT_HOME=$prefix)"
            [[ -n "$mime_file" ]] && echo "  协议注册: dmrun:// & dmruns:// -> ${APP_ID}.desktop ($mime_file)"
        else
            echo "[dmrun-client] System integration complete (${mode}):"
            echo "  CLI launcher:  $bin_link"
            echo "  App menu:      $app_desktop"
            [[ -n "$desktop_shortcut" ]] && echo "  Desktop icon:  $desktop_shortcut"
            [[ -n "$envd_file" ]] && echo "  Environment:   $envd_file (DMRUN_CLIENT_HOME=$prefix)"
            [[ -n "$mime_file" ]] && echo "  URI protocols: dmrun:// & dmruns:// -> ${APP_ID}.desktop ($mime_file)"
        fi
    fi
}

# ---------------------------------------------------------------------------
# Subcommand: uninstall
# ---------------------------------------------------------------------------
cmd_uninstall() {
    local mode="user"
    local prefix=""
    local remove_prefix=0
    local quiet=0

    while [[ $# -gt 0 ]]; do
        case "$1" in
            --system) mode="system"; shift ;;
            --user) mode="user"; shift ;;
            --prefix) prefix="$2"; shift 2 ;;
            --remove-prefix) remove_prefix=1; shift ;;
            --quiet|-q) quiet=1; shift ;;
            *) echo "error: unknown uninstall option: $1" >&2; return 2 ;;
        esac
    done

    local data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    local config_home="${XDG_CONFIG_HOME:-$HOME/.config}"

    if [[ -z "$prefix" ]]; then
        if [[ "$mode" == "system" ]]; then
            prefix="/opt/dmrun-client"
        else
            prefix="$data_home/dmrun-client"
        fi
    fi

    local bin_link="" app_desktop="" desktop_shortcut="" hicolor_dir="" apps_dir=""
    local envd_file="" fish_file="" profile_d_file="" mime_file="" data_mime_file=""
    local created_profile=0 created_bashrc=0 created_zshrc=0

    local manifest="$prefix/.dmrun-install-manifest"
    if [[ -r "$manifest" ]]; then
        while IFS='=' read -r k v; do
            case "$k" in
                MODE) mode="$v" ;;
                BIN_LINK) bin_link="$v" ;;
                APP_DESKTOP) app_desktop="$v" ;;
                DESKTOP_SHORTCUT) desktop_shortcut="$v" ;;
                HICOLOR_DIR) hicolor_dir="$v" ;;
                APPS_DIR) apps_dir="$v" ;;
                ENVD_FILE) envd_file="$v" ;;
                FISH_FILE) fish_file="$v" ;;
                PROFILE_D_FILE) profile_d_file="$v" ;;
                MIME_FILE) mime_file="$v" ;;
                DATA_MIME_FILE) data_mime_file="$v" ;;
                CREATED_PROFILE) created_profile="$v" ;;
                CREATED_BASHRC) created_bashrc="$v" ;;
                CREATED_ZSHRC) created_zshrc="$v" ;;
            esac
        done < "$manifest"
    fi

    # Fill fallback paths when manifest is absent (e.g. AppImage --uninstall).
    if [[ "$mode" == "system" ]]; then
        bin_link="${bin_link:-/usr/local/bin/${APP_ID}}"
        apps_dir="${apps_dir:-/usr/share/applications}"
        app_desktop="${app_desktop:-$apps_dir/${APP_ID}.desktop}"
        hicolor_dir="${hicolor_dir:-/usr/share/icons/hicolor}"
        envd_file="${envd_file:-/etc/environment.d/${APP_ID}.conf}"
        profile_d_file="${profile_d_file:-/etc/profile.d/${APP_ID}.sh}"
        mime_file="${mime_file:-/etc/xdg/mimeapps.list}"
    else
        bin_link="${bin_link:-$HOME/.local/bin/${APP_ID}}"
        apps_dir="${apps_dir:-$data_home/applications}"
        app_desktop="${app_desktop:-$apps_dir/${APP_ID}.desktop}"
        hicolor_dir="${hicolor_dir:-$data_home/icons/hicolor}"
        envd_file="${envd_file:-$config_home/environment.d/${APP_ID}.conf}"
        fish_file="${fish_file:-$config_home/fish/conf.d/${APP_ID}.fish}"
        mime_file="${mime_file:-$config_home/mimeapps.list}"
        data_mime_file="${data_mime_file:-$data_home/applications/mimeapps.list}"
        if [[ -z "$desktop_shortcut" ]]; then
            local desktop_dir
            desktop_dir=$(resolve_desktop_dir)
            desktop_shortcut="$desktop_dir/${APP_ID}.desktop"
        fi
    fi

    # 1. Remove Desktop shortcut & app menu entry
    if [[ -n "$desktop_shortcut" && -e "$desktop_shortcut" ]]; then
        rm -f -- "$desktop_shortcut"
    fi
    rm -f -- "$app_desktop"

    # 2. Remove all hicolor icons
    local sz
    for sz in "${ICON_SIZES[@]}"; do
        rm -f -- "$hicolor_dir/${sz}x${sz}/apps/${APP_ID}.png"
        rmdir --ignore-fail-on-non-empty "$hicolor_dir/${sz}x${sz}/apps" "$hicolor_dir/${sz}x${sz}" 2>/dev/null || true
    done

    # 3. Remove CLI launcher symlink
    if [[ -L "$bin_link" || -f "$bin_link" ]]; then
        rm -f -- "$bin_link"
    fi

    # 4. Remove environment.d, profile.d, fish conf, and shell RC blocks
    [[ -n "$envd_file" ]] && rm -f -- "$envd_file"
    [[ -n "$fish_file" ]] && rm -f -- "$fish_file"
    [[ -n "$profile_d_file" ]] && rm -f -- "$profile_d_file"

    if [[ "$mode" == "user" ]]; then
        remove_shell_rc_block "$HOME/.profile" "$created_profile"
        remove_shell_rc_block "$HOME/.bashrc" "$created_bashrc"
        remove_shell_rc_block "$HOME/.zshrc" "$created_zshrc"
    fi

    # 5. Remove dmrun:// & dmruns:// bindings from mimeapps.list
    [[ -n "$mime_file" ]] && unregister_mimeapps_entries "$mime_file" "${APP_ID}.desktop"
    [[ -n "$data_mime_file" && "$data_mime_file" != "$mime_file" ]] && \
        unregister_mimeapps_entries "$data_mime_file" "${APP_ID}.desktop"

    refresh_desktop_caches "$apps_dir" "$hicolor_dir"

    # 6. Optionally remove install directory itself (guarded against dangerous paths).
    if (( remove_prefix )) && [[ -n "$prefix" && "$prefix" != "/" && "$prefix" != "$HOME" && "$prefix" != "/opt" && "$prefix" != "/usr" ]]; then
        rm -rf -- "$prefix"
    else
        rm -f -- "$manifest"
    fi

    if (( ! quiet )); then
        if is_zh_locale; then
            echo "[dmrun-client] 卸载完成：已彻底移除桌面图标、环境变量、dmrun:// 协议与安装文件。"
        else
            echo "[dmrun-client] Uninstall complete: removed desktop icons, environment variables, dmrun:// handlers, and installed files."
        fi
    fi
}

main() {
    local sub="${1:-}"
    if [[ -z "$sub" || "$sub" == "-h" || "$sub" == "--help" ]]; then
        sed -n '2,18p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
        return 0
    fi
    shift
    case "$sub" in
        install)       cmd_install "$@" ;;
        uninstall)     cmd_uninstall "$@" ;;
        check-deps)    check_deps "$@" ;;
        detect-distro) detect_distro ;;
        *)
            echo "error: unknown subcommand '$sub' (expected: install|uninstall|check-deps|detect-distro)" >&2
            return 2
            ;;
    esac
}

main "$@"
