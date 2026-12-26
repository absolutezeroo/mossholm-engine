// The Luau guest as a component (wit/hooks.wit): one VM per instance, the hooks are the
// script's global functions.
#include <cstdlib>
#include <cstring>

#include "lua.h"
#include "luacode.h"
#include "lualib.h"
#include "mod.h"

// What one call may return.
static const int MAX_ENTRIES = 64;

// The sandboxed thread the script runs on.
static lua_State* script = nullptr;

static int get_block(lua_State* L) {
    mod_pos_t at;
    at.x = luaL_checkinteger(L, 1);
    at.y = luaL_checkinteger(L, 2);
    at.z = luaL_checkinteger(L, 3);
    lua_pushunsigned(L, mod_get_block(&at));
    return 1;
}

static bool fail(mod_string_t* error, const char* message) {
    mod_string_dup(error, message ? message : "error");
    lua_settop(script, 0);
    return false;
}

extern "C" bool exports_mod_load(mod_string_t* source, mod_string_t* error) {
    lua_State* L = luaL_newstate();
    luaL_openlibs(L);
    lua_pushcfunction(L, get_block, "get_block");
    lua_setglobal(L, "get_block");
    luaL_sandbox(L);
    script = lua_newthread(L);
    luaL_sandboxthread(script);

    size_t size = 0;
    char* bytecode =
        luau_compile(reinterpret_cast<const char*>(source->ptr), source->len, nullptr, &size);
    int loaded = luau_load(script, "=mod", bytecode, size, 0);
    std::free(bytecode);
    mod_string_free(source);
    if (loaded != 0 || lua_pcall(script, 0, 0, 0) != 0)
        return fail(error, lua_tostring(script, -1));
    return true;
}

static void field(const char* name, double value) {
    lua_pushnumber(script, value);
    lua_setfield(script, -2, name);
}

static void position(const mod_pos_t& at) {
    field("x", at.x);
    field("y", at.y);
    field("z", at.z);
}

static void event(const char* hook, uint64_t player) {
    lua_getglobal(script, hook);
    lua_createtable(script, 0, 5);
    field("player", static_cast<double>(player));
}

// Runs the hook pushed by `event` and returns how many entries its table holds, or -1.
static int run(mod_string_t* error) {
    if (lua_pcall(script, 1, 1, 0) != 0) {
        fail(error, lua_tostring(script, -1));
        return -1;
    }
    if (!lua_istable(script, -1)) {
        fail(error, "a hook returns a table");
        return -1;
    }
    int count = lua_objlen(script, -1);
    if (count > MAX_ENTRIES) {
        fail(error, "too many entries returned");
        return -1;
    }
    return count;
}

static double number(const char* name) {
    lua_getfield(script, -1, name);
    double value = lua_tonumber(script, -1);
    lua_pop(script, 1);
    return value;
}

static void text(const char* name, mod_string_t* out) {
    lua_getfield(script, -1, name);
    size_t size = 0;
    const char* value = lua_tolstring(script, -1, &size);
    mod_string_dup_n(out, value ? value : "", value ? size : 0);
    lua_pop(script, 1);
}

static bool commands(mod_list_command_t* out, mod_string_t* error) {
    int count = run(error);
    if (count < 0)
        return false;
    out->len = count;
    out->ptr = static_cast<mod_command_t*>(std::calloc(count ? count : 1, sizeof(mod_command_t)));
    for (int i = 0; i < count; i++) {
        lua_rawgeti(script, -1, i + 1);
        if (!lua_istable(script, -1))
            return fail(error, "a command is a table");
        lua_getfield(script, -1, "kind");
        const char* kind = lua_tostring(script, -1);
        bool give = kind && std::strcmp(kind, "give") == 0;
        lua_pop(script, 1);
        mod_command_t& command = out->ptr[i];
        if (give) {
            command.tag = MOD_COMMAND_GIVE;
            command.val.give.player = static_cast<uint64_t>(number("player"));
            text("item", &command.val.give.item);
            command.val.give.count = static_cast<uint32_t>(number("count"));
        } else {
            command.tag = MOD_COMMAND_SET_BLOCK;
            command.val.set_block.at.x = static_cast<int32_t>(number("x"));
            command.val.set_block.at.y = static_cast<int32_t>(number("y"));
            command.val.set_block.at.z = static_cast<int32_t>(number("z"));
            command.val.set_block.block = static_cast<uint32_t>(number("block"));
        }
        lua_pop(script, 1);
    }
    lua_settop(script, 0);
    return true;
}

extern "C" bool exports_mod_block_broken(mod_broken_t* broken, mod_list_command_t* out,
                                         mod_string_t* error) {
    event("block_broken", broken->player);
    position(broken->at);
    field("block", broken->block);
    return commands(out, error);
}

extern "C" bool exports_mod_block_used(mod_used_t* used, mod_list_command_t* out,
                                       mod_string_t* error) {
    event("block_used", used->player);
    position(used->at);
    return commands(out, error);
}

extern "C" bool exports_mod_screen_opened(mod_opened_t* opened, mod_list_named_t* out,
                                          mod_string_t* error) {
    event("screen_opened", opened->player);
    field("screen", opened->screen);
    int count = run(error);
    if (count < 0)
        return false;
    out->len = count;
    out->ptr = static_cast<mod_named_t*>(std::calloc(count ? count : 1, sizeof(mod_named_t)));
    for (int i = 0; i < count; i++) {
        lua_rawgeti(script, -1, i + 1);
        if (!lua_istable(script, -1))
            return fail(error, "a value is a table");
        mod_named_t& named = out->ptr[i];
        text("name", &named.name);
        lua_getfield(script, -1, "value");
        if (lua_type(script, -1) == LUA_TSTRING) {
            size_t size = 0;
            const char* value = lua_tolstring(script, -1, &size);
            named.value.tag = MOD_VALUE_TEXT;
            mod_string_dup_n(&named.value.val.text, value, size);
        } else if (lua_isboolean(script, -1)) {
            named.value.tag = MOD_VALUE_FLAG;
            named.value.val.flag = lua_toboolean(script, -1) != 0;
        } else {
            named.value.tag = MOD_VALUE_NUMBER;
            named.value.val.number = lua_tonumber(script, -1);
        }
        lua_pop(script, 2);
    }
    lua_settop(script, 0);
    return true;
}
