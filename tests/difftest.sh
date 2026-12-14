#!/usr/bin/env bash
# Differential test: run each tests/diff/*.dme on BYOND and on dmrun, compare world.log.
# usage: tests/difftest.sh [name...]   (default: all)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
fixture=$here/diff
out=$fixture/out
dmrun=${DMRUN:-"$here/../server/target/release/dmrun"}
# Auto-discover bubblewrap on NixOS when bwrap is not on PATH.
if ! command -v bwrap >/dev/null 2>&1; then
    for bwrap_bin in /nix/store/*-bubblewrap-0.13*/bin /nix/store/*-bubblewrap-*/bin; do
        if [[ -x "$bwrap_bin/bwrap" ]]; then
            export PATH="$bwrap_bin:$PATH"
            break
        fi
    done
fi
# Keep the compiler and daemon on the same BYOND release.
byond_bins=(/nix/store/*-byond-516.1689/bin)
byond_bin=${byond_bins[0]}
if [[ -x "$byond_bin/DreamMaker" ]]; then
    DM=${DM:-$byond_bin/DreamMaker}
    DD=${DD:-$byond_bin/DreamDaemon}
else
    DM=${DM:-DreamMaker}
    DD=${DD:-DreamDaemon}
fi
DM=$(command -v -- "$DM") && DD=$(command -v -- "$DD") || {
    echo "Set DM and DD to a matching DreamMaker and DreamDaemon." >&2
    exit 1
}
DM=$(realpath -s "$DM")
DD=$(realpath -s "$DD")
# Explicit relative paths may be relative to the caller or to the fixture directory.
if path=$(command -v -- "$dmrun"); then
    dmrun=$(realpath -s "$path")
else
    dmrun=$(cd "$fixture" && realpath -s "$dmrun")
fi
oracle=$(sha1sum "$DM" "$DD" | sha1sum | cut -c1-12)

cd "$fixture"
shopt -s nullglob
names=("$@")
if (( ${#names[@]} == 0 )); then
    names=(*.dme)
    names=("${names[@]%.dme}")
fi
if (( ${#names[@]} )); then
    mapfile -t names < <(printf '%s\n' "${names[@]}" | LC_ALL=C sort)
fi
jobs=${DMRUN_DIFF_JOBS:-$(nproc)}
if [[ ! $jobs =~ ^[1-9][0-9]*$ ]]; then
    echo "DMRUN_DIFF_JOBS must be a positive integer." >&2
    exit 2
fi
case_count=${#names[@]}
if (( ${#jobs} > ${#case_count} || jobs > case_count )); then
    jobs=$case_count
fi

mkdir -p "$out"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/dmrun-diff.XXXXXX")
scratch=$(realpath "$scratch")
publish=
declare -A workers=()
cleanup() {
    local worker
    for worker in "${!workers[@]}"; do
        kill -- "-$worker" 2>/dev/null || true
    done
    wait || true
    rm -rf -- "$scratch" "$publish"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
# Staged diagnostics and cache entries must be on the same filesystem as out/.
publish=$(mktemp -d "$out/.publish.XXXXXX")
# A process group per case lets cancellation stop each engine and its timeout.
set -m

# Shared read-only fixture assets staged via zero-copy symlinks per case.
shared_inputs=("$fixture"/*.{dm,dmi,dmf,dmm,txt})
for directory in "$fixture"/*/; do
    dir_clean=${directory%/}
    case $dir_clean in
        "$out"|"$fixture/data") ;;
        *) shared_inputs+=("$dir_clean") ;;
    esac
done
# Also symlink any .dme files referenced via #include from another fixture.
declare -A included_dmes=()
while IFS= read -r inc; do
    if [[ -n $inc && -f "$fixture/$inc" && -z ${included_dmes[$inc]:-} ]]; then
        included_dmes[$inc]=1
        shared_inputs+=("$fixture/$inc")
    fi
done < <(grep -hoE '#include[[:space:]]+"[^"]+\.dme"' "$fixture"/*.dme 2>/dev/null | sed -E 's/.*"([^"]+)".*/\1/' || true)

# Precompute SHA-1 digests of all requested .dme (and matching .dmm) files in bulk.
declare -A dme_sha=() dmm_sha=()
dme_files=() dmm_files=()
for n in "${names[@]}"; do
    if [[ $n != */* && -f $n.dme ]]; then
        dme_files+=("$n.dme")
        if [[ -f $n.dmm ]]; then
            dmm_files+=("$n.dmm")
        fi
    fi
done
if (( ${#dme_files[@]} )); then
    while read -r hash file; do
        dme_sha[${file%.dme}]=${hash:0:12}
    done < <(sha1sum "${dme_files[@]}")
fi
if (( ${#dmm_files[@]} )); then
    while read -r hash file; do
        dmm_sha[${file%.dmm}]=${hash:0:12}
    done < <(sha1sum "${dmm_files[@]}")
fi

# Exception locations include the absolute source path. Date formatting also
# depends on the process timezone (or the system timezone when TZ is unset).
environment=$(printf '%s\0' "$PWD" "${TZ-}" "$(date +%z)" | sha1sum | cut -c1-12)
filesystem=$(stat -f -c %t "$scratch")
today_utc=$(date -u +%F)
extension=
extension_src=
if [[ -n ${RUST_G_LIB:-} && -f ${RUST_G_LIB} ]]; then
    extension_src=$(realpath -s "$RUST_G_LIB")
elif [[ -f $out/librust_g.so ]]; then
    extension_src=$(realpath -s "$out/librust_g.so")
else
    for library in /nix/store/*-rust-g-6.2.0/lib/librust_g.so; do
        if [[ -f $library ]]; then
            extension_src=$(realpath -s "$library")
            break
        fi
    done
fi
if [[ -n $extension_src ]]; then
    extension=$(sha1sum "$extension_src" | cut -c1-12)
fi
# Avoid writing disposable compiled caches per test unless explicitly requested.
export DMRUN_CACHE=${DMRUN_CACHE:-0}
# Strip the disposable path prefix from engine logs while retaining checkout-
# relative behavior and compatibility with existing BYOND cache entries.
scratch_pattern=$(printf '%s' "$scratch" | sed 's/[][\.^$*|]/\\&/g')
here_replacement=$(printf '%s' "$here" | sed 's/[\&|]/\\&/g')

prepare_work() {
    local work=$1 n=$2
    mkdir -p "$work/diff/out" "$work/tmp"
    if (( ${#shared_inputs[@]} )); then
        ln -s "${shared_inputs[@]}" "$work/diff/"
    fi
    if [[ ! -e "$work/diff/$n.dme" ]]; then
        ln -s "$fixture/$n.dme" "$work/diff/$n.dme"
    fi
    case $n in
        savefile_binary) cp -R "$here/savefile" "$work/" ;;
        sound_args)
            mkdir -p "$work/native/protocol-probe"
            ln -s "$here/native/protocol-probe/beep.wav" "$work/native/protocol-probe/beep.wav"
            ;;
        ref_all_types)
            # These two .dme files are explicitly loaded as resources.
            cp --remove-destination "$fixture"/{list_ref,locate}.dme "$work/diff/"
            ;;
        fcopy_rsc_identity)
            # DreamMaker resolves map resources next to the *real* .dmm
            # file. Keep the map and all rewritten resources in this run.
            cp --remove-destination "$fixture/$n.dmm" "$work/diff/$n.dmm"
            cp "$fixture/icons/facings_rect.dmi" "$work/diff/out/fcopy_rsc_identity-source.dmi"
            printf 'map literal\n' > "$work/diff/out/fcopy_rsc_identity-map.txt"
            printf 'compiled literal\n' > "$work/diff/out/fcopy_rsc_identity-source.txt"
            ;;
        iconforge|extension_refs)
            if [[ -n $extension_src ]]; then
                ln -s "$extension_src" "$work/diff/out/librust_g.so"
            fi
            ;;
    esac
}

publish_file() {
    local source=$1 destination=$2
    cp -- "$source" "$stage/$destination"
    mv -fT -- "$stage/$destination" "$out/$destination"
}

run_case() {
    local index=$1 n=${names[$1]} work=$scratch/$1 stage=$publish/$1
    local sum lines normalization runtime_failed=0 mismatch=0
    local -a daemon=("$DD")
    if [[ $n == */* || ! -f $n.dme ]]; then
        echo "FAIL $n: missing fixture"
        return 1
    fi
    mkdir "$work" "$stage"
    normalization="s|${scratch_pattern}/$index/[^/]*/|${here_replacement}/|g"

    sum=$oracle.$environment.${dme_sha[$n]}
    if [[ -n ${dmm_sha[$n]:-} ]]; then
        sum="$sum.${dmm_sha[$n]}"
    fi
    case $n in
        init_order_compat)
            sum="$sum.$(sha1sum init_order_compat/*.dm | sha1sum | cut -c1-12)" ;;
        fcopy_rsc_identity)
            sum="$sum.$(sha1sum icons/{walls,facings_rect}.dmi | sha1sum | cut -c1-12)" ;;
        ref_all_types)
            sum="$sum.$(sha1sum list_ref.dme locate.dme | sha1sum | cut -c1-12)" ;;
        icon_facings|icon_scale_alpha|icon_blend_bounds)
            sum="$sum.$(sha1sum icons/facings_*.dmi | sha1sum | cut -c1-12)" ;;
        # Directory enumeration order differs between filesystems.
        file_listing_exists) sum="$sum.$filesystem" ;;
        time2text_tz) sum="$sum.$today_utc" ;;
        iconforge|extension_refs)
            if [[ -n $extension ]]; then
                sum="$sum.$extension"
            fi ;;
    esac
    if [[ -f $out/$n.byond.$sum ]]; then
        byond_log=$out/$n.byond.$sum
    else
        prepare_work "$work/byond" "$n"
        if ! (cd "$work/byond/diff" && TMPDIR=$work/byond/tmp "$DM" "$n.dme") > "$work/compile.log" 2>&1; then
            publish_file "$work/compile.log" "$n.dm.txt"
            echo "FAIL $n: DreamMaker failed"
            cat "$work/compile.log"
            return 1
        fi
        publish_file "$work/compile.log" "$n.dm.txt"
        case $n in
            world_ban_rules|world_ban_sticky|world_sticky_associations)
                # DreamDaemon stores ban rules outside the game directory.
                daemon=(bwrap --die-with-parent --ro-bind / / --dev /dev --proc /proc --tmpfs "$HOME"
                    --bind "$work/byond" "$work/byond" --chdir "$work/byond/diff" "$DD")
                ;;
        esac
        if ! (cd "$work/byond/diff" &&
              TMPDIR=$work/byond/tmp timeout --foreground 60 "${daemon[@]}" "$n.dmb" -trusted -close -once -logself) > "$work/daemon.log" 2>&1 ||
           ! grep -q '^Welcome BYOND!' "$work/byond/diff/$n.log"; then
            publish_file "$work/daemon.log" "$n.dd.txt"
            echo "FAIL $n: DreamDaemon did not complete; see $out/$n.dd.txt"
            return 1
        fi
        sed -n '/^Welcome BYOND!/,$p' "$work/byond/diff/$n.log" |
            tail -n +2 | sed "$normalization" > "$work/byond.log"
        publish_file "$work/byond.log" "$n.byond.$sum"
        byond_log=$out/$n.byond.$sum
    fi
    cmp -s "$byond_log" "$out/$n.byond" 2>/dev/null || publish_file "$byond_log" "$n.byond"

    prepare_work "$work/dmrun" "$n"
    (cd "$work/dmrun/diff" &&
        TMPDIR=$work/dmrun/tmp timeout --foreground 60 "$dmrun" run "$n.dme" --headless --fast --ticks 50000 --trusted) \
        2> "$stage/$n.dmrun.err" | sed -n -e "s|^\[world\.log\] ||; T; ${normalization}; p" > "$stage/$n.dmrun" || runtime_failed=1
    mv -fT -- "$stage/$n.dmrun.err" "$out/$n.dmrun.err"
    mv -fT -- "$stage/$n.dmrun" "$out/$n.dmrun"
    if (( runtime_failed )); then
        echo "FAIL $n: dmrun did not complete; see $out/$n.dmrun.err"
        return 1
    fi

    if cmp -s "$byond_log" "$out/$n.dmrun"; then
        if [[ ! -f $out/$n.diff || -s $out/$n.diff ]]; then
            : > "$stage/$n.diff"
            mv -fT -- "$stage/$n.diff" "$out/$n.diff"
        fi
        lines=$(wc -l < "$byond_log")
        echo "PASS $n ($lines lines)"
    else
        diff -u --label "$out/$n.byond" --label "$out/$n.dmrun" \
            "$byond_log" "$out/$n.dmrun" > "$stage/$n.diff" || mismatch=$?
        mv -fT -- "$stage/$n.diff" "$out/$n.diff"
        if (( mismatch == 1 )); then
            lines=$(grep -c '^-[^-]' "$out/$n.diff" || true)
            echo "FAIL $n: $lines line(s) differ  → $out/$n.diff"
            return 1
        else
            echo "FAIL $n: could not compare engine logs"
            return 1
        fi
    fi
}

reap_worker() {
    local worker
    for worker in "${!workers[@]}"; do
        if ! kill -0 "$worker" 2>/dev/null; then
            wait "$worker" || true
            unset 'workers[$worker]'
            return
        fi
    done
    # wait -n may skip a job that exits between the poll above and the wait.
    wait -n -p worker "${!workers[@]}" || true
    if [[ -z ${worker:-} ]]; then
        for worker in "${!workers[@]}"; do
            wait "$worker" || true
            break
        done
    fi
    unset 'workers[$worker]'
}

# Start the slowest worlds early (LPT scheduling) without changing report order.
long_cases=() other_cases=()
for index in "${!names[@]}"; do
    case ${names[$index]} in
        world_ban_sticky|world_sticky_associations|sleep_negative_backlog|world_ban_rules|database|iconforge|gc_world_iteration|walk|regex_ascii_classes)
            long_cases+=("$index") ;;
        *) other_cases+=("$index") ;;
    esac
done
for index in "${long_cases[@]}" "${other_cases[@]}"; do
    if (( ${#workers[@]} >= jobs )); then
        reap_worker
    fi
    (
        run_case "$index"
        : > "$scratch/$index.pass"
    ) > "$scratch/$index.result" 2>&1 &
    workers[$!]=1
done
while (( ${#workers[@]} )); do reap_worker; done

pass=0 fail=0
for index in "${!names[@]}"; do
    if [[ -f $scratch/$index.pass ]]; then
        pass=$((pass + 1))
    else
        fail=$((fail + 1))
        if ! grep -q '^FAIL ' "$scratch/$index.result"; then
            echo "FAIL ${names[$index]}: worker exited unexpectedly"
        fi
    fi
    cat "$scratch/$index.result"
done
echo "== $pass passed, $fail failed"
(( fail == 0 ))
