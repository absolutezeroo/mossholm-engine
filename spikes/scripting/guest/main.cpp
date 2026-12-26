// M1 of docs/specs/scripting.md: Luau inside Wasm. The script fails on purpose and catches it,
// so the VM's error path (C++ exceptions) runs.
#include <cstdlib>
#include <cstring>

#include "lua.h"
#include "luacode.h"
#include "lualib.h"

static const char* SCRIPT = R"(
local ok = pcall(function() error("boom") end)
local n = 0
for i = 1, 100 do n += i end
return if ok then -1 else n
)";

// What `script` returns when called with `argument`, or a negative step number on failure.
static int run(const char* script, int argument) {
    lua_State* L = luaL_newstate();
    if (!L)
        return -2;
    luaL_openlibs(L);
    luaL_sandbox(L);
    luaL_sandboxthread(L);

    size_t size = 0;
    char* bytecode = luau_compile(script, std::strlen(script), nullptr, &size);
    int loaded = luau_load(L, "=spike", bytecode, size, 0);
    std::free(bytecode);

    int result = -3;
    if (loaded == 0) {
        lua_pushinteger(L, argument);
        if (lua_pcall(L, 1, 1, 0) == 0)
            result = lua_tointeger(L, -1);
    }
    lua_close(L);
    return result;
}

// The sum the script returns (5050).
extern "C" __attribute__((export_name("spike_run"))) int spike_run() {
    return run(SCRIPT, 0);
}

// `count` errors raised and caught, one after the other: `count` back.
extern "C" __attribute__((export_name("spike_errors"))) int spike_errors(int count) {
    return run(R"(
local count = ...
for i = 1, count do pcall(error, "boom") end
return count
)", count);
}
