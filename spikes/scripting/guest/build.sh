#!/bin/sh
# Builds the two Luau guests into <out>: core.wasm (M1) and component.wasm (M2 to M8).
# The C bindings must be in <out> first (`src/bin/bindgen.rs`).
#   build.sh <wasi-sdk> <luau sources> <out dir>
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
flags="-O2 -fno-math-errno -fwasm-exceptions -mllvm -wasm-use-legacy-eh=false \
    -D_WASI_EMULATED_PROCESS_CLOCKS -mexec-model=reactor"
link="-lunwind -lwasi-emulated-process-clocks"
# shellcheck disable=SC2086
"$sdk/bin/clang++" --target=wasm32-wasip1 -std=c++17 $flags \
    -DLUA_API='extern "C"' -DLUACODE_API='extern "C"' -I"$luau/VM/src" $includes \
    guest/main.cpp $sources $link -o "$out/core.wasm"
# The bindings are C.
"$sdk/bin/clang" --target=wasm32-wasip2 -O2 -c "$out/mod.c" -o "$out/mod.o"
# shellcheck disable=SC2086
"$sdk/bin/clang++" --target=wasm32-wasip2 -std=c++17 $flags \
    -DLUA_API='extern "C"' -DLUACODE_API='extern "C"' -I"$luau/VM/src" -I"$out" $includes \
    guest/component.cpp $sources "$out/mod.o" "$out/mod_component_type.o" $link \
    -o "$out/component.wasm"
