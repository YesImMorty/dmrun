#!/usr/bin/env bash
# Run from any directory with an already built dmrun. Supply a matching DM / DD
# pair to select another installation. All games and savefiles are disposable.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
dmrun=$(realpath "${1:?usage: oracle.sh /path/to/dmrun}")
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cp "$here"/{generate.dme,read.dme,types.dm} "$scratch"
cp "$here/../diff/icons/facings_rect.dmi" "$scratch/tile.dmi"
cd "$scratch"
printf 'payload\000\377embedded\n' > payload.dat
# Also exercise the 0xffff string-length escape in the generated corpus.
sed -i '1i #define LONG_TEXT' generate.dme
sed -i '1i #define LONG_TEXT' read.dme
stock() {
    local world=$1
    "$DM" "$world.dme" > compiler.log 2>&1 || { cat compiler.log; return 1; }
    rm -f "$world.log"
    timeout 30 "$DD" "$world.dmb" -trusted -close -once -logself
    if grep -Eq 'runtime error:|^BUG:' "$world.log"; then cat "$world.log"; return 1; fi
}
check_build() {
    rm -f corpus.sav extended.sav export-*.txt extended-*.txt
    stock generate
    sha256sum corpus.sav extended.sav > original.sha256
    stock read
    grep -qx finished read.log
    sed '1,/^Welcome BYOND!/d' read.log > expected.log
    sha256sum -c original.sha256
    cmp export-disk.txt export-resource.txt
    mv export-disk.txt expected.txt
    cmp extended-disk.txt extended-resource.txt
    mv extended-disk.txt expected-extended.txt
    rm export-resource.txt extended-resource.txt
    "$dmrun" run read.dme --headless --fast --ticks 20 --trusted > actual.log
    sed -n 's/^\[world\.log\] //p' actual.log > values.log
    diff -u expected.log values.log
    cmp expected.txt export-disk.txt
    cmp expected.txt export-resource.txt
    cmp expected-extended.txt extended-disk.txt
    cmp expected-extended.txt extended-resource.txt
    sha256sum -c original.sha256
    echo "PASS $DM  ($(wc -c < expected.txt) + $(wc -c < expected-extended.txt) export bytes, $(wc -l < values.log) readback lines)"
}
if [[ -n ${DM:-} || -n ${DD:-} ]]; then
    : "${DM:?set both DM and DD}" "${DD:?set both DM and DD}"
    check_build
else
    for version in 516.1688 516.1689; do
        bins=(/nix/store/*-byond-"$version"/bin)
        DM=${bins[0]}/DreamMaker
        DD=${bins[0]}/DreamDaemon
        check_build
    done
fi
