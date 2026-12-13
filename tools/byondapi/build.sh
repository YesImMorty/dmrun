#!/usr/bin/env bash
# Build against BYOND's public 516 SDK and nlohmann/json.
set -euo pipefail
: "${BYONDAPI_INCLUDE:?directory containing byondapi.h}"
out=${1:?output directory}
src=$(dirname "$0")
flags=()
case ${2:-i686} in
    i686)
        flags=(-m32)
        worker=dmrun-extension-host
        shim="$out"
        rpath='$ORIGIN'
        ;;
    native)
        worker=dmrun-extension-host64
        shim="$out/byondapi64"
        rpath='$ORIGIN/byondapi64'
        ;;
    *) echo "usage: $0 OUTPUT_DIR [i686|native]" >&2; exit 2 ;;
esac

# Both architectures use the libbyond.so SONAME for existing extensions.
mkdir -p "$shim"
"${CXX:-g++}" "${flags[@]}" -std=c++17 -O2 -Wall -Wextra -fPIC -shared -pthread \
    -I"$BYONDAPI_INCLUDE" ${CPPFLAGS:-} "$src/api.cpp" -Wl,-soname,libbyond.so -ldl -o "$shim/libbyond.so"
"${CXX:-g++}" "${flags[@]}" -std=c++17 -pthread "$src/main.cpp" \
    -L"$shim" -lbyond -Wl,-rpath,"$rpath" -o "$out/$worker"
