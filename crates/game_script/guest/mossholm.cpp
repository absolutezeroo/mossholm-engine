// The guest of the script runtime (ADR 0050): one Luau VM, running one mod's script, behind the
// contract of wit/mossholm.wit. The script registers handlers as it loads; each event then runs
// them and gives back the commands they asked for. Nothing here is trusted by the host: a script
// that broke out of the VM would still be inside Wasm, and the host bounds what it takes back.
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#include "lua.h"
#include "luacode.h"
#include "lualib.h"
#include "mod.h"

namespace {

// What one event may ask, and what one name may hold.
constexpr size_t MAX_COMMANDS = 64;
constexpr size_t MAX_NAME = 256;
constexpr int MAX_OFFERED = 64;
// The handlers one script may register for one event.
constexpr size_t MAX_HANDLERS = 64;
// Lines `print` writes in one event, and the bytes of each.
constexpr int MAX_LINES = 16;
constexpr size_t MAX_LINE = 1024;

constexpr int HOOKS = MOSSHOLM_SCRIPT_API_TYPES_HOOK_EMOTES_ASKED + 1;

// The VM, and the sandboxed thread the script runs on.
lua_State* vm = nullptr;
lua_State* script = nullptr;
std::vector<int> handlers[HOOKS];
std::vector<mod_command_t> asked;
bool loading = false;
bool in_event = false;
int lines = 0;

// ---- Memory and text ----------------------------------------------------------------------

void* need(size_t size) {
    void* memory = std::malloc(size);
    if (memory == nullptr)
        std::abort();
    return memory;
}

// The bytes of the UTF-8 character that begins at `text`, 0 when none does.
size_t character(const unsigned char* text, size_t left) {
    unsigned char first = text[0];
    if (first < 0x80)
        return 1;
    size_t length = first < 0xC2 ? 0 : first < 0xE0 ? 2 : first < 0xF0 ? 3 : first < 0xF5 ? 4 : 0;
    if (length == 0 || length > left)
        return 0;
    // No long form of a shorter value, no surrogate, nothing past the last code point.
    unsigned char least = first == 0xE0 ? 0xA0 : first == 0xF0 ? 0x90 : 0x80;
    unsigned char most = first == 0xED ? 0x9F : first == 0xF4 ? 0x8F : 0xBF;
    if (text[1] < least || text[1] > most)
        return 0;
    for (size_t i = 2; i < length; i++)
        if ((text[i] & 0xC0) != 0x80)
            return 0;
    return length;
}

// What the contract's strings hold: text. A byte that is none becomes `?`, and no character is
// cut in two at `most`.
std::string text(const char* value, size_t size, size_t most) {
    const unsigned char* bytes = reinterpret_cast<const unsigned char*>(value);
    std::string out;
    for (size_t i = 0; i < size;) {
        size_t length = character(bytes + i, size - i);
        size_t taken = length == 0 ? 1 : length;
        if (out.size() + taken > most)
            break;
        if (length == 0)
            out += '?';
        else
            out.append(value + i, length);
        i += taken;
    }
    return out;
}

bool is_text(const char* value, size_t size) {
    const unsigned char* bytes = reinterpret_cast<const unsigned char*>(value);
    for (size_t i = 0; i < size;) {
        size_t length = character(bytes + i, size - i);
        if (length == 0)
            return false;
        i += length;
    }
    return true;
}

// ---- Values from the script --------------------------------------------------------------

double whole(lua_State* L, int index, double least, double most, const char* what) {
    double value = lua_tonumber(L, index);
    if (lua_type(L, index) != LUA_TNUMBER || value != std::floor(value) || value < least ||
        value > most)
        luaL_error(L, "%s is a whole number from %.0f to %.0f", what, least, most);
    return value;
}

mossholm_script_api_types_pos_t position(lua_State* L, int index) {
    index = lua_absindex(L, index);
    if (lua_type(L, index) != LUA_TTABLE)
        luaL_error(L, "a position is a table { x, y, z }");
    mossholm_script_api_types_pos_t at;
    const char* names[3] = {"x", "y", "z"};
    int32_t* fields[3] = {&at.x, &at.y, &at.z};
    for (int i = 0; i < 3; i++) {
        lua_rawgetfield(L, index, names[i]);
        *fields[i] = static_cast<int32_t>(whole(L, -1, INT32_MIN, INT32_MAX, names[i]));
        lua_pop(L, 1);
    }
    return at;
}

uint32_t player(lua_State* L, int index) {
    return static_cast<uint32_t>(whole(L, index, 1, UINT32_MAX, "a player"));
}

// A name, as the host's own string.
mod_string_t name(lua_State* L, int index) {
    if (lua_type(L, index) != LUA_TSTRING)
        luaL_error(L, "a name is a string");
    size_t size = 0;
    const char* value = lua_tolstring(L, index, &size);
    if (size > MAX_NAME)
        luaL_error(L, "a name of more than %d bytes", static_cast<int>(MAX_NAME));
    if (!is_text(value, size))
        luaL_error(L, "a name is text");
    mod_string_t out;
    mod_string_dup_n(&out, value, size);
    return out;
}

void push_position(lua_State* L, const mossholm_script_api_types_pos_t& at) {
    lua_createtable(L, 0, 3);
    lua_pushinteger(L, at.x);
    lua_setfield(L, -2, "x");
    lua_pushinteger(L, at.y);
    lua_setfield(L, -2, "y");
    lua_pushinteger(L, at.z);
    lua_setfield(L, -2, "z");
    lua_setreadonly(L, -1, true);
}

void push_name(lua_State* L, mod_string_t* value) {
    lua_pushlstring(L, reinterpret_cast<const char*>(value->ptr), value->len);
    mod_string_free(value);
}

// ---- What a script calls ------------------------------------------------------------------

// `module.on_event(handler)`: the event is the closure's upvalue.
int on(lua_State* L) {
    int hook = lua_tointeger(L, lua_upvalueindex(1));
    if (!loading)
        luaL_error(L, "handlers are registered as the script loads");
    luaL_checktype(L, 1, LUA_TFUNCTION);
    if (handlers[hook].size() >= MAX_HANDLERS)
        luaL_error(L, "too many handlers for one event");
    handlers[hook].push_back(lua_ref(L, 1));
    return 0;
}

void reading(lua_State* L) {
    if (!in_event)
        luaL_error(L, "the world is read from a handler");
}

int blocks_get(lua_State* L) {
    reading(L);
    mossholm_script_api_types_pos_t at = position(L, 1);
    mossholm_script_api_blocks_block_name_t found;
    if (mossholm_script_api_blocks_get(&at, &found))
        push_name(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

int players_position(lua_State* L) {
    reading(L);
    mossholm_script_api_players_pos_t at;
    if (mossholm_script_api_players_position(player(L, 1), &at))
        push_position(L, at);
    else
        lua_pushnil(L);
    return 1;
}

int players_held(lua_State* L) {
    reading(L);
    mossholm_script_api_players_item_name_t item;
    if (mossholm_script_api_players_held(player(L, 1), &item))
        push_name(L, &item);
    else
        lua_pushnil(L);
    return 1;
}

// A command of kind `tag`, once it may be asked.
mod_command_t command(lua_State* L, int tag) {
    if (!in_event)
        luaL_error(L, "commands are asked from a handler");
    if (asked.size() >= MAX_COMMANDS)
        luaL_error(L, "more than %d commands in one event", static_cast<int>(MAX_COMMANDS));
    mod_command_t out;
    std::memset(&out, 0, sizeof(out));
    out.tag = static_cast<uint8_t>(tag);
    return out;
}

int blocks_set(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_BLOCKS_SET);
    out.val.blocks_set.at = position(L, 1);
    out.val.blocks_set.block = name(L, 2);
    asked.push_back(out);
    return 0;
}

int items_give(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_GIVE);
    out.val.items_give.player = player(L, 1);
    out.val.items_give.count = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a count"));
    out.val.items_give.item = name(L, 2);
    asked.push_back(out);
    return 0;
}

int particles_emit(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_PARTICLES_EMIT);
    out.val.particles_emit.at = position(L, 2);
    out.val.particles_emit.effect = name(L, 1);
    asked.push_back(out);
    return 0;
}

int emotes_play(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_EMOTES_PLAY);
    out.val.emotes_play.player = player(L, 1);
    out.val.emotes_play.emote = name(L, 2);
    asked.push_back(out);
    return 0;
}

int emotes_offer(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_EMOTES_OFFER);
    out.val.emotes_offer.player = player(L, 1);
    luaL_checktype(L, 2, LUA_TTABLE);
    int count = lua_objlen(L, 2);
    if (count > MAX_OFFERED)
        luaL_error(L, "more than %d emotes", MAX_OFFERED);
    // Checked whole before any of it is allocated: an error leaves nothing behind.
    for (int i = 1; i <= count; i++) {
        lua_rawgeti(L, 2, i);
        size_t size = 0;
        const char* value = lua_type(L, -1) == LUA_TSTRING ? lua_tolstring(L, -1, &size) : nullptr;
        if (value == nullptr || size > MAX_NAME || !is_text(value, size))
            luaL_error(L, "an emote is a name");
        lua_pop(L, 1);
    }
    // Nothing is allocated for an empty list: nothing would free it.
    mossholm_script_api_types_emote_name_t* list = nullptr;
    if (count > 0)
        list = static_cast<mossholm_script_api_types_emote_name_t*>(
            need(count * sizeof(mossholm_script_api_types_emote_name_t)));
    for (int i = 1; i <= count; i++) {
        lua_rawgeti(L, 2, i);
        list[i - 1] = name(L, -1);
        lua_pop(L, 1);
    }
    out.val.emotes_offer.emotes.ptr = list;
    out.val.emotes_offer.emotes.len = count;
    asked.push_back(out);
    return 0;
}

// `print`: a line of the server's log.
int print(lua_State* L) {
    if (lines >= MAX_LINES)
        return 0;
    lines++;
    std::string line;
    int count = lua_gettop(L);
    for (int i = 1; i <= count && line.size() <= MAX_LINE; i++) {
        size_t size = 0;
        const char* value = luaL_tolstring(L, i, &size);
        if (i > 1)
            line += '\t';
        // A few bytes past the cut, so that the cut knows where a character ends.
        line.append(value, size < MAX_LINE + 4 ? size : MAX_LINE + 4);
        lua_pop(L, 1);
    }
    line = text(line.data(), line.size(), MAX_LINE);
    mod_string_t message = {reinterpret_cast<uint8_t*>(&line[0]), line.size()};
    mod_log(&message);
    return 0;
}

// ---- The modules ---------------------------------------------------------------------------

struct Member {
    const char* name;
    lua_CFunction call;
};

struct Event {
    const char* name;
    int hook;
};

struct Module {
    const char* name;
    std::vector<Event> events;
    std::vector<Member> members;
};

// What `game_content::script_api` describes; the runtime's tests call every entry of it.
const std::vector<Module>& modules() {
    static const std::vector<Module> all = {
        {"blocks",
         {{"on_broken", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_BROKEN},
          {"on_placed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_PLACED},
          {"on_used", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_USED}},
         {{"get", blocks_get}, {"set", blocks_set}}},
        {"players",
         {{"on_joined", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_JOINED},
          {"on_left", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_LEFT}},
         {{"position", players_position}, {"held", players_held}}},
        {"items", {}, {{"give", items_give}}},
        {"particles", {}, {{"emit", particles_emit}}},
        {"emotes",
         {{"on_asked", MOSSHOLM_SCRIPT_API_TYPES_HOOK_EMOTES_ASKED}},
         {{"play", emotes_play}, {"offer", emotes_offer}}},
    };
    return all;
}

// A module the script may not use: any use of it says why.
int refused(lua_State* L) {
    const char* module = lua_tostring(L, lua_upvalueindex(1));
    luaL_error(L, "the script module `%s` is experimental and this server does not allow it",
               module);
    return 0;
}

void install(lua_State* L, const std::vector<std::string>& allowed) {
    for (const Module& module : modules()) {
        bool may = false;
        for (const std::string& name : allowed)
            may = may || name == module.name;
        lua_newtable(L);
        if (may) {
            for (const Event& event : module.events) {
                lua_pushinteger(L, event.hook);
                lua_pushcclosure(L, on, event.name, 1);
                lua_setfield(L, -2, event.name);
            }
            for (const Member& member : module.members) {
                lua_pushcfunction(L, member.call, member.name);
                lua_setfield(L, -2, member.name);
            }
        } else {
            lua_newtable(L);
            lua_pushstring(L, module.name);
            lua_pushcclosure(L, refused, "refused", 1);
            lua_setfield(L, -2, "__index");
            lua_setmetatable(L, -2);
        }
        lua_setglobal(L, module.name);
    }
    lua_pushcfunction(L, print, "print");
    lua_setglobal(L, "print");
    // Its clock never moves: nothing of it would be true.
    lua_pushnil(L);
    lua_setglobal(L, "os");
}

// ---- What the host calls -------------------------------------------------------------------

// Takes the message at the top of the script's stack into `err`.
void failed(mod_string_t* err) {
    size_t size = 0;
    const char* value = lua_tolstring(script, -1, &size);
    std::string message =
        value ? text(value, size, MAX_LINE) : std::string("an error that is not a message");
    mod_string_dup_n(err, message.data(), message.size());
    lua_settop(script, 0);
}

void forget_commands() {
    mod_list_command_t list = {asked.data(), asked.size()};
    for (size_t i = 0; i < list.len; i++)
        mossholm_script_api_types_command_free(&list.ptr[i]);
    asked.clear();
}

// Runs the handlers of `hook` with the event at the top of the stack.
bool run(int hook, mod_list_command_t* ret, mod_string_t* err) {
    lua_setreadonly(script, -1, true);
    int event = lua_gettop(script);
    in_event = true;
    lines = 0;
    for (int handler : handlers[hook]) {
        lua_getref(script, handler);
        lua_pushvalue(script, event);
        if (lua_pcall(script, 1, 0, 0) != 0) {
            in_event = false;
            forget_commands();
            failed(err);
            return false;
        }
    }
    in_event = false;
    lua_settop(script, 0);
    // The bindings free what holds something: an empty list must hold nothing.
    ret->len = asked.size();
    ret->ptr = nullptr;
    if (!asked.empty()) {
        ret->ptr = static_cast<mod_command_t*>(need(asked.size() * sizeof(mod_command_t)));
        std::memcpy(ret->ptr, asked.data(), asked.size() * sizeof(mod_command_t));
    }
    asked.clear();
    return true;
}

void event(uint32_t who) {
    lua_createtable(script, 0, 3);
    lua_pushnumber(script, static_cast<double>(who));
    lua_setfield(script, -2, "player");
}

void cell(const mossholm_script_api_types_pos_t& at, const mod_string_t& block) {
    push_position(script, at);
    lua_setfield(script, -2, "at");
    lua_pushlstring(script, reinterpret_cast<const char*>(block.ptr), block.len);
    lua_setfield(script, -2, "block");
}

}  // namespace

extern "C" bool exports_mod_load(mod_string_t* chunk, mod_string_t* source,
                                 mod_list_string_t* allowed, mod_list_hook_t* ret,
                                 mod_string_t* err) {
    std::string label = "=" + std::string(reinterpret_cast<const char*>(chunk->ptr), chunk->len);
    std::vector<std::string> may;
    for (size_t i = 0; i < allowed->len; i++)
        may.emplace_back(reinterpret_cast<const char*>(allowed->ptr[i].ptr), allowed->ptr[i].len);

    vm = luaL_newstate();
    luaL_openlibs(vm);
    install(vm, may);
    luaL_sandbox(vm);
    script = lua_newthread(vm);
    luaL_sandboxthread(script);

    size_t size = 0;
    char* bytecode =
        luau_compile(reinterpret_cast<const char*>(source->ptr), source->len, nullptr, &size);
    int loaded = luau_load(script, label.c_str(), bytecode, size, 0);
    std::free(bytecode);
    mod_string_free(chunk);
    mod_string_free(source);
    mod_list_string_free(allowed);
    loading = true;
    lines = 0;
    bool ran = loaded == 0 && lua_pcall(script, 0, 0, 0) == 0;
    loading = false;
    if (!ran) {
        failed(err);
        return false;
    }
    lua_settop(script, 0);

    std::vector<mod_hook_t> heard;
    for (int hook = 0; hook < HOOKS; hook++)
        if (!handlers[hook].empty())
            heard.push_back(static_cast<mod_hook_t>(hook));
    ret->len = heard.size();
    ret->ptr = nullptr;
    if (!heard.empty()) {
        ret->ptr = static_cast<mod_hook_t*>(need(heard.size() * sizeof(mod_hook_t)));
        std::memcpy(ret->ptr, heard.data(), heard.size() * sizeof(mod_hook_t));
    }
    return true;
}

extern "C" bool exports_mod_blocks_broken(mod_blocks_broken_event_t* e, mod_list_command_t* ret,
                                          mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    mossholm_script_api_types_blocks_broken_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_BROKEN, ret, err);
}

extern "C" bool exports_mod_blocks_placed(mod_blocks_placed_event_t* e, mod_list_command_t* ret,
                                          mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    mossholm_script_api_types_blocks_placed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_PLACED, ret, err);
}

extern "C" bool exports_mod_blocks_used(mod_blocks_used_event_t* e, mod_list_command_t* ret,
                                        mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    mossholm_script_api_types_blocks_used_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_USED, ret, err);
}

extern "C" bool exports_mod_players_joined(mod_players_joined_event_t* e,
                                           mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_JOINED, ret, err);
}

extern "C" bool exports_mod_players_left(mod_players_left_event_t* e, mod_list_command_t* ret,
                                         mod_string_t* err) {
    event(e->player);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_LEFT, ret, err);
}

extern "C" bool exports_mod_emotes_asked(mod_emotes_asked_event_t* e, mod_list_command_t* ret,
                                         mod_string_t* err) {
    event(e->player);
    lua_pushlstring(script, reinterpret_cast<const char*>(e->emote.ptr), e->emote.len);
    lua_setfield(script, -2, "emote");
    mossholm_script_api_types_emotes_asked_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_EMOTES_ASKED, ret, err);
}
