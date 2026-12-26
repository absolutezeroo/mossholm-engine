#!/bin/sh
# Builds the Luau guest: build.sh <wasi-sdk> <luau sources> <out.wasm>
set -eu
sdk=$1
luau=$2
out=$3
includes=""
sources=""
for part in Common Ast Bytecode Compiler VM; do
    [ -d "$luau/$part/include" ] && includes="$includes -I$luau/$part/include"
    sources="$sources $(echo "$luau/$part/src"/*.cpp)"
done
# `-fwasm-exceptions` with the standard encoding: Luau throws C++ exceptions.
# shellcheck disable=SC2086
"$sdk/bin/clang++" --target=wasm32-wasip1 -std=c++17 -O2 -fno-math-errno \
    -fwasm-exceptions -mllvm -wasm-use-legacy-eh=false -D_WASI_EMULATED_PROCESS_CLOCKS \
    -DLUA_API='extern "C"' -DLUACODE_API='extern "C"' -I"$luau/VM/src" $includes \
    -mexec-model=reactor guest/main.cpp $sources -lunwind -lwasi-emulated-process-clocks -o "$out"
