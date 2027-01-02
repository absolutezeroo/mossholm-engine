// The guest of the script runtime (ADR 0050): one Luau VM, running one mod's script, behind the
// contract of wit/mossholm.wit. The script registers handlers as it loads; each event then runs
// them and gives back the commands they asked for. Nothing here is trusted by the host: a script
// that broke out of the VM would still be inside Wasm, and the host bounds what it takes back.
#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <map>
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
constexpr double MAX_SECONDS = 1e9;
constexpr size_t MAX_ALLOWED = 64;
// The players a source of rows is made for, and the rows one command removes.
constexpr size_t MAX_AUDIENCE = 1024;
constexpr int MAX_REMOVED = 1000;
constexpr int MAX_OFFERED = 64;
// The handlers one script may register for one event.
constexpr size_t MAX_HANDLERS = 64;
// Lines `print` writes in one event, and the bytes of each.
constexpr int MAX_LINES = 16;
constexpr size_t MAX_LINE = 1024;
// A saved value written out, and the tables inside one another it may hold.
constexpr size_t MAX_VALUE = 16 * 1024;
constexpr int MAX_DEPTH = 16;

// The last event of the contract is named here: one added after it has to take its place, or `on` refuses it.
constexpr int HOOKS = MOSSHOLM_SCRIPT_API_TYPES_HOOK_PROJECTILES_MET + 1;

// The VM, and the sandboxed thread the script runs on.
lua_State* vm = nullptr;
lua_State* script = nullptr;
std::vector<int> handlers[HOOKS];
std::vector<mod_command_t> asked;
// What the event running set on stacks, as it is kept, empty for what it took away: `data` reads
// it before what the world holds.
std::map<std::string, std::string> set_here;
bool loading = false;
bool in_event = false;
int lines = 0;
// The questions the event running may still ask, once the host said how many: at the first one.
uint32_t questions = 0;
bool questions_known = false;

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

// `index` counted from the bottom of the stack. `lua_absindex` alone ends the instance on an argument that was not
// given; its type then says that there is none, which is an error like any other.
int place(lua_State* L, int index) {
    return index > 0 ? index : lua_absindex(L, index);
}

mossholm_script_api_types_pos_t position(lua_State* L, int index) {
    index = place(L, index);
    if (lua_type(L, index) != LUA_TTABLE)
        luaL_error(L, "a position is a table { x, y, z, realm? }");
    mossholm_script_api_types_pos_t at;
    const char* names[3] = {"x", "y", "z"};
    int32_t* fields[3] = {&at.x, &at.y, &at.z};
    for (int i = 0; i < 3; i++) {
        lua_rawgetfield(L, index, names[i]);
        *fields[i] = static_cast<int32_t>(whole(L, -1, INT32_MIN, INT32_MAX, names[i]));
        lua_pop(L, 1);
    }
    lua_rawgetfield(L, index, "realm");
    at.realm.is_some = !lua_isnil(L, -1);
    at.realm.val = at.realm.is_some
                       ? static_cast<uint32_t>(whole(L, -1, 1, UINT32_MAX, "the realm of a position"))
                       : 0;
    lua_pop(L, 1);
    return at;
}

// The number of the realm at `index`, into `number`: whether one is said, the main one being meant else.
bool realm_number(lua_State* L, int index, uint32_t* number) {
    *number = 0;
    if (lua_isnoneornil(L, index))
        return false;
    *number = static_cast<uint32_t>(whole(L, index, 1, UINT32_MAX, "a realm"));
    return true;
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
    lua_createtable(L, 0, at.realm.is_some ? 4 : 3);
    lua_pushinteger(L, at.x);
    lua_setfield(L, -2, "x");
    lua_pushinteger(L, at.y);
    lua_setfield(L, -2, "y");
    lua_pushinteger(L, at.z);
    lua_setfield(L, -2, "z");
    if (at.realm.is_some) {
        // Over 2^31: a number of the VM holds it exactly, a signed integer would not.
        lua_pushnumber(L, at.realm.val);
        lua_setfield(L, -2, "realm");
    }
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
    if (hook < 0 || hook >= HOOKS)
        luaL_error(L, "the runtime has no room for this event: `HOOKS` in its source");
    if (handlers[hook].size() >= MAX_HANDLERS)
        luaL_error(L, "too many handlers for one event");
    handlers[hook].push_back(lua_ref(L, 1));
    return 0;
}

// Counts what is about to be asked of the host as `cost` questions, as the host does. Past what an event may ask it is
// an error the script may go on from: the host would end the instance for it, and with it all that the script holds.
void question(lua_State* L, uint32_t cost = 1) {
    if (!questions_known) {
        questions = mod_questions();
        questions_known = true;
    }
    if (questions < cost)
        luaL_error(L, "more questions than one event may ask: `script_reads` in server.ron");
    questions -= cost;
}

void reading(lua_State* L) {
    if (!in_event)
        luaL_error(L, "the world is read from a handler");
    question(L);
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

// `{ item, count, wear }`, its name given back.
void push_stack(lua_State* L, mossholm_script_api_types_stack_t* stack) {
    lua_createtable(L, 0, 3);
    push_name(L, &stack->item);
    lua_setfield(L, -2, "item");
    lua_pushnumber(L, stack->count);
    lua_setfield(L, -2, "count");
    lua_pushnumber(L, stack->wear);
    lua_setfield(L, -2, "wear");
    lua_setreadonly(L, -1, true);
}

// A slot as a script counts it, from 1: any other number reads an empty one.
uint32_t slot_number(lua_State* L, int i) {
    double slot = luaL_checknumber(L, i);
    return slot >= 1 && slot <= 65536 && slot == std::floor(slot) ? static_cast<uint32_t>(slot) : 0;
}

int players_look(lua_State* L, bool (*fill)(mossholm_script_api_players_player_t, double*)) {
    reading(L);
    double degrees = 0;
    if (fill(player(L, 1), &degrees))
        lua_pushnumber(L, degrees);
    else
        lua_pushnil(L);
    return 1;
}

int players_yaw(lua_State* L) {
    return players_look(L, mossholm_script_api_players_yaw);
}

int players_pitch(lua_State* L) {
    return players_look(L, mossholm_script_api_players_pitch);
}

int players_slot(lua_State* L) {
    reading(L);
    uint32_t slot = 0;
    if (mossholm_script_api_players_slot(player(L, 1), &slot))
        lua_pushnumber(L, slot);
    else
        lua_pushnil(L);
    return 1;
}

int items_all(lua_State* L) {
    reading(L);
    mossholm_script_api_items_list_item_name_t found{};
    mossholm_script_api_items_all(player(L, 1), &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_name(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int items_slot(lua_State* L) {
    reading(L);
    mossholm_script_api_items_stack_t found{};
    if (mossholm_script_api_items_slot(player(L, 1), slot_number(L, 2), &found))
        push_stack(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

int containers_slot(lua_State* L) {
    reading(L);
    mossholm_script_api_containers_pos_t at = position(L, 1);
    mossholm_script_api_containers_stack_t found{};
    if (mossholm_script_api_containers_slot(&at, slot_number(L, 2), &found))
        push_stack(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

// ---- What a mod keeps -----------------------------------------------------------------------
//
// A value is written here and read back here only: the host keeps the bytes unread. They are
// saved with the world, so what a byte means never changes: a new way of writing is a new
// format number. They are read as bytes nothing vouches for.

constexpr char FORMAT = 1;

enum Tag : char { NO = 1, YES, NUMBER, TEXT, TABLE };

void put(lua_State* L, std::string& out, const void* bytes, size_t size) {
    if (size > MAX_VALUE - out.size())
        luaL_error(L, "a value of more than %d bytes", static_cast<int>(MAX_VALUE));
    out.append(static_cast<const char*>(bytes), size);
}

// Writes the value at `index`, inside `depth` tables, at the end of `out`.
void encode(lua_State* L, int index, int depth, std::string& out) {
    index = place(L, index);
    char tag;
    switch (lua_type(L, index)) {
    case LUA_TBOOLEAN:
        tag = lua_toboolean(L, index) ? YES : NO;
        put(L, out, &tag, 1);
        break;
    case LUA_TNUMBER: {
        tag = NUMBER;
        double number = lua_tonumber(L, index);
        put(L, out, &tag, 1);
        put(L, out, &number, sizeof(number));
        break;
    }
    case LUA_TSTRING: {
        tag = TEXT;
        size_t size = 0;
        const char* value = lua_tolstring(L, index, &size);
        uint32_t length = static_cast<uint32_t>(size < MAX_VALUE ? size : MAX_VALUE);
        put(L, out, &tag, 1);
        put(L, out, &length, sizeof(length));
        put(L, out, value, size);
        break;
    }
    case LUA_TTABLE: {
        // A table that holds itself ends here too.
        if (depth >= MAX_DEPTH)
            luaL_error(L, "more than %d tables inside one another", MAX_DEPTH);
        luaL_checkstack(L, 4, "a value");
        tag = TABLE;
        put(L, out, &tag, 1);
        size_t at = out.size();
        uint32_t count = 0;
        put(L, out, &count, sizeof(count));
        // Written in the order of the keys, numbers then strings: equal tables are written as
        // equal bytes, which is what tells whether two stacks carry the same.
        std::vector<double> numbers;
        std::vector<std::string> names;
        lua_pushnil(L);
        while (lua_next(L, index) != 0) {
            lua_pop(L, 1);
            int under = lua_type(L, -1);
            if (under == LUA_TNUMBER) {
                numbers.push_back(lua_tonumber(L, -1));
            } else if (under == LUA_TSTRING) {
                size_t size = 0;
                const char* filed = lua_tolstring(L, -1, &size);
                names.emplace_back(filed, size);
            } else {
                luaL_error(L, "a saved table is filed under strings and numbers, not a %s",
                           lua_typename(L, under));
            }
            // Each pair takes two bytes at least.
            if (numbers.size() + names.size() > MAX_VALUE / 2)
                luaL_error(L, "a value of more than %d bytes", static_cast<int>(MAX_VALUE));
        }
        std::sort(numbers.begin(), numbers.end());
        std::sort(names.begin(), names.end());
        auto pair = [&] {
            encode(L, -1, depth + 1, out);
            lua_rawget(L, index);
            encode(L, -1, depth + 1, out);
            lua_pop(L, 1);
            count++;
        };
        for (double filed : numbers) {
            lua_pushnumber(L, filed);
            pair();
        }
        for (const std::string& filed : names) {
            lua_pushlstring(L, filed.data(), filed.size());
            pair();
        }
        std::memcpy(&out[at], &count, sizeof(count));
        break;
    }
    default:
        luaL_error(L, "numbers, strings, booleans and tables of them are kept, not a %s",
                   luaL_typename(L, index));
    }
}

struct Reader {
    const char* at;
    size_t left;
};

const char* take(Reader& in, size_t size) {
    if (size > in.left)
        return nullptr;
    const char* from = in.at;
    in.at += size;
    in.left -= size;
    return from;
}

// Pushes the value that begins `in`; false when it is damaged, what is pushed being then of
// no use.
bool decode(lua_State* L, Reader& in, int depth) {
    luaL_checkstack(L, 4, "a value");
    const char* tag = take(in, 1);
    if (tag == nullptr)
        return false;
    switch (*tag) {
    case NO:
    case YES:
        lua_pushboolean(L, *tag == YES);
        return true;
    case NUMBER: {
        const char* from = take(in, sizeof(double));
        if (from == nullptr)
            return false;
        double number;
        std::memcpy(&number, from, sizeof(number));
        lua_pushnumber(L, number);
        return true;
    }
    case TEXT: {
        const char* from = take(in, sizeof(uint32_t));
        if (from == nullptr)
            return false;
        uint32_t length;
        std::memcpy(&length, from, sizeof(length));
        const char* value = take(in, length);
        if (value == nullptr)
            return false;
        lua_pushlstring(L, value, length);
        return true;
    }
    case TABLE: {
        const char* from = take(in, sizeof(uint32_t));
        if (from == nullptr || depth >= MAX_DEPTH)
            return false;
        uint32_t count;
        std::memcpy(&count, from, sizeof(count));
        // Nothing is sized by a count read: each pair takes bytes, and they run out.
        lua_newtable(L);
        for (uint32_t i = 0; i < count; i++) {
            if (!decode(L, in, depth + 1))
                return false;
            int under = lua_type(L, -1);
            bool number = under == LUA_TNUMBER;
            if ((!number && under != LUA_TSTRING) ||
                (number && std::isnan(lua_tonumber(L, -1))))
                return false;
            if (!decode(L, in, depth + 1))
                return false;
            lua_rawset(L, -3);
        }
        return true;
    }
    default:
        return false;
    }
}

void keeping(lua_State* L) {
    if (!in_event)
        luaL_error(L, "storage and timers are used from a handler");
    question(L);
}

// A name the host only reads: it points into the script's string, which stays at `index`.
mod_string_t borrowed(lua_State* L, int index) {
    if (lua_type(L, index) != LUA_TSTRING)
        luaL_error(L, "a name is a string");
    size_t size = 0;
    const char* value = lua_tolstring(L, index, &size);
    if (size > MAX_NAME || !is_text(value, size))
        luaL_error(L, "a name is text of at most %d bytes", static_cast<int>(MAX_NAME));
    return {reinterpret_cast<uint8_t*>(const_cast<char*>(value)), size};
}

// What a value is filed under. It points into the script's string, which stays at `index`.
mod_string_t key(lua_State* L, int index) {
    if (lua_type(L, index) != LUA_TSTRING)
        luaL_error(L, "a key is a string");
    size_t size = 0;
    const char* value = lua_tolstring(L, index, &size);
    if (size == 0 || size > MAX_NAME || !is_text(value, size))
        luaL_error(L, "a key is 1 to %d bytes of text", static_cast<int>(MAX_NAME));
    return {reinterpret_cast<uint8_t*>(const_cast<char*>(value)), size};
}

// Pushes the value `kept` holds, as `storage.set` and `timers.start` wrote it; false, with
// nothing pushed, when it is damaged.
bool unpack(lua_State* L, const std::string& kept) {
    int top = lua_gettop(L);
    Reader in = {kept.data(), kept.size()};
    const char* format = take(in, 1);
    if (format != nullptr && *format == FORMAT && decode(L, in, 0) && in.left == 0)
        return true;
    lua_settop(L, top);
    return false;
}

// The value at `index` as it is kept.
std::string pack(lua_State* L, int index) {
    std::string kept;
    kept.push_back(FORMAT);
    encode(L, index, 0, kept);
    return kept;
}

int storage_get(lua_State* L) {
    keeping(L);
    mod_string_t where = key(L, 1);
    mossholm_script_api_storage_stored_value_t found;
    if (!mossholm_script_api_storage_get(&where, &found)) {
        lua_pushnil(L);
        return 1;
    }
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_storage_stored_value_free(&found);
    if (!unpack(L, kept))
        luaL_error(L, "the saved value is damaged");
    return 1;
}

int storage_keys(lua_State* L) {
    keeping(L);
    mod_string_t prefix = borrowed(L, 1);
    bool pages = !lua_isnoneornil(L, 2);
    mod_string_t after = {};
    if (pages)
        after = key(L, 2);
    mossholm_script_api_storage_list_storage_key_t found{};
    mossholm_script_api_storage_keys(&prefix, pages ? &after : nullptr, &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_name(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int storage_set(lua_State* L) {
    keeping(L);
    // `set(key)` is a mistake more often than a wish to forget.
    if (lua_gettop(L) < 2)
        luaL_error(L, "a value to keep, or nil to forget");
    mod_string_t where = key(L, 1);
    bool forget = lua_isnil(L, 2);
    std::string kept = forget ? std::string() : pack(L, 2);
    mossholm_script_api_storage_stored_value_t value = {
        reinterpret_cast<uint8_t*>(&kept[0]), kept.size()};
    lua_pushboolean(L, mossholm_script_api_storage_set(&where, forget ? nullptr : &value));
    return 1;
}

// ---- What a mod keeps on stacks -------------------------------------------------------------

// Where a stack is, as `set_here` files it.
std::string stack_of_player(uint32_t who, uint32_t slot) {
    return "p" + std::to_string(who) + ":" + std::to_string(slot);
}

template <typename Pos> std::string stack_of_cell(const Pos& at, uint32_t slot) {
    const std::string realm = at.realm.is_some ? std::to_string(at.realm.val) + "/" : "";
    return "c" + realm + std::to_string(at.x) + "," + std::to_string(at.y) + "," +
           std::to_string(at.z) + ":" + std::to_string(slot);
}

// Pushes what `kept` holds, `nil` for nothing.
int push_kept(lua_State* L, const std::string& kept) {
    if (kept.empty())
        lua_pushnil(L);
    else if (!unpack(L, kept))
        luaL_error(L, "the saved value is damaged");
    return 1;
}

int items_data(lua_State* L) {
    reading(L);
    uint32_t who = player(L, 1);
    uint32_t slot = slot_number(L, 2);
    auto set = set_here.find(stack_of_player(who, slot));
    if (set != set_here.end())
        return push_kept(L, set->second);
    mossholm_script_api_items_stored_value_t found{};
    if (!mossholm_script_api_items_data(who, slot, &found))
        return push_kept(L, std::string());
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_items_stored_value_free(&found);
    return push_kept(L, kept);
}

int containers_data(lua_State* L) {
    reading(L);
    mossholm_script_api_containers_pos_t at = position(L, 1);
    uint32_t slot = slot_number(L, 2);
    auto set = set_here.find(stack_of_cell(at, slot));
    if (set != set_here.end())
        return push_kept(L, set->second);
    mossholm_script_api_containers_stored_value_t found{};
    if (!mossholm_script_api_containers_data(&at, slot, &found))
        return push_kept(L, std::string());
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_containers_stored_value_free(&found);
    return push_kept(L, kept);
}

// What this mod keeps on a block. `set_here` files it as the slot 0 of its cell, which no
// container has.
int blocks_data(lua_State* L) {
    reading(L);
    mossholm_script_api_types_pos_t at = position(L, 1);
    auto set = set_here.find(stack_of_cell(at, 0));
    if (set != set_here.end())
        return push_kept(L, set->second);
    mossholm_script_api_blocks_stored_value_t found{};
    if (!mossholm_script_api_blocks_data(&at, &found))
        return push_kept(L, std::string());
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_blocks_stored_value_free(&found);
    return push_kept(L, kept);
}

// What `ask` answers of the block named: a table the host wrote as a kept value.
template <typename Ask> int push_of_block(lua_State* L, Ask ask) {
    reading(L);
    mod_string_t which = name(L, 1);
    mossholm_script_api_blocks_stored_value_t found{};
    bool there = ask(&which, &found);
    mod_string_free(&which);
    if (!there) {
        lua_pushnil(L);
        return 1;
    }
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_blocks_stored_value_free(&found);
    if (!unpack(L, kept))
        luaL_error(L, "what the server says of the block is damaged");
    return 1;
}

int blocks_params(lua_State* L) {
    return push_of_block(L, mossholm_script_api_blocks_params);
}

int blocks_properties(lua_State* L) {
    return push_of_block(L, mossholm_script_api_blocks_properties);
}

int blocks_origin(lua_State* L) {
    reading(L);
    mossholm_script_api_blocks_pos_t at = position(L, 1);
    mossholm_script_api_blocks_pos_t found;
    if (mossholm_script_api_blocks_origin(&at, &found))
        push_position(L, found);
    else
        lua_pushnil(L);
    return 1;
}

// The questions a structure counts as beside its own: `STRUCTURE_QUESTIONS` of the host's `script.rs`, less one.
constexpr uint32_t MORE_FOR_A_STRUCTURE = 7;

int blocks_structure(lua_State* L) {
    reading(L);
    question(L, MORE_FOR_A_STRUCTURE);
    mossholm_script_api_blocks_pos_t at = position(L, 1);
    bool only = !lua_isnoneornil(L, 2);
    mod_string_t letter = only ? borrowed(L, 2) : mod_string_t{};
    bool pages = !lua_isnoneornil(L, 3);
    mossholm_script_api_blocks_pos_t after = {};
    if (pages)
        after = position(L, 3);
    mossholm_script_api_blocks_list_pos_t found{};
    if (!mossholm_script_api_blocks_structure(&at, only ? &letter : nullptr,
                                              pages ? &after : nullptr, &found)) {
        lua_pushnil(L);
        return 1;
    }
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_position(L, found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

// The cells a box has at most, and those one question pays for: as the host's `block_box.rs`. Few enough for a script
// that reads too many of them to be told so before it runs out of steps, which would end the instance.
constexpr uint64_t MAX_BOX_CELLS = 4096;
constexpr uint64_t CELLS_A_QUESTION = 32;

int blocks_get_box(lua_State* L) {
    reading(L);
    mossholm_script_api_blocks_pos_t first = position(L, 1);
    mossholm_script_api_blocks_pos_t second = position(L, 2);
    if (first.realm.is_some != second.realm.is_some || first.realm.val != second.realm.val)
        luaL_error(L, "a box is in one realm");
    const int64_t sides[3] = {int64_t{first.x} - second.x, int64_t{first.y} - second.y,
                              int64_t{first.z} - second.z};
    uint64_t cells = 1;
    for (int64_t side : sides) {
        uint64_t length = static_cast<uint64_t>(side < 0 ? -side : side) + 1;
        // Each is looked at before it is multiplied: the product cannot overflow.
        if (length > MAX_BOX_CELLS || cells * length > MAX_BOX_CELLS)
            luaL_error(L, "a box of more than %d cells", static_cast<int>(MAX_BOX_CELLS));
        cells *= length;
    }
    question(L, static_cast<uint32_t>((cells + CELLS_A_QUESTION - 1) / CELLS_A_QUESTION) - 1);
    mossholm_script_api_blocks_block_box_t found{};
    mossholm_script_api_blocks_get_box(&first, &second, &found);
    if (found.cells.len == 0)
        luaL_error(L, "the names of its blocks are too long: `script_answer_kib` in server.ron");
    // Each name is one string of the VM, whatever the cells that hold it.
    lua_createtable(L, static_cast<int>(found.names.len), 0);
    for (size_t i = 0; i < found.names.len; i++) {
        push_name(L, &found.names.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.names.ptr);
    lua_createtable(L, static_cast<int>(found.cells.len), 0);
    for (size_t i = 0; i < found.cells.len; i++) {
        if (found.cells.ptr[i] == 0)
            lua_pushboolean(L, false);
        else
            lua_rawgeti(L, -2, found.cells.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.cells.ptr);
    return 1;
}

int blocks_revision(lua_State* L) {
    reading(L);
    mossholm_script_api_blocks_pos_t at = position(L, 1);
    uint32_t found = 0;
    if (mossholm_script_api_blocks_revision(&at, &found))
        lua_pushnumber(L, found);
    else
        lua_pushnil(L);
    return 1;
}

// ---- Timers ----------------------------------------------------------------------------------

int timers_start(lua_State* L) {
    keeping(L);
    mod_string_t which = key(L, 1);
    double seconds = luaL_checknumber(L, 2);
    // Refuses what is not a number too.
    if (!(seconds >= 0 && seconds <= MAX_SECONDS))
        luaL_error(L, "a timer waits from 0 to %d seconds", static_cast<int>(MAX_SECONDS));
    bool carries = !lua_isnoneornil(L, 3);
    std::string kept = carries ? pack(L, 3) : std::string();
    mossholm_script_api_timers_stored_value_t value = {
        reinterpret_cast<uint8_t*>(&kept[0]), kept.size()};
    lua_pushboolean(
        L, mossholm_script_api_timers_start(&which, seconds, carries ? &value : nullptr));
    return 1;
}

int timers_stop(lua_State* L) {
    keeping(L);
    mod_string_t which = key(L, 1);
    lua_pushboolean(L, mossholm_script_api_timers_stop(&which));
    return 1;
}

int timers_left(lua_State* L) {
    keeping(L);
    mod_string_t which = key(L, 1);
    double left = 0;
    if (mossholm_script_api_timers_left(&which, &left))
        lua_pushnumber(L, left);
    else
        lua_pushnil(L);
    return 1;
}

// ---- More of what is asked of the world ------------------------------------------------------

int items_count(lua_State* L) {
    reading(L);
    uint32_t who = player(L, 1);
    mod_string_t item = borrowed(L, 2);
    lua_pushnumber(L, mossholm_script_api_items_count(who, &item));
    return 1;
}

// The bindings' name for a list is theirs: it is read off the call that fills it.
template <typename List> int list_of_numbers(lua_State* L, void (*fill)(List*)) {
    List found{};
    fill(&found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        lua_pushnumber(L, static_cast<double>(found.ptr[i]));
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int players_all(lua_State* L) {
    reading(L);
    return list_of_numbers(L, mossholm_script_api_players_all);
}

int time_now(lua_State* L) {
    reading(L);
    lua_pushnumber(L, mossholm_script_api_time_now());
    return 1;
}

// What a container's two counts share: `fill` answers, or says there is nothing to count.
int container_number(lua_State* L, bool (*fill)(mossholm_script_api_containers_pos_t*,
                                                mossholm_script_api_containers_item_name_t*,
                                                uint32_t*)) {
    reading(L);
    mossholm_script_api_containers_pos_t at = position(L, 1);
    mod_string_t item = borrowed(L, 2);
    uint32_t found = 0;
    if (fill(&at, &item, &found))
        lua_pushnumber(L, found);
    else
        lua_pushnil(L);
    return 1;
}

int containers_count(lua_State* L) {
    return container_number(L, mossholm_script_api_containers_count);
}

int containers_space(lua_State* L) {
    return container_number(L, mossholm_script_api_containers_space);
}

int containers_items(lua_State* L) {
    reading(L);
    mossholm_script_api_containers_pos_t at = position(L, 1);
    mossholm_script_api_containers_list_item_name_t found{};
    mossholm_script_api_containers_items(&at, &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_name(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int fluids_held(lua_State* L) {
    reading(L);
    mossholm_script_api_fluids_pos_t at = position(L, 1);
    mossholm_script_api_fluids_block_name_t found;
    if (mossholm_script_api_fluids_held(&at, &found))
        push_name(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

// What the two numbers of a block that keeps a fluid share.
int fluid_number(lua_State* L, bool (*fill)(mossholm_script_api_fluids_pos_t*, uint32_t*)) {
    reading(L);
    mossholm_script_api_fluids_pos_t at = position(L, 1);
    uint32_t found = 0;
    if (fill(&at, &found))
        lua_pushnumber(L, found);
    else
        lua_pushnil(L);
    return 1;
}

int fluids_amount(lua_State* L) {
    return fluid_number(L, mossholm_script_api_fluids_amount);
}

int fluids_capacity(lua_State* L) {
    return fluid_number(L, mossholm_script_api_fluids_capacity);
}

int fluids_space(lua_State* L) {
    reading(L);
    mossholm_script_api_fluids_pos_t at = position(L, 1);
    mod_string_t fluid = borrowed(L, 2);
    uint32_t found = 0;
    if (mossholm_script_api_fluids_space(&at, &fluid, &found))
        lua_pushnumber(L, found);
    else
        lua_pushnil(L);
    return 1;
}

int time_hour(lua_State* L) {
    reading(L);
    uint32_t realm;
    bool other = realm_number(L, 1, &realm);
    lua_pushnumber(L, mossholm_script_api_time_hour(other ? &realm : nullptr));
    return 1;
}

int time_day(lua_State* L) {
    reading(L);
    uint32_t realm;
    bool other = realm_number(L, 1, &realm);
    lua_pushnumber(L, mossholm_script_api_time_day(other ? &realm : nullptr));
    return 1;
}

int weather_current(lua_State* L) {
    reading(L);
    uint32_t realm;
    bool other = realm_number(L, 1, &realm);
    mod_string_t found;
    if (mossholm_script_api_weather_current(other ? &realm : nullptr, &found))
        push_name(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

int weather_left(lua_State* L) {
    reading(L);
    uint32_t realm;
    bool other = realm_number(L, 1, &realm);
    double left = 0;
    if (mossholm_script_api_weather_left(other ? &realm : nullptr, &left))
        lua_pushnumber(L, left);
    else
        lua_pushnil(L);
    return 1;
}

int realms_all(lua_State* L) {
    reading(L);
    mod_list_string_t found{};
    mossholm_script_api_realms_all(&found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_name(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int realms_numbers(lua_State* L) {
    reading(L);
    return list_of_numbers(L, mossholm_script_api_realms_numbers);
}

int realms_name(lua_State* L) {
    reading(L);
    uint32_t realm;
    bool other = realm_number(L, 1, &realm);
    mod_string_t found;
    if (mossholm_script_api_realms_name(other ? &realm : nullptr, &found))
        push_name(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

int realms_is_open(lua_State* L) {
    reading(L);
    uint32_t realm;
    bool other = realm_number(L, 1, &realm);
    lua_pushboolean(L, mossholm_script_api_realms_is_open(other ? &realm : nullptr));
    return 1;
}

int realms_players(lua_State* L) {
    reading(L);
    uint32_t realm;
    bool other = realm_number(L, 1, &realm);
    mossholm_script_api_realms_list_player_t found{};
    mossholm_script_api_realms_players(other ? &realm : nullptr, &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        lua_pushnumber(L, static_cast<double>(found.ptr[i]));
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int modes_of(lua_State* L) {
    reading(L);
    mod_string_t found;
    if (mossholm_script_api_modes_of(player(L, 1), &found))
        push_name(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

int modes_rule(lua_State* L) {
    reading(L);
    uint32_t who = player(L, 1);
    mod_string_t rule = borrowed(L, 2);
    bool holds = false;
    if (mossholm_script_api_modes_rule(who, &rule, &holds))
        lua_pushboolean(L, holds);
    else
        lua_pushnil(L);
    return 1;
}

int modes_all(lua_State* L) {
    reading(L);
    mossholm_script_api_modes_list_mode_name_t found{};
    mossholm_script_api_modes_all(&found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_name(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int gauges_get(lua_State* L) {
    reading(L);
    uint32_t who = player(L, 1);
    mod_string_t gauge = borrowed(L, 2);
    double value = 0;
    if (mossholm_script_api_gauges_get(who, &gauge, &value))
        lua_pushnumber(L, value);
    else
        lua_pushnil(L);
    return 1;
}

int gauges_max(lua_State* L) {
    reading(L);
    uint32_t who = player(L, 1);
    mod_string_t gauge = borrowed(L, 2);
    double value = 0;
    if (mossholm_script_api_gauges_max(who, &gauge, &value))
        lua_pushnumber(L, value);
    else
        lua_pushnil(L);
    return 1;
}

int statuses_has(lua_State* L) {
    reading(L);
    uint32_t who = player(L, 1);
    mod_string_t status = borrowed(L, 2);
    lua_pushboolean(L, mossholm_script_api_statuses_has(who, &status));
    return 1;
}

int statuses_left(lua_State* L) {
    reading(L);
    uint32_t who = player(L, 1);
    mod_string_t status = borrowed(L, 2);
    double left = 0;
    if (mossholm_script_api_statuses_left(who, &status, &left))
        lua_pushnumber(L, left);
    else
        lua_pushnil(L);
    return 1;
}

int realms_key(lua_State* L) {
    reading(L);
    uint32_t realm;
    bool other = realm_number(L, 1, &realm);
    mod_string_t found;
    if (mossholm_script_api_realms_key(other ? &realm : nullptr, &found))
        push_name(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

// `realms.find(realm, key?)`.
int realms_find(lua_State* L) {
    reading(L);
    mod_string_t file = borrowed(L, 1);
    bool keyed = !lua_isnoneornil(L, 2);
    mod_string_t which{};
    if (keyed)
        which = borrowed(L, 2);
    uint32_t found = 0;
    if (mossholm_script_api_realms_find(&file, keyed ? &which : nullptr, &found))
        lua_pushnumber(L, found);
    else
        lua_pushnil(L);
    return 1;
}

// `held.list(player)`, in the order they were left.
int held_list(lua_State* L) {
    reading(L);
    mossholm_script_api_held_list_waiting_stack_t found{};
    mossholm_script_api_held_list(player(L, 1), &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        lua_createtable(L, 0, 7);
        lua_pushnumber(L, found.ptr[i].slot);
        lua_setfield(L, -2, "slot");
        push_name(L, &found.ptr[i].item);
        lua_setfield(L, -2, "item");
        lua_pushnumber(L, found.ptr[i].count);
        lua_setfield(L, -2, "count");
        lua_pushnumber(L, found.ptr[i].wear);
        lua_setfield(L, -2, "wear");
        push_name(L, &found.ptr[i].realm);
        lua_setfield(L, -2, "realm");
        lua_pushnumber(L, found.ptr[i].left);
        lua_setfield(L, -2, "left");
        lua_pushboolean(L, found.ptr[i].returns);
        lua_setfield(L, -2, "returns");
        lua_setreadonly(L, -1, true);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int screens_shown(lua_State* L) {
    reading(L);
    mod_string_t shown;
    if (mossholm_script_api_screens_shown(player(L, 1), &shown))
        push_name(L, &shown);
    else
        lua_pushnil(L);
    return 1;
}

int screens_input(lua_State* L) {
    reading(L);
    uint32_t who = player(L, 1);
    mod_string_t screen = borrowed(L, 2);
    mod_string_t which = borrowed(L, 3);
    mossholm_script_api_screens_stored_value_t found{};
    if (!mossholm_script_api_screens_input(who, &screen, &which, &found))
        return push_kept(L, std::string());
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_screens_stored_value_free(&found);
    return push_kept(L, kept);
}

int commands_add(lua_State* L) {
    if (!loading)
        luaL_error(L, "commands are added as the script loads");
    mod_string_t which = name(L, 1);
    bool added = mossholm_script_api_commands_add(&which);
    mod_string_free(&which);
    lua_pushboolean(L, added);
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

// Pushes the stacks inside one, in the order of their slots, and frees them.
void push_inside(lua_State* L, mossholm_script_api_types_inner_stack_t* stacks, size_t len) {
    lua_createtable(L, static_cast<int>(len), 0);
    for (size_t i = 0; i < len; i++) {
        lua_createtable(L, 0, 4);
        lua_pushnumber(L, stacks[i].slot);
        lua_setfield(L, -2, "slot");
        push_name(L, &stacks[i].item);
        lua_setfield(L, -2, "item");
        lua_pushnumber(L, stacks[i].count);
        lua_setfield(L, -2, "count");
        lua_pushnumber(L, stacks[i].wear);
        lua_setfield(L, -2, "wear");
        lua_setreadonly(L, -1, true);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(stacks);
}

// `items.worn(player)`, in the order of the slots.
int items_worn(lua_State* L) {
    reading(L);
    mossholm_script_api_items_list_worn_stack_t found{};
    mossholm_script_api_items_worn(player(L, 1), &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        lua_createtable(L, 0, 4);
        push_name(L, &found.ptr[i].place);
        lua_setfield(L, -2, "place");
        lua_pushnumber(L, found.ptr[i].slot);
        lua_setfield(L, -2, "slot");
        push_name(L, &found.ptr[i].item);
        lua_setfield(L, -2, "item");
        lua_pushnumber(L, found.ptr[i].wear);
        lua_setfield(L, -2, "wear");
        lua_setreadonly(L, -1, true);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int items_inside(lua_State* L) {
    reading(L);
    mossholm_script_api_items_list_inner_stack_t found{};
    mossholm_script_api_items_inside(player(L, 1), slot_number(L, 2), &found);
    push_inside(L, found.ptr, found.len);
    return 1;
}

int containers_inside(lua_State* L) {
    reading(L);
    mossholm_script_api_containers_pos_t at = position(L, 1);
    mossholm_script_api_containers_list_inner_stack_t found{};
    mossholm_script_api_containers_inside(&at, slot_number(L, 2), &found);
    push_inside(L, found.ptr, found.len);
    return 1;
}

// Pushes what a stack is improved by, and frees it.
void push_improvements(lua_State* L, mossholm_script_api_types_improvement_t* all, size_t len) {
    lua_createtable(L, static_cast<int>(len), 0);
    for (size_t i = 0; i < len; i++) {
        lua_createtable(L, 0, 2);
        push_name(L, &all[i].name);
        lua_setfield(L, -2, "name");
        lua_pushnumber(L, all[i].level);
        lua_setfield(L, -2, "level");
        lua_setreadonly(L, -1, true);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(all);
}

int items_improvements(lua_State* L) {
    reading(L);
    mossholm_script_api_items_list_improvement_t found{};
    mossholm_script_api_items_improvements(player(L, 1), slot_number(L, 2), &found);
    push_improvements(L, found.ptr, found.len);
    return 1;
}

// What the file of an item says of it, frozen.
int items_kind(lua_State* L) {
    reading(L);
    mod_string_t which = borrowed(L, 1);
    mossholm_script_api_types_item_kind_t found{};
    if (!mossholm_script_api_items_kind(&which, &found)) {
        lua_pushnil(L);
        return 1;
    }
    auto number = [L](const char* name, double value) {
        lua_pushnumber(L, value);
        lua_setfield(L, -2, name);
    };
    auto flag = [L](const char* name, bool value) {
        lua_pushboolean(L, value);
        lua_setfield(L, -2, name);
    };
    lua_createtable(L, 0, 11);
    number("stack", found.stack);
    if (found.uses.is_some)
        number("uses", found.uses.val);
    lua_createtable(L, static_cast<int>(found.tools.len), 0);
    for (size_t i = 0; i < found.tools.len; i++) {
        auto* tool = &found.tools.ptr[i];
        lua_createtable(L, 0, 3);
        push_name(L, &tool->tool_class);
        lua_setfield(L, -2, "class");
        number("tier", tool->tier);
        number("speed", tool->speed);
        lua_setreadonly(L, -1, true);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.tools.ptr);
    lua_setreadonly(L, -1, true);
    lua_setfield(L, -2, "tools");
    if (found.places.is_some) {
        push_name(L, &found.places.val);
        lua_setfield(L, -2, "places");
    }
    number("places_takes", found.places_takes);
    if (found.places_within.is_some)
        number("places_within", found.places_within.val);
    if (found.projectile.is_some) {
        push_name(L, &found.projectile.val);
        lua_setfield(L, -2, "projectile");
    }
    flag("thrown", found.thrown);
    flag("drawn", found.drawn);
    flag("consumed", found.consumed);
    if (found.holds.is_some)
        number("holds", found.holds.val);
    lua_setreadonly(L, -1, true);
    return 1;
}

int items_goes_on(lua_State* L) {
    reading(L);
    mod_string_t item = borrowed(L, 1);
    mod_string_t block = borrowed(L, 2);
    lua_pushboolean(L, mossholm_script_api_items_goes_on(&item, &block));
    return 1;
}

int items_shoots(lua_State* L) {
    reading(L);
    mod_string_t item = borrowed(L, 1);
    mod_string_t other = borrowed(L, 2);
    lua_pushboolean(L, mossholm_script_api_items_shoots(&item, &other));
    return 1;
}

int containers_improvements(lua_State* L) {
    reading(L);
    mossholm_script_api_containers_pos_t at = position(L, 1);
    mossholm_script_api_containers_list_improvement_t found{};
    mossholm_script_api_containers_improvements(&at, slot_number(L, 2), &found);
    push_improvements(L, found.ptr, found.len);
    return 1;
}

int items_put_inside(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_PUT_INSIDE);
    out.val.items_put_inside.player = player(L, 1);
    out.val.items_put_inside.slot = slot_number(L, 2);
    out.val.items_put_inside.from_slot = slot_number(L, 3);
    out.val.items_put_inside.count = static_cast<uint32_t>(whole(L, 4, 1, 65535, "a count"));
    asked.push_back(out);
    return 0;
}

int items_take_inside(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_TAKE_INSIDE);
    out.val.items_take_inside.player = player(L, 1);
    out.val.items_take_inside.slot = slot_number(L, 2);
    out.val.items_take_inside.inner_slot = slot_number(L, 3);
    out.val.items_take_inside.count = static_cast<uint32_t>(whole(L, 4, 1, 65535, "a count"));
    asked.push_back(out);
    return 0;
}

int containers_put_inside(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_PUT_INSIDE);
    out.val.containers_put_inside.at = position(L, 1);
    out.val.containers_put_inside.slot = slot_number(L, 2);
    out.val.containers_put_inside.from_slot = slot_number(L, 3);
    out.val.containers_put_inside.count = static_cast<uint32_t>(whole(L, 4, 1, 65535, "a count"));
    asked.push_back(out);
    return 0;
}

int containers_take_inside(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_TAKE_INSIDE);
    out.val.containers_take_inside.at = position(L, 1);
    out.val.containers_take_inside.slot = slot_number(L, 2);
    out.val.containers_take_inside.inner_slot = slot_number(L, 3);
    out.val.containers_take_inside.count = static_cast<uint32_t>(whole(L, 4, 1, 65535, "a count"));
    asked.push_back(out);
    return 0;
}

// `kept` as a command carries it: its own copy, freed with the command.
template <typename Value> void carry(Value& out, const std::string& kept) {
    uint8_t* bytes = static_cast<uint8_t*>(need(kept.size()));
    std::memcpy(bytes, kept.data(), kept.size());
    out.ptr = bytes;
    out.len = kept.size();
}

// A text of a tooltip: a string, or a number written out.
mod_string_t label_text(lua_State* L, int index, size_t most) {
    int kind = lua_type(L, index);
    if (kind != LUA_TSTRING && kind != LUA_TNUMBER)
        luaL_error(L, "a tooltip's line and its values are strings or numbers");
    size_t size = 0;
    // A number becomes its text where it is, so never call this on a table's key.
    const char* value = lua_tolstring(L, index, &size);
    if (size > most)
        luaL_error(L, "a tooltip's text of more than %d bytes", static_cast<int>(most));
    if (!is_text(value, size))
        luaL_error(L, "a tooltip's text is text");
    mod_string_t out;
    mod_string_dup_n(&out, value, size);
    return out;
}

constexpr int MAX_LABEL_LINES = 4;
constexpr int MAX_LABEL_ARGS = 4;
constexpr size_t MAX_LABEL_LINE = 64;
constexpr size_t MAX_LABEL_ARG = 32;

// The `lines` and `bar` at `index` and after it, into a command. Each line is a text, or a table
// of a text and what stands in it. A Lua error leaves what was copied so far: a few hundred
// bytes of the script's own memory. An empty list stays null: nothing frees a list of none.
template <typename Lines, typename Bar> void label(lua_State* L, int index, Lines& lines, Bar& bar) {
    if (!lua_isnoneornil(L, index)) {
        luaL_checktype(L, index, LUA_TTABLE);
        int count = lua_objlen(L, index);
        if (count > MAX_LABEL_LINES)
            luaL_error(L, "%d lines at most", MAX_LABEL_LINES);
        if (count > 0) {
            size_t size = static_cast<size_t>(count) * sizeof(*lines.ptr);
            lines.ptr = static_cast<mossholm_script_api_types_label_line_t*>(need(size));
            std::memset(lines.ptr, 0, size);
        }
        lines.len = static_cast<size_t>(count);
        for (int i = 0; i < count; i++) {
            auto& line = lines.ptr[i];
            lua_rawgeti(L, index, i + 1);
            int entry = lua_gettop(L);
            if (lua_type(L, entry) != LUA_TTABLE) {
                line.text = label_text(L, entry, MAX_LABEL_LINE);
                lua_pop(L, 1);
                continue;
            }
            int values = lua_objlen(L, entry) - 1;
            if (values < 0 || values > MAX_LABEL_ARGS)
                luaL_error(L, "a line is a text and %d values at most", MAX_LABEL_ARGS);
            lua_rawgeti(L, entry, 1);
            line.text = label_text(L, -1, MAX_LABEL_LINE);
            lua_pop(L, 1);
            if (values > 0)
                line.args.ptr = static_cast<mod_string_t*>(
                    need(static_cast<size_t>(values) * sizeof(mod_string_t)));
            line.args.len = static_cast<size_t>(values);
            for (int j = 0; j < values; j++) {
                lua_rawgeti(L, entry, j + 2);
                line.args.ptr[j] = label_text(L, -1, MAX_LABEL_ARG);
                lua_pop(L, 1);
            }
            lua_pop(L, 1);
        }
    }
    if (!lua_isnoneornil(L, index + 1)) {
        if (lua_type(L, index + 1) != LUA_TNUMBER)
            luaL_error(L, "a bar is a number from 0 to 1");
        bar.is_some = true;
        bar.val = lua_tonumber(L, index + 1);
    }
}

int blocks_set_label(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_BLOCKS_SET_LABEL);
    // `set_label(at)` is a mistake more often than a wish to take away.
    if (lua_gettop(L) < 2)
        luaL_error(L, "lines to show, or nil to take them away");
    out.val.blocks_set_label.at = position(L, 1);
    label(L, 2, out.val.blocks_set_label.lines, out.val.blocks_set_label.bar);
    asked.push_back(out);
    return 0;
}

int items_set_label(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_SET_LABEL);
    if (lua_gettop(L) < 3)
        luaL_error(L, "lines to show, or nil to take them away");
    out.val.items_set_label.player = player(L, 1);
    out.val.items_set_label.slot = slot_number(L, 2);
    label(L, 3, out.val.items_set_label.lines, out.val.items_set_label.bar);
    asked.push_back(out);
    return 0;
}

int containers_set_label(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_SET_LABEL);
    if (lua_gettop(L) < 3)
        luaL_error(L, "lines to show, or nil to take them away");
    out.val.containers_set_label.at = position(L, 1);
    out.val.containers_set_label.slot = slot_number(L, 2);
    label(L, 3, out.val.containers_set_label.lines, out.val.containers_set_label.bar);
    asked.push_back(out);
    return 0;
}

int blocks_set(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_BLOCKS_SET);
    out.val.blocks_set.at = position(L, 1);
    bool asks = !lua_isnoneornil(L, 3);
    if (asks)
        borrowed(L, 3);
    // A bad `was` has raised by now, before anything was allocated for the command.
    out.val.blocks_set.block = name(L, 2);
    out.val.blocks_set.was.is_some = asks;
    if (asks)
        out.val.blocks_set.was.val = name(L, 3);
    asked.push_back(out);
    return 0;
}

int blocks_set_data(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_BLOCKS_SET_DATA);
    if (lua_gettop(L) < 2)
        luaL_error(L, "a value to keep, or nil to take it away");
    out.val.blocks_set_data.at = position(L, 1);
    bool keeps = !lua_isnil(L, 2);
    std::string kept = keeps ? pack(L, 2) : std::string();
    out.val.blocks_set_data.value.is_some = keeps;
    if (keeps)
        carry(out.val.blocks_set_data.value.val, kept);
    asked.push_back(out);
    set_here[stack_of_cell(out.val.blocks_set_data.at, 0)] = kept;
    return 0;
}

// `containers.refuse(why?)`, as `blocks.refuse`.
int containers_refuse(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_REFUSE);
    if (lua_isnoneornil(L, 1)) {
        lua_settop(L, 0);
        lua_pushliteral(L, "");
    }
    out.val.containers_refuse.why = name(L, 1);
    asked.push_back(out);
    return 0;
}

// `items.refuse(why?)`, as `blocks.refuse`.
int items_refuse(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_REFUSE);
    if (lua_isnoneornil(L, 1)) {
        lua_settop(L, 0);
        lua_pushliteral(L, "");
    }
    out.val.items_refuse.why = name(L, 1);
    asked.push_back(out);
    return 0;
}

// `ground.refuse(why?)`, as `blocks.refuse`.
int ground_refuse(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GROUND_REFUSE);
    if (lua_isnoneornil(L, 1)) {
        lua_settop(L, 0);
        lua_pushliteral(L, "");
    }
    out.val.ground_refuse.why = name(L, 1);
    asked.push_back(out);
    return 0;
}

// `projectiles.refuse(why?)`, as `blocks.refuse`.
int projectiles_refuse(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_PROJECTILES_REFUSE);
    if (lua_isnoneornil(L, 1)) {
        lua_settop(L, 0);
        lua_pushliteral(L, "");
    }
    out.val.projectiles_refuse.why = name(L, 1);
    asked.push_back(out);
    return 0;
}

// `items.give_more(item, count, data?, lines?, bar?)`: heard by the host from `on_block_gives` and `on_creature_gives`
// alone, as the one below.
int items_give_more(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_GIVE_MORE);
    out.val.items_give_more.count = static_cast<uint32_t>(whole(L, 2, 1, 65535, "a count"));
    bool keeps = !lua_isnoneornil(L, 3);
    std::string kept = keeps ? pack(L, 3) : std::string();
    // Before the name and the data are copied for the command, which a bad label would leave.
    label(L, 4, out.val.items_give_more.lines, out.val.items_give_more.bar);
    out.val.items_give_more.item = name(L, 1);
    out.val.items_give_more.data.is_some = keeps;
    if (keeps)
        carry(out.val.items_give_more.data.val, kept);
    asked.push_back(out);
    return 0;
}

// `items.give_less(item, count)`.
int items_give_less(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_GIVE_LESS);
    out.val.items_give_less.count = static_cast<uint32_t>(whole(L, 2, 1, 65535, "a count"));
    out.val.items_give_less.item = name(L, 1);
    asked.push_back(out);
    return 0;
}

// `creatures.refuse(why?)`, as `blocks.refuse`.
int creatures_refuse(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_REFUSE);
    if (lua_isnoneornil(L, 1)) {
        lua_settop(L, 0);
        lua_pushliteral(L, "");
    }
    out.val.creatures_refuse.why = name(L, 1);
    asked.push_back(out);
    return 0;
}

// `blocks.refuse(why?)`: heard by the host from a handler that decides alone.
int blocks_refuse(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_BLOCKS_REFUSE);
    if (lua_isnoneornil(L, 1)) {
        lua_settop(L, 0);
        lua_pushliteral(L, "");
    }
    out.val.blocks_refuse.why = name(L, 1);
    asked.push_back(out);
    return 0;
}

int items_give(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_GIVE);
    out.val.items_give.player = player(L, 1);
    out.val.items_give.count = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a count"));
    bool keeps = !lua_isnoneornil(L, 4);
    std::string kept = keeps ? pack(L, 4) : std::string();
    // Before the name and the data are copied for the command, which a bad label would leave.
    label(L, 5, out.val.items_give.lines, out.val.items_give.bar);
    out.val.items_give.item = name(L, 2);
    out.val.items_give.data.is_some = keeps;
    if (keeps)
        carry(out.val.items_give.data.val, kept);
    asked.push_back(out);
    return 0;
}

int items_take_slot(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_TAKE_SLOT);
    out.val.items_take_slot.player = player(L, 1);
    out.val.items_take_slot.slot = slot_number(L, 2);
    out.val.items_take_slot.count = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a count"));
    asked.push_back(out);
    return 0;
}

int items_set_data(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_SET_DATA);
    // `set_data(player, slot)` is a mistake more often than a wish to take away.
    if (lua_gettop(L) < 3)
        luaL_error(L, "a value to keep, or nil to take it away");
    out.val.items_set_data.player = player(L, 1);
    out.val.items_set_data.slot = slot_number(L, 2);
    bool keeps = !lua_isnil(L, 3);
    std::string kept = keeps ? pack(L, 3) : std::string();
    out.val.items_set_data.value.is_some = keeps;
    if (keeps)
        carry(out.val.items_set_data.value.val, kept);
    asked.push_back(out);
    set_here[stack_of_player(out.val.items_set_data.player, out.val.items_set_data.slot)] = kept;
    return 0;
}

int items_improve(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_IMPROVE);
    bool asks = !lua_isnoneornil(L, 4);
    out.val.items_improve.level.is_some = asks;
    if (asks)
        out.val.items_improve.level.val = static_cast<uint32_t>(whole(L, 4, 0, 100, "a level"));
    out.val.items_improve.player = player(L, 1);
    out.val.items_improve.slot = slot_number(L, 2);
    out.val.items_improve.name = name(L, 3);
    asked.push_back(out);
    return 0;
}

int items_mend(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_MEND);
    out.val.items_mend.player = player(L, 1);
    out.val.items_mend.slot = slot_number(L, 2);
    out.val.items_mend.uses = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a number of uses"));
    asked.push_back(out);
    return 0;
}

int items_take(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_TAKE);
    out.val.items_take.player = player(L, 1);
    out.val.items_take.count = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a count"));
    out.val.items_take.item = name(L, 2);
    asked.push_back(out);
    return 0;
}

int players_teleport(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_PLAYERS_TELEPORT);
    out.val.players_teleport.player = player(L, 1);
    out.val.players_teleport.at = position(L, 2);
    asked.push_back(out);
    return 0;
}

int players_send(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_PLAYERS_SEND);
    out.val.players_send.player = player(L, 1);
    bool keyed = !lua_isnoneornil(L, 3);
    out.val.players_send.realm = name(L, 2);
    out.val.players_send.key.is_some = keyed;
    if (keyed)
        out.val.players_send.key.val = name(L, 3);
    asked.push_back(out);
    return 0;
}

// `players.refuse(why?)`, as `blocks.refuse`.
int players_refuse(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_PLAYERS_REFUSE);
    if (lua_isnoneornil(L, 1)) {
        lua_settop(L, 0);
        lua_pushliteral(L, "");
    }
    out.val.players_refuse.why = name(L, 1);
    asked.push_back(out);
    return 0;
}

// `realms.open(realm, key?, players?)`.
int realms_open(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_REALMS_OPEN);
    bool some = !lua_isnoneornil(L, 3);
    uint32_t listed[MAX_ALLOWED];
    size_t count = 0;
    if (some) {
        luaL_checktype(L, 3, LUA_TTABLE);
        count = static_cast<size_t>(lua_objlen(L, 3));
        // None at all would be anybody or nobody, as one reads it.
        if (count == 0 || count > MAX_ALLOWED)
            luaL_error(L, "a realm is for 1 to %d players, or for anybody when none are given",
                       static_cast<int>(MAX_ALLOWED));
        for (size_t i = 0; i < count; i++) {
            lua_rawgeti(L, 3, static_cast<int>(i) + 1);
            listed[i] = player(L, -1);
            lua_pop(L, 1);
        }
    }
    bool keyed = !lua_isnoneornil(L, 2);
    out.val.realms_open.realm = name(L, 1);
    out.val.realms_open.key.is_some = keyed;
    if (keyed)
        out.val.realms_open.key.val = name(L, 2);
    out.val.realms_open.players.is_some = some;
    if (some) {
        out.val.realms_open.players.val.ptr =
            static_cast<uint32_t*>(need(count * sizeof(uint32_t)));
        out.val.realms_open.players.val.len = count;
        std::memcpy(out.val.realms_open.players.val.ptr, listed, count * sizeof(uint32_t));
    }
    asked.push_back(out);
    return 0;
}

// `realms.close(realm, key)`.
int realms_close(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_REALMS_CLOSE);
    bool keyed = !lua_isnoneornil(L, 2);
    out.val.realms_close.realm = name(L, 1);
    out.val.realms_close.key.is_some = keyed;
    if (keyed)
        out.val.realms_close.key.val = name(L, 2);
    asked.push_back(out);
    return 0;
}

int held_give(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_HELD_GIVE);
    out.val.held_give.player = player(L, 1);
    out.val.held_give.slot = slot_number(L, 2);
    asked.push_back(out);
    return 0;
}

int mods_has(lua_State* L) {
    reading(L);
    mod_string_t script_name = borrowed(L, 1);
    lua_pushboolean(L, mossholm_script_api_mods_has(&script_name));
    return 1;
}

int mods_read(lua_State* L) {
    reading(L);
    mod_string_t pack_name = borrowed(L, 1);
    mod_string_t where = key(L, 2);
    mossholm_script_api_mods_stored_value_t found;
    if (!mossholm_script_api_mods_read(&pack_name, &where, &found)) {
        lua_pushnil(L);
        return 1;
    }
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_mods_stored_value_free(&found);
    if (!unpack(L, kept))
        luaL_error(L, "the published value is damaged");
    return 1;
}

int mods_send(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_MODS_SEND);
    bool carries = !lua_isnoneornil(L, 3);
    std::string kept = carries ? pack(L, 3) : std::string();
    out.val.mods_send.to = name(L, 1);
    out.val.mods_send.topic = name(L, 2);
    out.val.mods_send.value.is_some = carries;
    if (carries)
        carry(out.val.mods_send.value.val, kept);
    asked.push_back(out);
    return 0;
}

int transactions_open(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_TRANSACTIONS_OPEN);
    bool named = !lua_isnoneornil(L, 2);
    out.val.transactions_open.player.is_some = named;
    if (named)
        out.val.transactions_open.player.val = player(L, 2);
    out.val.transactions_open.tag = name(L, 1);
    asked.push_back(out);
    return 0;
}

uint32_t network_number(lua_State* L, int index) {
    return static_cast<uint32_t>(whole(L, index, 0, UINT32_MAX, "a network"));
}

int networks_at(lua_State* L) {
    reading(L);
    mossholm_script_api_networks_pos_t at = position(L, 1);
    mod_string_t kind = borrowed(L, 2);
    uint32_t found = 0;
    if (mossholm_script_api_networks_at(&at, &kind, &found))
        lua_pushnumber(L, found);
    else
        lua_pushnil(L);
    return 1;
}

int networks_count(lua_State* L) {
    reading(L);
    uint32_t network = network_number(L, 1);
    bool only = !lua_isnoneornil(L, 2);
    mod_string_t block = only ? borrowed(L, 2) : mod_string_t{};
    lua_pushnumber(L, mossholm_script_api_networks_count(network, only ? &block : nullptr));
    return 1;
}

int networks_members(lua_State* L) {
    reading(L);
    uint32_t network = network_number(L, 1);
    bool only = !lua_isnoneornil(L, 2);
    mod_string_t block = only ? borrowed(L, 2) : mod_string_t{};
    bool pages = !lua_isnoneornil(L, 3);
    mossholm_script_api_networks_pos_t after = {};
    if (pages)
        after = position(L, 3);
    mossholm_script_api_networks_list_pos_t found{};
    mossholm_script_api_networks_members(network, only ? &block : nullptr,
                                         pages ? &after : nullptr, &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_position(L, found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int players_tell(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_PLAYERS_TELL);
    out.val.players_tell.player = player(L, 1);
    out.val.players_tell.seconds =
        lua_isnoneornil(L, 3) ? 8 : static_cast<uint32_t>(whole(L, 3, 1, 60, "seconds"));
    out.val.players_tell.text = name(L, 2);
    asked.push_back(out);
    return 0;
}

int areas_protect(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_AREAS_PROTECT);
    mod_string_t which = key(L, 1);
    out.val.areas_protect.first = position(L, 2);
    out.val.areas_protect.second = position(L, 3);
    luaL_checktype(L, 4, LUA_TTABLE);
    size_t count = static_cast<size_t>(lua_objlen(L, 4));
    if (count > MAX_ALLOWED)
        luaL_error(L, "an area lists at most %d players", static_cast<int>(MAX_ALLOWED));
    uint32_t listed[MAX_ALLOWED];
    for (size_t i = 0; i < count; i++) {
        lua_rawgeti(L, 4, static_cast<int>(i) + 1);
        listed[i] = player(L, -1);
        lua_pop(L, 1);
    }
    out.val.areas_protect.usable = lua_toboolean(L, 5);
    out.val.areas_protect.harmless = lua_toboolean(L, 6);
    // Nothing raises past here: what is allocated belongs to the command.
    out.val.areas_protect.allowed.len = count;
    out.val.areas_protect.allowed.ptr = nullptr;
    if (count > 0) {
        out.val.areas_protect.allowed.ptr =
            static_cast<uint32_t*>(need(count * sizeof(uint32_t)));
        std::memcpy(out.val.areas_protect.allowed.ptr, listed, count * sizeof(uint32_t));
    }
    mod_string_dup_n(&out.val.areas_protect.name, reinterpret_cast<const char*>(which.ptr),
                     which.len);
    asked.push_back(out);
    return 0;
}

int areas_release(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_AREAS_RELEASE);
    mod_string_t which = key(L, 1);
    mod_string_dup_n(&out.val.areas_release.name, reinterpret_cast<const char*>(which.ptr),
                     which.len);
    asked.push_back(out);
    return 0;
}

// The player and the screen every command of the screens begins with: `target` is the case's.
#define SCREEN_OF(target)                           \
    do {                                            \
        out.val.target.player = player(L, 1);       \
        out.val.target.screen = name(L, 2);         \
    } while (false)

int screens_open(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_OPEN);
    SCREEN_OF(screens_open);
    asked.push_back(out);
    return 0;
}

int screens_close(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_CLOSE);
    SCREEN_OF(screens_close);
    asked.push_back(out);
    return 0;
}

int screens_set_number(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_SET_NUMBER);
    out.val.screens_set_number.number =
        static_cast<int32_t>(whole(L, 4, INT32_MIN, INT32_MAX, "a number"));
    SCREEN_OF(screens_set_number);
    out.val.screens_set_number.name = name(L, 3);
    asked.push_back(out);
    return 0;
}

int screens_set_flag(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_SET_FLAG);
    luaL_checktype(L, 4, LUA_TBOOLEAN);
    out.val.screens_set_flag.flag = lua_toboolean(L, 4);
    SCREEN_OF(screens_set_flag);
    out.val.screens_set_flag.name = name(L, 3);
    asked.push_back(out);
    return 0;
}

int screens_set_text(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_SET_TEXT);
    // A name's bounds are a text's: 256 bytes of UTF-8.
    SCREEN_OF(screens_set_text);
    out.val.screens_set_text.name = name(L, 3);
    out.val.screens_set_text.text = name(L, 4);
    asked.push_back(out);
    return 0;
}

int displays_show(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_DISPLAYS_SHOW);
    SCREEN_OF(displays_show);
    asked.push_back(out);
    return 0;
}

int displays_hide(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_DISPLAYS_HIDE);
    SCREEN_OF(displays_hide);
    asked.push_back(out);
    return 0;
}

int displays_set_number(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_DISPLAYS_SET_NUMBER);
    out.val.displays_set_number.number =
        static_cast<int32_t>(whole(L, 4, INT32_MIN, INT32_MAX, "a number"));
    SCREEN_OF(displays_set_number);
    out.val.displays_set_number.name = name(L, 3);
    asked.push_back(out);
    return 0;
}

int displays_set_flag(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_DISPLAYS_SET_FLAG);
    luaL_checktype(L, 4, LUA_TBOOLEAN);
    out.val.displays_set_flag.flag = lua_toboolean(L, 4);
    SCREEN_OF(displays_set_flag);
    out.val.displays_set_flag.name = name(L, 3);
    asked.push_back(out);
    return 0;
}

int displays_set_text(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_DISPLAYS_SET_TEXT);
    SCREEN_OF(displays_set_text);
    out.val.displays_set_text.name = name(L, 3);
    // As for `screens_set_text`: a name's bounds are a text's.
    out.val.displays_set_text.text = name(L, 4);
    asked.push_back(out);
    return 0;
}

int screens_set_item(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_SET_ITEM);
    bool shows = !lua_isnoneornil(L, 4);
    uint32_t count = shows && !lua_isnoneornil(L, 5)
                         ? static_cast<uint32_t>(whole(L, 5, 1, 65535, "a count"))
                         : 1;
    SCREEN_OF(screens_set_item);
    out.val.screens_set_item.name = name(L, 3);
    out.val.screens_set_item.item.is_some = shows;
    if (shows)
        out.val.screens_set_item.item.val = name(L, 4);
    out.val.screens_set_item.count = count;
    asked.push_back(out);
    return 0;
}

int screens_set_input(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_SET_INPUT);
    // No input holds a table. Nothing is said as `nil`: a value forgotten is a mistake.
    if (lua_isnone(L, 4) || lua_istable(L, 4))
        luaL_error(L, "an input holds a text, a number or a boolean, or nil for no row");
    bool holds = !lua_isnil(L, 4);
    std::string kept = holds ? pack(L, 4) : std::string();
    SCREEN_OF(screens_set_input);
    out.val.screens_set_input.name = name(L, 3);
    out.val.screens_set_input.value.is_some = holds;
    if (holds)
        carry(out.val.screens_set_input.value.val, kept);
    asked.push_back(out);
    return 0;
}

int screens_refuse_option(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_REFUSE_OPTION);
    SCREEN_OF(screens_refuse_option);
    out.val.screens_refuse_option.name = name(L, 3);
    out.val.screens_refuse_option.option = name(L, 4);
    out.val.screens_refuse_option.reason = name(L, 5);
    asked.push_back(out);
    return 0;
}

int screens_allow_option(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_ALLOW_OPTION);
    SCREEN_OF(screens_allow_option);
    out.val.screens_allow_option.name = name(L, 3);
    out.val.screens_allow_option.option = name(L, 4);
    asked.push_back(out);
    return 0;
}

int screens_show_list(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SCREENS_SHOW_LIST);
    // Checked before the names are copied for the command, which an error would leave.
    key(L, 4);
    SCREEN_OF(screens_show_list);
    out.val.screens_show_list.list = name(L, 3);
    out.val.screens_show_list.source = name(L, 4);
    asked.push_back(out);
    return 0;
}

#undef SCREEN_OF

int lists_create(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_LISTS_CREATE);
    key(L, 1);
    // Left out, it is for everyone; an empty table is for nobody.
    bool some = !lua_isnoneornil(L, 4);
    std::vector<uint32_t> players;
    if (some) {
        luaL_checktype(L, 4, LUA_TTABLE);
        size_t count = static_cast<size_t>(lua_objlen(L, 4));
        if (count > MAX_AUDIENCE)
            luaL_error(L, "a source is for at most %d players, or for everyone",
                       static_cast<int>(MAX_AUDIENCE));
        for (size_t i = 0; i < count; i++) {
            lua_rawgeti(L, 4, static_cast<int>(i) + 1);
            players.push_back(player(L, -1));
            lua_pop(L, 1);
        }
    }
    out.val.lists_create.source = name(L, 1);
    out.val.lists_create.screen = name(L, 2);
    out.val.lists_create.list = name(L, 3);
    out.val.lists_create.players.is_some = some;
    // Nothing is allocated for an empty list: nothing would free it.
    if (!players.empty()) {
        size_t size = players.size() * sizeof(uint32_t);
        out.val.lists_create.players.val.ptr = static_cast<uint32_t*>(need(size));
        out.val.lists_create.players.val.len = players.size();
        std::memcpy(out.val.lists_create.players.val.ptr, players.data(), size);
    }
    asked.push_back(out);
    return 0;
}

int lists_allow(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_LISTS_ALLOW);
    key(L, 1);
    out.val.lists_allow.player = player(L, 2);
    out.val.lists_allow.source = name(L, 1);
    asked.push_back(out);
    return 0;
}

int lists_forbid(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_LISTS_FORBID);
    key(L, 1);
    out.val.lists_forbid.player = player(L, 2);
    out.val.lists_forbid.source = name(L, 1);
    asked.push_back(out);
    return 0;
}

// The rows go as a kept value: the server reads them, and says what is wrong with them.
int lists_set(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_LISTS_SET);
    key(L, 1);
    luaL_checktype(L, 2, LUA_TTABLE);
    std::string kept = pack(L, 2);
    out.val.lists_set.source = name(L, 1);
    carry(out.val.lists_set.rows, kept);
    asked.push_back(out);
    return 0;
}

int lists_remove(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_LISTS_REMOVE);
    key(L, 1);
    luaL_checktype(L, 2, LUA_TTABLE);
    int count = lua_objlen(L, 2);
    if (count > MAX_REMOVED)
        luaL_error(L, "more than %d rows removed at once", MAX_REMOVED);
    // Checked whole before any of it is allocated: an error leaves nothing behind.
    for (int i = 1; i <= count; i++) {
        lua_rawgeti(L, 2, i);
        borrowed(L, -1);
        lua_pop(L, 1);
    }
    out.val.lists_remove.source = name(L, 1);
    // Nothing is allocated for an empty list: nothing would free it.
    if (count > 0)
        out.val.lists_remove.ids.ptr =
            static_cast<mod_string_t*>(need(count * sizeof(mod_string_t)));
    out.val.lists_remove.ids.len = count;
    for (int i = 1; i <= count; i++) {
        lua_rawgeti(L, 2, i);
        out.val.lists_remove.ids.ptr[i - 1] = name(L, -1);
        lua_pop(L, 1);
    }
    asked.push_back(out);
    return 0;
}

int lists_drop(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_LISTS_DROP);
    key(L, 1);
    out.val.lists_drop.source = name(L, 1);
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

int sounds_play(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_SOUNDS_PLAY);
    out.val.sounds_play.at = position(L, 2);
    out.val.sounds_play.sound = name(L, 1);
    asked.push_back(out);
    return 0;
}

int modes_set(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_MODES_SET);
    out.val.modes_set.player = player(L, 1);
    out.val.modes_set.mode = name(L, 2);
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

// A quantity, as the script wrote it: the server judges whether it can be taken.
double amount(lua_State* L, int index) {
    if (lua_type(L, index) != LUA_TNUMBER)
        luaL_error(L, "an amount is a number");
    return lua_tonumber(L, index);
}

int gauges_add(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GAUGES_ADD);
    out.val.gauges_add.amount = amount(L, 3);
    out.val.gauges_add.player = player(L, 1);
    out.val.gauges_add.gauge = name(L, 2);
    asked.push_back(out);
    return 0;
}

int gauges_set(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GAUGES_SET);
    out.val.gauges_set.value = amount(L, 3);
    out.val.gauges_set.player = player(L, 1);
    out.val.gauges_set.gauge = name(L, 2);
    asked.push_back(out);
    return 0;
}

int statuses_give(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_STATUSES_GIVE);
    bool timed = !lua_isnoneornil(L, 3);
    out.val.statuses_give.seconds.is_some = timed;
    if (timed)
        out.val.statuses_give.seconds.val = amount(L, 3);
    out.val.statuses_give.player = player(L, 1);
    out.val.statuses_give.status = name(L, 2);
    asked.push_back(out);
    return 0;
}

int statuses_take(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_STATUSES_TAKE);
    out.val.statuses_take.player = player(L, 1);
    out.val.statuses_take.status = name(L, 2);
    asked.push_back(out);
    return 0;
}

int containers_load(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_LOAD);
    out.val.containers_load.at = position(L, 1);
    asked.push_back(out);
    return 0;
}

int containers_give(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_GIVE);
    out.val.containers_give.at = position(L, 1);
    out.val.containers_give.count = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a count"));
    bool keeps = !lua_isnoneornil(L, 4);
    std::string kept = keeps ? pack(L, 4) : std::string();
    // Before the name and the data are copied for the command, which a bad label would leave.
    label(L, 5, out.val.containers_give.lines, out.val.containers_give.bar);
    out.val.containers_give.item = name(L, 2);
    out.val.containers_give.data.is_some = keeps;
    if (keeps)
        carry(out.val.containers_give.data.val, kept);
    asked.push_back(out);
    return 0;
}

int containers_take_slot(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_TAKE_SLOT);
    out.val.containers_take_slot.at = position(L, 1);
    out.val.containers_take_slot.slot = slot_number(L, 2);
    out.val.containers_take_slot.count = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a count"));
    asked.push_back(out);
    return 0;
}

int containers_set_data(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_SET_DATA);
    if (lua_gettop(L) < 3)
        luaL_error(L, "a value to keep, or nil to take it away");
    out.val.containers_set_data.at = position(L, 1);
    out.val.containers_set_data.slot = slot_number(L, 2);
    bool keeps = !lua_isnil(L, 3);
    std::string kept = keeps ? pack(L, 3) : std::string();
    out.val.containers_set_data.value.is_some = keeps;
    if (keeps)
        carry(out.val.containers_set_data.value.val, kept);
    asked.push_back(out);
    set_here[stack_of_cell(out.val.containers_set_data.at, out.val.containers_set_data.slot)] = kept;
    return 0;
}

int containers_improve(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_IMPROVE);
    bool asks = !lua_isnoneornil(L, 4);
    out.val.containers_improve.level.is_some = asks;
    if (asks)
        out.val.containers_improve.level.val = static_cast<uint32_t>(whole(L, 4, 0, 100, "a level"));
    out.val.containers_improve.at = position(L, 1);
    out.val.containers_improve.slot = slot_number(L, 2);
    out.val.containers_improve.name = name(L, 3);
    asked.push_back(out);
    return 0;
}

int containers_mend(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_MEND);
    out.val.containers_mend.at = position(L, 1);
    out.val.containers_mend.slot = slot_number(L, 2);
    out.val.containers_mend.uses = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a number of uses"));
    asked.push_back(out);
    return 0;
}

int containers_take(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_TAKE);
    out.val.containers_take.at = position(L, 1);
    out.val.containers_take.count = static_cast<uint32_t>(whole(L, 3, 1, 65535, "a count"));
    out.val.containers_take.item = name(L, 2);
    asked.push_back(out);
    return 0;
}

int containers_deposit(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_DEPOSIT);
    out.val.containers_deposit.player = player(L, 1);
    out.val.containers_deposit.at = position(L, 2);
    out.val.containers_deposit.count = static_cast<uint32_t>(whole(L, 4, 1, 65535, "a count"));
    out.val.containers_deposit.item = name(L, 3);
    asked.push_back(out);
    return 0;
}

int containers_withdraw(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_WITHDRAW);
    out.val.containers_withdraw.player = player(L, 1);
    out.val.containers_withdraw.at = position(L, 2);
    out.val.containers_withdraw.count = static_cast<uint32_t>(whole(L, 4, 1, 65535, "a count"));
    out.val.containers_withdraw.item = name(L, 3);
    asked.push_back(out);
    return 0;
}

uint32_t fluid_amount(lua_State* L, int index) {
    return static_cast<uint32_t>(whole(L, index, 1, UINT32_MAX, "an amount"));
}

int fluids_put(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_FLUIDS_PUT);
    out.val.fluids_put.at = position(L, 1);
    out.val.fluids_put.amount = fluid_amount(L, 3);
    out.val.fluids_put.fluid = name(L, 2);
    asked.push_back(out);
    return 0;
}

int fluids_take(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_FLUIDS_TAKE);
    out.val.fluids_take.at = position(L, 1);
    out.val.fluids_take.amount = fluid_amount(L, 3);
    out.val.fluids_take.fluid = name(L, 2);
    asked.push_back(out);
    return 0;
}

int fluids_move(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_FLUIDS_MOVE);
    out.val.fluids_move.at = position(L, 1);
    out.val.fluids_move.to = position(L, 2);
    out.val.fluids_move.amount = fluid_amount(L, 3);
    asked.push_back(out);
    return 0;
}

int time_set(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_TIME_SET);
    out.val.time_set.hour = amount(L, 1);
    out.val.time_set.realm.is_some = realm_number(L, 2, &out.val.time_set.realm.val);
    asked.push_back(out);
    return 0;
}

int time_set_rate(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_TIME_SET_RATE);
    out.val.time_set_rate.times = amount(L, 1);
    out.val.time_set_rate.realm.is_some = realm_number(L, 2, &out.val.time_set_rate.realm.val);
    asked.push_back(out);
    return 0;
}

int weather_set(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_WEATHER_SET);
    bool timed = !lua_isnoneornil(L, 2);
    out.val.weather_set.seconds.is_some = timed;
    if (timed)
        out.val.weather_set.seconds.val = amount(L, 2);
    out.val.weather_set.realm.is_some = realm_number(L, 3, &out.val.weather_set.realm.val);
    out.val.weather_set.weather = name(L, 1);
    asked.push_back(out);
    return 0;
}

int weather_free(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_WEATHER_FREE);
    out.val.weather_free.realm.is_some = realm_number(L, 1, &out.val.weather_free.realm.val);
    asked.push_back(out);
    return 0;
}

int harms_deal(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_HARMS_DEAL);
    out.val.harms_deal.amount = amount(L, 3);
    out.val.harms_deal.player = player(L, 1);
    out.val.harms_deal.harm = name(L, 2);
    asked.push_back(out);
    return 0;
}

// ---- Recipes --------------------------------------------------------------------------------

uint32_t times_of(lua_State* L, int index) {
    return static_cast<uint32_t>(whole(L, index, 1, 1024, "a number of times"));
}

int items_craft(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_ITEMS_CRAFT);
    out.val.items_craft.player = player(L, 1);
    out.val.items_craft.times = times_of(L, 3);
    out.val.items_craft.recipe = name(L, 2);
    asked.push_back(out);
    return 0;
}

int containers_craft(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CONTAINERS_CRAFT);
    out.val.containers_craft.at = position(L, 1);
    out.val.containers_craft.times = times_of(L, 3);
    out.val.containers_craft.recipe = name(L, 2);
    asked.push_back(out);
    return 0;
}

void push_word_field(lua_State* L, mod_string_t* word, const char* field) {
    push_name(L, word);
    lua_setfield(L, -2, field);
}

// A list of names as a frozen array, each given back.
void push_names(lua_State* L, mod_string_t* names, size_t len) {
    lua_createtable(L, static_cast<int>(len), 0);
    for (size_t i = 0; i < len; i++) {
        push_name(L, &names[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(names);
    lua_setreadonly(L, -1, true);
}

int recipes_get(lua_State* L) {
    reading(L);
    mod_string_t which = borrowed(L, 1);
    mossholm_script_api_recipes_recipe_t found{};
    if (!mossholm_script_api_recipes_get(&which, &found)) {
        lua_pushnil(L);
        return 1;
    }
    lua_createtable(L, 0, 5);
    push_word_field(L, &found.name, "name");
    push_names(L, found.at.ptr, found.at.len);
    lua_setfield(L, -2, "at");
    lua_createtable(L, static_cast<int>(found.takes.len), 0);
    for (size_t i = 0; i < found.takes.len; i++) {
        auto* taken = &found.takes.ptr[i];
        lua_createtable(L, 0, 7);
        push_names(L, taken->items.ptr, taken->items.len);
        lua_setfield(L, -2, "items");
        lua_pushnumber(L, taken->count);
        lua_setfield(L, -2, "count");
        lua_pushnumber(L, taken->wears);
        lua_setfield(L, -2, "wears");
        if (taken->leaves.is_some)
            push_word_field(L, &taken->leaves.val, "leaves");
        lua_pushboolean(L, taken->keeps_data);
        lua_setfield(L, -2, "keeps_data");
        if (taken->improves.is_some)
            push_word_field(L, &taken->improves.val, "improves");
        if (taken->level.is_some) {
            lua_pushnumber(L, taken->level.val);
            lua_setfield(L, -2, "level");
        }
        lua_setreadonly(L, -1, true);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.takes.ptr);
    lua_setreadonly(L, -1, true);
    lua_setfield(L, -2, "takes");
    lua_createtable(L, static_cast<int>(found.gives.len), 0);
    for (size_t i = 0; i < found.gives.len; i++) {
        auto* given = &found.gives.ptr[i];
        lua_createtable(L, 0, 3);
        push_word_field(L, &given->item, "item");
        lua_pushnumber(L, given->count);
        lua_setfield(L, -2, "count");
        lua_pushnumber(L, given->chance);
        lua_setfield(L, -2, "chance");
        lua_setreadonly(L, -1, true);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.gives.ptr);
    lua_setreadonly(L, -1, true);
    lua_setfield(L, -2, "gives");
    if (found.group.is_some)
        push_word_field(L, &found.group.val, "group");
    lua_setreadonly(L, -1, true);
    return 1;
}

// A page of names about one thing: the recipes that give it, take it or are made at it, what may improve it.
int recipes_list(lua_State* L, void (*fill)(mod_string_t*, mod_string_t*, mod_list_string_t*)) {
    reading(L);
    mod_string_t of = borrowed(L, 1);
    bool pages = !lua_isnoneornil(L, 2);
    mod_string_t after = pages ? borrowed(L, 2) : mod_string_t{};
    mod_list_string_t found{};
    fill(&of, pages ? &after : nullptr, &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_name(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

// A page of all the names of one kind.
int names_after(lua_State* L, void (*fill)(mod_string_t*, mod_list_string_t*)) {
    reading(L);
    bool pages = !lua_isnoneornil(L, 1);
    mod_string_t after = pages ? borrowed(L, 1) : mod_string_t{};
    mod_list_string_t found{};
    fill(pages ? &after : nullptr, &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_name(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int recipes_giving(lua_State* L) {
    return recipes_list(L, mossholm_script_api_recipes_giving);
}

int recipes_taking(lua_State* L) {
    return recipes_list(L, mossholm_script_api_recipes_taking);
}

int recipes_at(lua_State* L) {
    return recipes_list(L, mossholm_script_api_recipes_at);
}

// ---- Loot -----------------------------------------------------------------------------------

// The questions a table counts as beside its own: `TABLE_QUESTIONS` of the host's `script.rs`, less one.
constexpr uint32_t MORE_FOR_A_TABLE = 7;

int loot_all(lua_State* L) {
    return names_after(L, mossholm_script_api_loot_all);
}

int loot_in_group(lua_State* L) {
    return recipes_list(L, mossholm_script_api_loot_in_group);
}

void set_number(lua_State* L, double value, const char* field) {
    lua_pushnumber(L, value);
    lua_setfield(L, -2, field);
}

void set_flag(lua_State* L, bool value, const char* field) {
    lua_pushboolean(L, value);
    lua_setfield(L, -2, field);
}

// What an entry and a choice both say, in the table on top: of two types of the same fields.
template <typename Gives>
void push_gives(lua_State* L, Gives* gives) {
    if (gives->item.is_some)
        push_word_field(L, &gives->item.val, "item");
    if (gives->table.is_some)
        push_word_field(L, &gives->table.val, "table");
    set_flag(L, gives->itself, "itself");
    set_number(L, gives->least, "least");
    set_number(L, gives->most, "most");
    set_flag(L, gives->conditional, "conditional");
}

int loot_entries(lua_State* L) {
    reading(L);
    question(L, MORE_FOR_A_TABLE);
    mod_string_t table = borrowed(L, 1);
    bool pages = !lua_isnoneornil(L, 2);
    uint32_t after = 0;
    if (pages)
        after = static_cast<uint32_t>(whole(L, 2, 0, UINT32_MAX, "a number of entries"));
    mossholm_script_api_loot_list_loot_entry_t found{};
    if (!mossholm_script_api_loot_entries(&table, pages ? &after : nullptr, &found)) {
        lua_pushnil(L);
        return 1;
    }
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        auto* entry = &found.ptr[i];
        lua_createtable(L, 0, 11);
        if (entry->name.is_some)
            push_word_field(L, &entry->name.val, "name");
        push_gives(L, entry);
        set_number(L, entry->chance, "chance");
        set_flag(L, entry->improved, "improved");
        set_flag(L, entry->last, "last");
        lua_createtable(L, static_cast<int>(entry->choices.len), 0);
        for (size_t j = 0; j < entry->choices.len; j++) {
            auto* choice = &entry->choices.ptr[j];
            lua_createtable(L, 0, 7);
            push_gives(L, choice);
            set_number(L, choice->weight, "weight");
            lua_setreadonly(L, -1, true);
            lua_rawseti(L, -2, static_cast<int>(j) + 1);
        }
        std::free(entry->choices.ptr);
        lua_setreadonly(L, -1, true);
        lua_setfield(L, -2, "choices");
        lua_setreadonly(L, -1, true);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int loot_draw(lua_State* L) {
    reading(L);
    question(L, MORE_FOR_A_TABLE);
    mod_string_t table = borrowed(L, 1);
    bool placed = !lua_isnoneornil(L, 2);
    mossholm_script_api_loot_pos_t at{};
    if (placed)
        at = position(L, 2);
    bool held = !lua_isnoneornil(L, 3);
    mod_string_t tool = held ? borrowed(L, 3) : mod_string_t{};
    mossholm_script_api_loot_list_loot_drawn_t found{};
    if (!mossholm_script_api_loot_draw(&table, placed ? &at : nullptr, held ? &tool : nullptr,
                                       &found)) {
        lua_pushnil(L);
        return 1;
    }
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        lua_createtable(L, 0, 2);
        push_word_field(L, &found.ptr[i].item, "item");
        set_number(L, found.ptr[i].count, "count");
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

// ---- Improvements ---------------------------------------------------------------------------

int improvements_all(lua_State* L) {
    return names_after(L, mossholm_script_api_improvements_all);
}

int improvements_fitting(lua_State* L) {
    return recipes_list(L, mossholm_script_api_improvements_fitting);
}

int improvements_levels(lua_State* L) {
    reading(L);
    mod_string_t name = borrowed(L, 1);
    uint32_t levels = 0;
    if (mossholm_script_api_improvements_levels(&name, &levels))
        lua_pushnumber(L, levels);
    else
        lua_pushnil(L);
    return 1;
}

int improvements_excludes(lua_State* L) {
    reading(L);
    mod_string_t name = borrowed(L, 1);
    mod_string_t other = borrowed(L, 2);
    lua_pushboolean(L, mossholm_script_api_improvements_excludes(&name, &other));
    return 1;
}

// ---- Creatures ------------------------------------------------------------------------------

uint32_t creature_id(lua_State* L, int index) {
    return static_cast<uint32_t>(whole(L, index, 0, UINT32_MAX, "a creature's id"));
}

// `{ id, kind, at }`, its kind given back.
void push_creature(lua_State* L, mossholm_script_api_types_creature_t* creature) {
    lua_createtable(L, 0, 3);
    lua_pushnumber(L, creature->id);
    lua_setfield(L, -2, "id");
    push_position(L, creature->at);
    lua_setfield(L, -2, "at");
    push_word_field(L, &creature->kind, "kind");
    lua_setreadonly(L, -1, true);
}

int creatures_get(lua_State* L) {
    reading(L);
    mossholm_script_api_creatures_creature_t found{};
    if (mossholm_script_api_creatures_get(creature_id(L, 1), &found))
        push_creature(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

int creatures_around(lua_State* L) {
    reading(L);
    mossholm_script_api_creatures_pos_t at = position(L, 1);
    uint32_t within = static_cast<uint32_t>(whole(L, 2, 0, UINT32_MAX, "a distance"));
    bool only = !lua_isnoneornil(L, 3);
    mod_string_t kind = only ? borrowed(L, 3) : mod_string_t{};
    bool pages = !lua_isnoneornil(L, 4);
    uint32_t after = pages ? creature_id(L, 4) : 0;
    mossholm_script_api_creatures_list_creature_t found{};
    mossholm_script_api_creatures_around(&at, within, only ? &kind : nullptr,
                                         pages ? &after : nullptr, &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_creature(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int creatures_gauge(lua_State* L) {
    reading(L);
    uint32_t id = creature_id(L, 1);
    mod_string_t gauge = borrowed(L, 2);
    double has = 0;
    if (mossholm_script_api_creatures_gauge(id, &gauge, &has))
        lua_pushnumber(L, has);
    else
        lua_pushnil(L);
    return 1;
}

// Where a creature is filed in `set_here`: no stack's name begins so.
std::string creature_name(uint32_t id) {
    return "k" + std::to_string(id);
}

int creatures_data(lua_State* L) {
    reading(L);
    uint32_t id = creature_id(L, 1);
    auto set = set_here.find(creature_name(id));
    if (set != set_here.end())
        return push_kept(L, set->second);
    mossholm_script_api_creatures_stored_value_t found{};
    if (!mossholm_script_api_creatures_data(id, &found))
        return push_kept(L, std::string());
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_creatures_stored_value_free(&found);
    return push_kept(L, kept);
}

int creatures_set_data(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_SET_DATA);
    if (lua_gettop(L) < 2)
        luaL_error(L, "a value to keep, or nil to take it away");
    out.val.creatures_set_data.id = creature_id(L, 1);
    bool keeps = !lua_isnil(L, 2);
    std::string kept = keeps ? pack(L, 2) : std::string();
    out.val.creatures_set_data.value.is_some = keeps;
    if (keeps)
        carry(out.val.creatures_set_data.value.val, kept);
    asked.push_back(out);
    set_here[creature_name(out.val.creatures_set_data.id)] = kept;
    return 0;
}

int creatures_trust(lua_State* L) {
    reading(L);
    uint32_t id = creature_id(L, 1);
    double held = 0;
    if (mossholm_script_api_creatures_trust(id, player(L, 2), &held))
        lua_pushnumber(L, held);
    else
        lua_pushnil(L);
    return 1;
}

int creatures_set_trust(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_SET_TRUST);
    out.val.creatures_set_trust.id = creature_id(L, 1);
    out.val.creatures_set_trust.value = amount(L, 3);
    out.val.creatures_set_trust.player = player(L, 2);
    asked.push_back(out);
    return 0;
}

int creatures_has_status(lua_State* L) {
    reading(L);
    uint32_t id = creature_id(L, 1);
    mod_string_t status = borrowed(L, 2);
    lua_pushboolean(L, mossholm_script_api_creatures_has_status(id, &status));
    return 1;
}

int creatures_status_left(lua_State* L) {
    reading(L);
    uint32_t id = creature_id(L, 1);
    mod_string_t status = borrowed(L, 2);
    double left = 0;
    if (mossholm_script_api_creatures_status_left(id, &status, &left))
        lua_pushnumber(L, left);
    else
        lua_pushnil(L);
    return 1;
}

int creatures_kind_is(lua_State* L) {
    reading(L);
    mod_string_t kind = borrowed(L, 1);
    mod_string_t tag = borrowed(L, 2);
    lua_pushboolean(L, mossholm_script_api_creatures_kind_is(&kind, &tag));
    return 1;
}

int creatures_deed(lua_State* L) {
    reading(L);
    mod_string_t deed = {};
    if (mossholm_script_api_creatures_deed(creature_id(L, 1), &deed))
        push_name(L, &deed);
    else
        lua_pushnil(L);
    return 1;
}

int creatures_give_status(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_GIVE_STATUS);
    bool timed = !lua_isnoneornil(L, 3);
    out.val.creatures_give_status.seconds.is_some = timed;
    if (timed)
        out.val.creatures_give_status.seconds.val = amount(L, 3);
    out.val.creatures_give_status.id = creature_id(L, 1);
    out.val.creatures_give_status.status = name(L, 2);
    asked.push_back(out);
    return 0;
}

int creatures_take_status(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_TAKE_STATUS);
    out.val.creatures_take_status.id = creature_id(L, 1);
    out.val.creatures_take_status.status = name(L, 2);
    asked.push_back(out);
    return 0;
}

int creatures_request_deed(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_REQUEST_DEED);
    out.val.creatures_request_deed.id = creature_id(L, 1);
    auto& asked_of = out.val.creatures_request_deed;
    asked_of.player.is_some = false;
    asked_of.creature.is_some = false;
    asked_of.at.is_some = false;
    // What it is about: a player's number, or a table that names one thing.
    if (lua_type(L, 3) == LUA_TNUMBER) {
        asked_of.player.is_some = true;
        asked_of.player.val = player(L, 3);
    } else if (lua_type(L, 3) == LUA_TTABLE) {
        int named = 0;
        lua_rawgetfield(L, 3, "player");
        if (!lua_isnil(L, -1)) {
            named++;
            asked_of.player.is_some = true;
            asked_of.player.val = player(L, -1);
        }
        lua_rawgetfield(L, 3, "creature");
        if (!lua_isnil(L, -1)) {
            named++;
            asked_of.creature.is_some = true;
            asked_of.creature.val = creature_id(L, -1);
        }
        lua_rawgetfield(L, 3, "at");
        if (!lua_isnil(L, -1)) {
            named++;
            asked_of.at.is_some = true;
            asked_of.at.val = position(L, -1);
        }
        lua_pop(L, 3);
        if (named != 1)
            luaL_error(L, "a deed is about one of player, creature, at");
    } else if (!lua_isnoneornil(L, 3)) {
        luaL_error(L, "what a deed is about is a player or a table");
    }
    asked_of.deed = name(L, 2);
    asked.push_back(out);
    return 0;
}

int creatures_add_use(lua_State* L) {
    if (!loading)
        luaL_error(L, "uses on creatures are added as the script loads");
    bool only = !lua_isnoneornil(L, 1);
    mod_string_t kind = only ? borrowed(L, 1) : mod_string_t{};
    bool held = !lua_isnoneornil(L, 2);
    mod_string_t item = held ? borrowed(L, 2) : mod_string_t{};
    lua_pushboolean(
        L, mossholm_script_api_creatures_add_use(only ? &kind : nullptr, held ? &item : nullptr));
    return 1;
}

int creatures_spawn(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_SPAWN);
    out.val.creatures_spawn.at = position(L, 2);
    bool tagged = !lua_isnoneornil(L, 3);
    out.val.creatures_spawn.kind = name(L, 1);
    out.val.creatures_spawn.tag.is_some = tagged;
    if (tagged)
        out.val.creatures_spawn.tag.val = name(L, 3);
    asked.push_back(out);
    return 0;
}

int projectiles_launch(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_PROJECTILES_LAUNCH);
    auto& asked_of = out.val.projectiles_launch;
    asked_of.yaw = amount(L, 2);
    asked_of.pitch = amount(L, 3);
    asked_of.speed = amount(L, 4);
    asked_of.at.is_some = !lua_isnoneornil(L, 5);
    if (asked_of.at.is_some)
        asked_of.at.val = position(L, 5);
    asked_of.by.is_some = !lua_isnoneornil(L, 6);
    if (asked_of.by.is_some)
        asked_of.by.val = player(L, 6);
    asked_of.item.is_some = !lua_isnoneornil(L, 7);
    // The names last: an error of the others would leave them behind.
    asked_of.projectile = name(L, 1);
    if (asked_of.item.is_some)
        asked_of.item.val = name(L, 7);
    asked.push_back(out);
    return 0;
}

int creatures_remove(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_REMOVE);
    out.val.creatures_remove.id = creature_id(L, 1);
    asked.push_back(out);
    return 0;
}

int creatures_harm(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_HARM);
    out.val.creatures_harm.id = creature_id(L, 1);
    out.val.creatures_harm.amount = amount(L, 3);
    bool blamed = !lua_isnoneornil(L, 4);
    out.val.creatures_harm.by.is_some = blamed;
    if (blamed)
        out.val.creatures_harm.by.val = player(L, 4);
    out.val.creatures_harm.harm = name(L, 2);
    asked.push_back(out);
    return 0;
}

int creatures_add(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_CREATURES_ADD);
    out.val.creatures_add.id = creature_id(L, 1);
    out.val.creatures_add.amount = amount(L, 3);
    out.val.creatures_add.gauge = name(L, 2);
    asked.push_back(out);
    return 0;
}

// ---- What lies on the ground ----------------------------------------------------------------

uint32_t stack_id(lua_State* L, int index) {
    return static_cast<uint32_t>(whole(L, index, 0, UINT32_MAX, "a stack's id"));
}

uint32_t how_many(lua_State* L, int index) {
    return static_cast<uint32_t>(whole(L, index, 1, 65535, "a count"));
}

// `{ id, at, item, count, wear, gathered }`, its name given back.
void push_ground(lua_State* L, mossholm_script_api_types_ground_stack_t* stack) {
    lua_createtable(L, 0, 6);
    lua_pushnumber(L, stack->id);
    lua_setfield(L, -2, "id");
    push_position(L, stack->at);
    lua_setfield(L, -2, "at");
    push_word_field(L, &stack->item, "item");
    lua_pushnumber(L, stack->count);
    lua_setfield(L, -2, "count");
    lua_pushnumber(L, stack->wear);
    lua_setfield(L, -2, "wear");
    lua_pushboolean(L, stack->gathered);
    lua_setfield(L, -2, "gathered");
    lua_setreadonly(L, -1, true);
}

int ground_stack(lua_State* L) {
    reading(L);
    mossholm_script_api_ground_ground_stack_t found{};
    if (mossholm_script_api_ground_stack(stack_id(L, 1), &found))
        push_ground(L, &found);
    else
        lua_pushnil(L);
    return 1;
}

int ground_stacks(lua_State* L) {
    reading(L);
    mossholm_script_api_ground_pos_t from = position(L, 1);
    mossholm_script_api_ground_pos_t to = position(L, 2);
    bool pages = !lua_isnoneornil(L, 3);
    uint32_t after = pages ? stack_id(L, 3) : 0;
    mossholm_script_api_ground_list_ground_stack_t found{};
    mossholm_script_api_ground_stacks(&from, &to, pages ? &after : nullptr, &found);
    lua_createtable(L, static_cast<int>(found.len), 0);
    for (size_t i = 0; i < found.len; i++) {
        push_ground(L, &found.ptr[i]);
        lua_rawseti(L, -2, static_cast<int>(i) + 1);
    }
    std::free(found.ptr);
    return 1;
}

int ground_data(lua_State* L) {
    reading(L);
    mossholm_script_api_ground_stored_value_t found{};
    if (!mossholm_script_api_ground_data(stack_id(L, 1), &found))
        return push_kept(L, std::string());
    std::string kept(reinterpret_cast<const char*>(found.ptr), found.len);
    mossholm_script_api_ground_stored_value_free(&found);
    return push_kept(L, kept);
}

int ground_drop(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GROUND_DROP);
    out.val.ground_drop.at = position(L, 1);
    out.val.ground_drop.count = how_many(L, 3);
    bool keeps = !lua_isnoneornil(L, 4);
    std::string kept = keeps ? pack(L, 4) : std::string();
    // Before the name and the data are copied for the command, which a bad label would leave.
    label(L, 5, out.val.ground_drop.lines, out.val.ground_drop.bar);
    out.val.ground_drop.item = name(L, 2);
    out.val.ground_drop.data.is_some = keeps;
    if (keeps)
        carry(out.val.ground_drop.data.val, kept);
    asked.push_back(out);
    return 0;
}

int ground_take(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GROUND_TAKE);
    out.val.ground_take.id = stack_id(L, 1);
    out.val.ground_take.count = how_many(L, 2);
    asked.push_back(out);
    return 0;
}

int ground_store(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GROUND_STORE);
    out.val.ground_store.id = stack_id(L, 1);
    out.val.ground_store.at = position(L, 2);
    out.val.ground_store.count = how_many(L, 3);
    asked.push_back(out);
    return 0;
}

int ground_give(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GROUND_GIVE);
    out.val.ground_give.id = stack_id(L, 1);
    out.val.ground_give.player = player(L, 2);
    out.val.ground_give.count = how_many(L, 3);
    asked.push_back(out);
    return 0;
}

int ground_set_gathered(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GROUND_SET_GATHERED);
    out.val.ground_set_gathered.id = stack_id(L, 1);
    luaL_checktype(L, 2, LUA_TBOOLEAN);
    out.val.ground_set_gathered.gathered = lua_toboolean(L, 2);
    asked.push_back(out);
    return 0;
}

int ground_eject_container(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GROUND_EJECT_CONTAINER);
    out.val.ground_eject_container.at = position(L, 1);
    out.val.ground_eject_container.slot = slot_number(L, 2);
    out.val.ground_eject_container.count = how_many(L, 3);
    out.val.ground_eject_container.to = position(L, 4);
    asked.push_back(out);
    return 0;
}

int ground_eject_player(lua_State* L) {
    mod_command_t out = command(L, MOSSHOLM_SCRIPT_API_TYPES_COMMAND_GROUND_EJECT_PLAYER);
    out.val.ground_eject_player.player = player(L, 1);
    out.val.ground_eject_player.slot = slot_number(L, 2);
    out.val.ground_eject_player.count = how_many(L, 3);
    out.val.ground_eject_player.to = position(L, 4);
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
         {{"on_breaking", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_BREAKING},
          {"on_placing", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_PLACING},
          {"on_using", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_USING},
          {"on_broken", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_BROKEN},
          {"on_placed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_PLACED},
          {"on_used", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_USED},
          {"on_changed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_CHANGED},
          {"on_neighbor_changed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_NEIGHBOR_CHANGED},
          {"on_signalled", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_SIGNALLED},
          {"on_matched", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_MATCHED},
          {"on_item_rested", MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_ITEM_RESTED}},
         {{"get", blocks_get},
          {"get_box", blocks_get_box},
          {"set", blocks_set},
          {"refuse", blocks_refuse},
          {"params", blocks_params},
          {"origin", blocks_origin},
          {"structure", blocks_structure},
          {"revision", blocks_revision},
          {"properties", blocks_properties},
          {"data", blocks_data},
          {"set_data", blocks_set_data},
          {"set_label", blocks_set_label}}},
        {"players",
         {{"on_going", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_GOING},
          {"on_joined", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_JOINED},
          {"on_left", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_LEFT},
          {"on_realm_changed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_REALM_CHANGED},
          {"on_realm_refused", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_REALM_REFUSED}},
         {{"position", players_position},
          {"all", players_all},
          {"held", players_held},
          {"yaw", players_yaw},
          {"pitch", players_pitch},
          {"slot", players_slot},
          {"teleport", players_teleport},
          {"send", players_send},
          {"refuse", players_refuse},
          {"tell", players_tell}}},
        {"items",
         {{"on_used", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_USED},
          {"on_consumed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_CONSUMED},
          {"on_crafted", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_CRAFTED},
          {"on_crafting", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_CRAFTING},
          {"on_block_gives", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_BLOCK_GIVES},
          {"on_creature_gives", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_CREATURE_GIVES},
          {"on_wearing", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_WEARING},
          {"on_taking_off", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_TAKING_OFF},
          {"on_worn", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_WORN},
          {"on_taken_off", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_TAKEN_OFF},
          {"on_drawing", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_DRAWING},
          {"on_releasing", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_RELEASING},
          {"on_released", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_RELEASED},
          {"on_improved", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_IMPROVED},
          {"on_mended", MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_MENDED}},
         {{"count", items_count},
          {"all", items_all},
          {"slot", items_slot},
          {"data", items_data},
          {"give", items_give},
          {"take", items_take},
          {"take_slot", items_take_slot},
          {"set_data", items_set_data},
          {"improvements", items_improvements},
          {"kind", items_kind},
          {"goes_on", items_goes_on},
          {"shoots", items_shoots},
          {"improve", items_improve},
          {"mend", items_mend},
          {"craft", items_craft},
          {"set_label", items_set_label},
          {"worn", items_worn},
          {"inside", items_inside},
          {"put_inside", items_put_inside},
          {"take_inside", items_take_inside},
          {"refuse", items_refuse},
          {"give_more", items_give_more},
          {"give_less", items_give_less}}},
        {"containers",
         {{"on_loaded", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_LOADED},
          {"on_putting", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_PUTTING},
          {"on_taking", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_TAKING},
          {"on_put", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_PUT},
          {"on_taken", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_TAKEN}},
         {{"count", containers_count},
          {"space", containers_space},
          {"items", containers_items},
          {"slot", containers_slot},
          {"data", containers_data},
          {"load", containers_load},
          {"give", containers_give},
          {"take", containers_take},
          {"take_slot", containers_take_slot},
          {"set_data", containers_set_data},
          {"improvements", containers_improvements},
          {"improve", containers_improve},
          {"mend", containers_mend},
          {"craft", containers_craft},
          {"set_label", containers_set_label},
          {"inside", containers_inside},
          {"put_inside", containers_put_inside},
          {"take_inside", containers_take_inside},
          {"deposit", containers_deposit},
          {"withdraw", containers_withdraw},
          {"refuse", containers_refuse}}},
        {"fluids",
         {},
         {{"held", fluids_held},
          {"amount", fluids_amount},
          {"capacity", fluids_capacity},
          {"space", fluids_space},
          {"put", fluids_put},
          {"take", fluids_take},
          {"move", fluids_move}}},
        {"recipes",
         {},
         {{"get", recipes_get},
          {"giving", recipes_giving},
          {"taking", recipes_taking},
          {"at", recipes_at}}},
        {"loot",
         {},
         {{"all", loot_all},
          {"in_group", loot_in_group},
          {"entries", loot_entries},
          {"draw", loot_draw}}},
        {"improvements",
         {},
         {{"all", improvements_all},
          {"fitting", improvements_fitting},
          {"levels", improvements_levels},
          {"excludes", improvements_excludes}}},
        {"ground",
         {{"on_picking_up", MOSSHOLM_SCRIPT_API_TYPES_HOOK_GROUND_PICKING_UP},
          {"on_throwing", MOSSHOLM_SCRIPT_API_TYPES_HOOK_GROUND_THROWING},
          {"on_picked_up", MOSSHOLM_SCRIPT_API_TYPES_HOOK_GROUND_PICKED_UP},
          {"on_thrown", MOSSHOLM_SCRIPT_API_TYPES_HOOK_GROUND_THROWN}},
         {{"stack", ground_stack},
          {"stacks", ground_stacks},
          {"data", ground_data},
          {"refuse", ground_refuse},
          {"drop", ground_drop},
          {"take", ground_take},
          {"store", ground_store},
          {"give", ground_give},
          {"set_gathered", ground_set_gathered},
          {"eject_container", ground_eject_container},
          {"eject_player", ground_eject_player}}},
        {"storage",
         {{"on_upgrade", MOSSHOLM_SCRIPT_API_TYPES_HOOK_STORAGE_UPGRADE}},
         {{"get", storage_get}, {"set", storage_set}, {"keys", storage_keys}}},
        {"networks",
         {{"on_changed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_NETWORKS_CHANGED}},
         {{"at", networks_at}, {"count", networks_count}, {"members", networks_members}}},
        {"mods",
         {{"on_message", MOSSHOLM_SCRIPT_API_TYPES_HOOK_MODS_MESSAGE}},
         {{"has", mods_has}, {"read", mods_read}, {"send", mods_send}}},
        {"transactions",
         {{"on_ended", MOSSHOLM_SCRIPT_API_TYPES_HOOK_TRANSACTIONS_ENDED}},
         {{"open", transactions_open}}},
        {"particles", {}, {{"emit", particles_emit}}},
        {"sounds", {}, {{"play", sounds_play}}},
        {"time",
         {{"on_part", MOSSHOLM_SCRIPT_API_TYPES_HOOK_TIME_PART}},
         {{"now", time_now},
          {"hour", time_hour},
          {"day", time_day},
          {"set", time_set},
          {"set_rate", time_set_rate}}},
        {"weather",
         {{"on_changed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_WEATHER_CHANGED}},
         {{"current", weather_current},
          {"left", weather_left},
          {"set", weather_set},
          {"free", weather_free}}},
        {"timers",
         {{"on_fired", MOSSHOLM_SCRIPT_API_TYPES_HOOK_TIMERS_FIRED}},
         {{"start", timers_start}, {"stop", timers_stop}, {"left", timers_left}}},
        {"areas", {}, {{"protect", areas_protect}, {"release", areas_release}}},
        {"screens",
         {{"on_pressed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_SCREENS_PRESSED},
          {"on_closed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_SCREENS_CLOSED},
          {"on_entered", MOSSHOLM_SCRIPT_API_TYPES_HOOK_SCREENS_ENTERED}},
         {{"shown", screens_shown},
          {"input", screens_input},
          {"open", screens_open},
          {"close", screens_close},
          {"set_number", screens_set_number},
          {"set_flag", screens_set_flag},
          {"set_text", screens_set_text},
          {"set_item", screens_set_item},
          {"set_input", screens_set_input},
          {"refuse_option", screens_refuse_option},
          {"allow_option", screens_allow_option},
          {"show_list", screens_show_list}}},
        {"displays",
         {},
         {{"show", displays_show},
          {"hide", displays_hide},
          {"set_number", displays_set_number},
          {"set_flag", displays_set_flag},
          {"set_text", displays_set_text}}},
        {"lists",
         {},
         {{"create", lists_create},
          {"allow", lists_allow},
          {"forbid", lists_forbid},
          {"set", lists_set},
          {"remove", lists_remove},
          {"drop", lists_drop}}},
        {"gauges",
         {{"on_reached", MOSSHOLM_SCRIPT_API_TYPES_HOOK_GAUGES_REACHED}},
         {{"get", gauges_get},
          {"max", gauges_max},
          {"add", gauges_add},
          {"set", gauges_set}}},
        {"statuses",
         {{"on_started", MOSSHOLM_SCRIPT_API_TYPES_HOOK_STATUSES_STARTED},
          {"on_ended", MOSSHOLM_SCRIPT_API_TYPES_HOOK_STATUSES_ENDED}},
         {{"has", statuses_has},
          {"left", statuses_left},
          {"give", statuses_give},
          {"take", statuses_take}}},
        {"harms",
         {{"on_dealt", MOSSHOLM_SCRIPT_API_TYPES_HOOK_HARMS_DEALT},
          {"on_died", MOSSHOLM_SCRIPT_API_TYPES_HOOK_HARMS_DIED},
          {"on_respawned", MOSSHOLM_SCRIPT_API_TYPES_HOOK_HARMS_RESPAWNED}},
         {{"deal", harms_deal}}},
        {"commands",
         {{"on_typed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_COMMANDS_TYPED}},
         {{"add", commands_add}}},
        {"server", {{"on_refused", MOSSHOLM_SCRIPT_API_TYPES_HOOK_SERVER_REFUSED}}, {}},
        {"realms",
         {{"on_opened", MOSSHOLM_SCRIPT_API_TYPES_HOOK_REALMS_OPENED},
          {"on_refused", MOSSHOLM_SCRIPT_API_TYPES_HOOK_REALMS_REFUSED},
          {"on_emptied", MOSSHOLM_SCRIPT_API_TYPES_HOOK_REALMS_EMPTIED},
          {"on_ended", MOSSHOLM_SCRIPT_API_TYPES_HOOK_REALMS_ENDED}},
         {{"all", realms_all},
          {"numbers", realms_numbers},
          {"name", realms_name},
          {"is_open", realms_is_open},
          {"players", realms_players},
          {"key", realms_key},
          {"find", realms_find},
          {"open", realms_open},
          {"close", realms_close}}},
        {"held",
         {{"on_added", MOSSHOLM_SCRIPT_API_TYPES_HOOK_HELD_ADDED},
          {"on_taken", MOSSHOLM_SCRIPT_API_TYPES_HOOK_HELD_TAKEN},
          {"on_expired", MOSSHOLM_SCRIPT_API_TYPES_HOOK_HELD_EXPIRED}},
         {{"list", held_list}, {"give", held_give}}},
        {"modes",
         {{"on_changed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_MODES_CHANGED}},
         {{"of", modes_of}, {"rule", modes_rule}, {"all", modes_all}, {"set", modes_set}}},
        {"creatures",
         {{"on_using", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_USING},
          {"on_harming", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_HARMING},
          {"on_used", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_USED},
          {"on_died", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_DIED},
          {"on_made", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_MADE},
          {"on_harmed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_HARMED},
          {"on_deed", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_DEED},
          {"on_came", MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_CAME}},
         {{"get", creatures_get},
          {"around", creatures_around},
          {"gauge", creatures_gauge},
          {"data", creatures_data},
          {"add_use", creatures_add_use},
          {"spawn", creatures_spawn},
          {"remove", creatures_remove},
          {"harm", creatures_harm},
          {"add", creatures_add},
          {"set_data", creatures_set_data},
          {"refuse", creatures_refuse},
          {"trust", creatures_trust},
          {"kind_is", creatures_kind_is},
          {"deed", creatures_deed},
          {"set_trust", creatures_set_trust},
          {"request_deed", creatures_request_deed},
          {"has_status", creatures_has_status},
          {"status_left", creatures_status_left},
          {"give_status", creatures_give_status},
          {"take_status", creatures_take_status}}},
        {"emotes",
         {{"on_asked", MOSSHOLM_SCRIPT_API_TYPES_HOOK_EMOTES_ASKED}},
         {{"play", emotes_play}, {"offer", emotes_offer}}},
        {"projectiles",
         {{"on_striking", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PROJECTILES_STRIKING},
          {"on_met", MOSSHOLM_SCRIPT_API_TYPES_HOOK_PROJECTILES_MET}},
         {{"refuse", projectiles_refuse}, {"launch", projectiles_launch}}},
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
    set_here.clear();
    lines = 0;
    questions_known = false;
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
    lua_createtable(script, 0, 4);
    lua_pushnumber(script, static_cast<double>(who));
    lua_setfield(script, -2, "player");
}

// A field of the event being made that holds words.
void word(const char* field, const mod_string_t& value) {
    lua_pushlstring(script, reinterpret_cast<const char*>(value.ptr), value.len);
    lua_setfield(script, -2, field);
}

void cell(const mossholm_script_api_types_pos_t& at, const mod_string_t& block) {
    push_position(script, at);
    lua_setfield(script, -2, "at");
    lua_pushlstring(script, reinterpret_cast<const char*>(block.ptr), block.len);
    lua_setfield(script, -2, "block");
}

// What every event about a block says of it beside `at` and `block`.
template <typename Told> void block_told(const Told& e) {
    push_position(script, e.origin);
    lua_setfield(script, -2, "origin");
    lua_pushnumber(script, e.part);
    lua_setfield(script, -2, "part");
    word("was", e.was);
    lua_pushnumber(script, e.revision);
    lua_setfield(script, -2, "revision");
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

extern "C" bool exports_mod_blocks_breaking(mod_blocks_breaking_event_t* e,
                                            mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    mossholm_script_api_types_blocks_breaking_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_BREAKING, ret, err);
}

extern "C" bool exports_mod_blocks_placing(mod_blocks_placing_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    mossholm_script_api_types_blocks_placing_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_PLACING, ret, err);
}

extern "C" bool exports_mod_blocks_using(mod_blocks_using_event_t* e, mod_list_command_t* ret,
                                         mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    mossholm_script_api_types_blocks_using_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_USING, ret, err);
}

extern "C" bool exports_mod_blocks_broken(mod_blocks_broken_event_t* e, mod_list_command_t* ret,
                                          mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    block_told(*e);
    mossholm_script_api_types_blocks_broken_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_BROKEN, ret, err);
}

extern "C" bool exports_mod_blocks_placed(mod_blocks_placed_event_t* e, mod_list_command_t* ret,
                                          mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    block_told(*e);
    mossholm_script_api_types_blocks_placed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_PLACED, ret, err);
}

extern "C" bool exports_mod_blocks_used(mod_blocks_used_event_t* e, mod_list_command_t* ret,
                                        mod_string_t* err) {
    event(e->player);
    cell(e->at, e->block);
    block_told(*e);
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

extern "C" bool exports_mod_players_realm_changed(mod_players_realm_changed_event_t* e,
                                                  mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    if (e->from.is_some) {
        lua_pushnumber(script, static_cast<double>(e->from.val));
        lua_setfield(script, -2, "from");
    }
    if (e->to.is_some) {
        lua_pushnumber(script, static_cast<double>(e->to.val));
        lua_setfield(script, -2, "to");
    }
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_REALM_CHANGED, ret, err);
}

extern "C" bool exports_mod_players_realm_refused(mod_players_realm_refused_event_t* e,
                                                  mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    word("to", e->to);
    if (e->key.is_some)
        word("key", e->key.val);
    word("why", e->why);
    mossholm_script_api_types_players_realm_refused_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_REALM_REFUSED, ret, err);
}

extern "C" bool exports_mod_players_going(mod_players_going_event_t* e, mod_list_command_t* ret,
                                          mod_string_t* err) {
    event(e->player);
    word("to", e->to);
    if (e->key.is_some)
        word("key", e->key.val);
    mossholm_script_api_types_players_going_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_PLAYERS_GOING, ret, err);
}

// Begins the event of a realm, of which every one says its file and its key.
template <typename Told> void realm_told(const Told& e) {
    lua_createtable(script, 0, 4);
    word("realm", e.realm);
    if (e.key.is_some)
        word("key", e.key.val);
}

void realm_numbered(uint32_t number) {
    lua_pushnumber(script, static_cast<double>(number));
    lua_setfield(script, -2, "number");
}

extern "C" bool exports_mod_realms_opened(mod_realms_opened_event_t* e, mod_list_command_t* ret,
                                          mod_string_t* err) {
    realm_told(*e);
    realm_numbered(e->number);
    lua_pushboolean(script, e->made);
    lua_setfield(script, -2, "made");
    mossholm_script_api_types_realms_opened_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_REALMS_OPENED, ret, err);
}

extern "C" bool exports_mod_realms_refused(mod_realms_refused_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    realm_told(*e);
    word("why", e->why);
    mossholm_script_api_types_realms_refused_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_REALMS_REFUSED, ret, err);
}

extern "C" bool exports_mod_realms_emptied(mod_realms_emptied_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    realm_told(*e);
    realm_numbered(e->number);
    mossholm_script_api_types_realms_emptied_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_REALMS_EMPTIED, ret, err);
}

extern "C" bool exports_mod_realms_ended(mod_realms_ended_event_t* e, mod_list_command_t* ret,
                                         mod_string_t* err) {
    realm_told(*e);
    realm_numbered(e->number);
    mossholm_script_api_types_realms_ended_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_REALMS_ENDED, ret, err);
}

extern "C" bool exports_mod_held_added(mod_held_added_event_t* e, mod_list_command_t* ret,
                                       mod_string_t* err) {
    event(e->player);
    word("realm", e->realm);
    mossholm_script_api_types_held_added_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_HELD_ADDED, ret, err);
}

extern "C" bool exports_mod_held_taken(mod_held_taken_event_t* e, mod_list_command_t* ret,
                                       mod_string_t* err) {
    event(e->player);
    word("realm", e->realm);
    word("item", e->item);
    lua_pushnumber(script, static_cast<double>(e->count));
    lua_setfield(script, -2, "count");
    mossholm_script_api_types_held_taken_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_HELD_TAKEN, ret, err);
}

extern "C" bool exports_mod_held_expired(mod_held_expired_event_t* e, mod_list_command_t* ret,
                                         mod_string_t* err) {
    event(e->player);
    word("realm", e->realm);
    word("item", e->item);
    lua_pushnumber(script, static_cast<double>(e->count));
    lua_setfield(script, -2, "count");
    mossholm_script_api_types_held_expired_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_HELD_EXPIRED, ret, err);
}

extern "C" bool exports_mod_screens_pressed(mod_screens_pressed_event_t* e, mod_list_command_t* ret,
                                            mod_string_t* err) {
    event(e->player);
    word("screen", e->screen);
    word("action", e->action);
    if (e->inputs.is_some) {
        std::string kept(reinterpret_cast<const char*>(e->inputs.val.ptr), e->inputs.val.len);
        if (unpack(script, kept))
            lua_setfield(script, -2, "inputs");
    }
    mossholm_script_api_types_screens_pressed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_SCREENS_PRESSED, ret, err);
}

extern "C" bool exports_mod_screens_closed(mod_screens_closed_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    event(e->player);
    word("screen", e->screen);
    mossholm_script_api_types_screens_closed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_SCREENS_CLOSED, ret, err);
}

extern "C" bool exports_mod_screens_entered(mod_screens_entered_event_t* e, mod_list_command_t* ret,
                                            mod_string_t* err) {
    event(e->player);
    word("screen", e->screen);
    word("name", e->name);
    if (e->value.is_some) {
        std::string kept(reinterpret_cast<const char*>(e->value.val.ptr), e->value.val.len);
        if (unpack(script, kept))
            lua_setfield(script, -2, "value");
    }
    mossholm_script_api_types_screens_entered_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_SCREENS_ENTERED, ret, err);
}

extern "C" bool exports_mod_commands_typed(mod_commands_typed_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    event(e->player);
    word("name", e->name);
    word("args", e->args);
    lua_pushboolean(script, e->admin);
    lua_setfield(script, -2, "admin");
    mossholm_script_api_types_commands_typed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_COMMANDS_TYPED, ret, err);
}

extern "C" bool exports_mod_server_refused(mod_server_refused_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    lua_createtable(script, 0, 6);
    word("command", e->command);
    word("why", e->why);
    if (e->player.is_some) {
        lua_pushnumber(script, static_cast<double>(e->player.val));
        lua_setfield(script, -2, "player");
    }
    if (e->at.is_some) {
        push_position(script, e->at.val);
        lua_setfield(script, -2, "at");
    }
    if (e->name.is_some)
        word("name", e->name.val);
    if (e->count.is_some) {
        lua_pushnumber(script, static_cast<double>(e->count.val));
        lua_setfield(script, -2, "count");
    }
    mossholm_script_api_types_server_refused_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_SERVER_REFUSED, ret, err);
}

extern "C" bool exports_mod_networks_changed(mod_networks_changed_event_t* e,
                                             mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 3);
    word("kind", e->kind);
    lua_pushnumber(script, e->network);
    lua_setfield(script, -2, "network");
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    mossholm_script_api_types_networks_changed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_NETWORKS_CHANGED, ret, err);
}

extern "C" bool exports_mod_mods_message(mod_mods_message_event_t* e, mod_list_command_t* ret,
                                         mod_string_t* err) {
    lua_createtable(script, 0, 3);
    word("sender", e->sender);
    word("topic", e->topic);
    if (e->value.is_some) {
        std::string kept(reinterpret_cast<const char*>(e->value.val.ptr), e->value.val.len);
        if (unpack(script, kept))
            lua_setfield(script, -2, "value");
    }
    mossholm_script_api_types_mods_message_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_MODS_MESSAGE, ret, err);
}

extern "C" bool exports_mod_transactions_ended(mod_transactions_ended_event_t* e,
                                               mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 4);
    word("tag", e->tag);
    lua_pushboolean(script, e->done);
    lua_setfield(script, -2, "done");
    if (e->why.is_some)
        word("why", e->why.val);
    if (e->player.is_some) {
        lua_pushnumber(script, static_cast<double>(e->player.val));
        lua_setfield(script, -2, "player");
    }
    mossholm_script_api_types_transactions_ended_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_TRANSACTIONS_ENDED, ret, err);
}

extern "C" bool exports_mod_storage_upgrade(mod_storage_upgrade_event_t* e,
                                            mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 2);
    lua_pushnumber(script, static_cast<double>(e->was));
    lua_setfield(script, -2, "was");
    lua_pushnumber(script, static_cast<double>(e->version));
    lua_setfield(script, -2, "version");
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_STORAGE_UPGRADE, ret, err);
}

extern "C" bool exports_mod_timers_fired(mod_timers_fired_event_t* e, mod_list_command_t* ret,
                                         mod_string_t* err) {
    lua_createtable(script, 0, 2);
    word("name", e->name);
    if (e->value.is_some) {
        std::string kept(reinterpret_cast<const char*>(e->value.val.ptr), e->value.val.len);
        if (unpack(script, kept))
            lua_setfield(script, -2, "value");
    }
    mossholm_script_api_types_timers_fired_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_TIMERS_FIRED, ret, err);
}

extern "C" bool exports_mod_modes_changed(mod_modes_changed_event_t* e, mod_list_command_t* ret,
                                          mod_string_t* err) {
    event(e->player);
    if (e->was.is_some)
        word("was", e->was.val);
    word("mode", e->mode);
    mossholm_script_api_types_modes_changed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_MODES_CHANGED, ret, err);
}

extern "C" bool exports_mod_emotes_asked(mod_emotes_asked_event_t* e, mod_list_command_t* ret,
                                         mod_string_t* err) {
    event(e->player);
    lua_pushlstring(script, reinterpret_cast<const char*>(e->emote.ptr), e->emote.len);
    lua_setfield(script, -2, "emote");
    mossholm_script_api_types_emotes_asked_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_EMOTES_ASKED, ret, err);
}

extern "C" bool exports_mod_gauges_reached(mod_gauges_reached_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    event(e->player);
    word("gauge", e->gauge);
    lua_pushnumber(script, e->value);
    lua_setfield(script, -2, "value");
    mossholm_script_api_types_gauges_reached_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_GAUGES_REACHED, ret, err);
}

extern "C" bool exports_mod_containers_loaded(mod_containers_loaded_event_t* e,
                                              mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 1);
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_LOADED, ret, err);
}

extern "C" bool exports_mod_containers_putting(mod_containers_putting_event_t* e,
        mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    lua_pushnumber(script, e->slot);
    lua_setfield(script, -2, "slot");
    mossholm_script_api_types_containers_putting_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_PUTTING, ret, err);
}

extern "C" bool exports_mod_containers_taking(mod_containers_taking_event_t* e,
        mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    lua_pushnumber(script, e->slot);
    lua_setfield(script, -2, "slot");
    mossholm_script_api_types_containers_taking_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_TAKING, ret, err);
}

extern "C" bool exports_mod_blocks_changed(mod_blocks_changed_event_t* e,
                                           mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 6);
    cell(e->at, e->block);
    block_told(*e);
    mossholm_script_api_types_blocks_changed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_CHANGED, ret, err);
}

extern "C" bool exports_mod_blocks_item_rested(mod_blocks_item_rested_event_t* e,
                                               mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 6);
    cell(e->at, e->block);
    lua_pushnumber(script, e->id);
    lua_setfield(script, -2, "id");
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    mossholm_script_api_types_blocks_item_rested_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_ITEM_RESTED, ret, err);
}

extern "C" bool exports_mod_blocks_neighbor_changed(mod_blocks_neighbor_changed_event_t* e,
                                                    mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 6);
    cell(e->at, e->block);
    push_position(script, e->origin);
    lua_setfield(script, -2, "origin");
    lua_pushnumber(script, e->part);
    lua_setfield(script, -2, "part");
    push_position(script, e->beside);
    lua_setfield(script, -2, "beside");
    word("there", e->there);
    mossholm_script_api_types_blocks_neighbor_changed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_NEIGHBOR_CHANGED, ret, err);
}

extern "C" bool exports_mod_blocks_signalled(mod_blocks_signalled_event_t* e,
                                             mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 8);
    cell(e->at, e->block);
    block_told(*e);
    lua_pushnumber(script, e->strength);
    lua_setfield(script, -2, "strength");
    lua_pushboolean(script, e->came);
    lua_setfield(script, -2, "came");
    mossholm_script_api_types_blocks_signalled_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_SIGNALLED, ret, err);
}

extern "C" bool exports_mod_blocks_matched(mod_blocks_matched_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    lua_createtable(script, 0, 9);
    cell(e->at, e->block);
    block_told(*e);
    lua_pushboolean(script, e->stands);
    lua_setfield(script, -2, "stands");
    lua_pushnumber(script, e->turns);
    lua_setfield(script, -2, "turns");
    lua_pushboolean(script, e->mirrored);
    lua_setfield(script, -2, "mirrored");
    mossholm_script_api_types_blocks_matched_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_BLOCKS_MATCHED, ret, err);
}

extern "C" bool exports_mod_containers_put(mod_containers_put_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    event(e->player);
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    mossholm_script_api_types_containers_put_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_PUT, ret, err);
}

extern "C" bool exports_mod_items_used(mod_items_used_event_t* e, mod_list_command_t* ret,
                                       mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    if (e->at.is_some) {
        push_position(script, e->at.val);
        lua_setfield(script, -2, "at");
    }
    mossholm_script_api_types_items_used_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_USED, ret, err);
}

extern "C" bool exports_mod_items_consumed(mod_items_consumed_event_t* e,
                                           mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    mossholm_script_api_types_items_consumed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_CONSUMED, ret, err);
}

extern "C" bool exports_mod_items_drawing(mod_items_drawing_event_t* e, mod_list_command_t* ret,
                                          mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    mossholm_script_api_types_items_drawing_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_DRAWING, ret, err);
}

extern "C" bool exports_mod_items_releasing(mod_items_releasing_event_t* e,
                                            mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    lua_pushnumber(script, e->power);
    lua_setfield(script, -2, "power");
    if (e->throws.is_some)
        word("throws", e->throws.val);
    if (e->from_slot.is_some) {
        lua_pushnumber(script, e->from_slot.val);
        lua_setfield(script, -2, "from_slot");
    }
    mossholm_script_api_types_items_releasing_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_RELEASING, ret, err);
}

extern "C" bool exports_mod_items_released(mod_items_released_event_t* e,
                                           mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    lua_pushnumber(script, e->power);
    lua_setfield(script, -2, "power");
    mossholm_script_api_types_items_released_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_RELEASED, ret, err);
}

extern "C" bool exports_mod_projectiles_striking(mod_projectiles_striking_event_t* e,
                                                 mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 6);
    word("projectile", e->projectile);
    if (e->item.is_some)
        word("item", e->item.val);
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    auto number = [](const char* field, const auto& value) {
        if (value.is_some) {
            lua_pushnumber(script, static_cast<double>(value.val));
            lua_setfield(script, -2, field);
        }
    };
    number("by", e->by);
    number("player", e->player);
    number("creature", e->creature);
    mossholm_script_api_types_projectiles_striking_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_PROJECTILES_STRIKING, ret, err);
}

extern "C" bool exports_mod_projectiles_met(mod_projectiles_met_event_t* e,
                                            mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 6);
    word("projectile", e->projectile);
    if (e->item.is_some)
        word("item", e->item.val);
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    if (e->block.is_some) {
        push_position(script, e->block.val);
        lua_setfield(script, -2, "block");
    }
    auto number = [](const char* field, const auto& value) {
        if (value.is_some) {
            lua_pushnumber(script, static_cast<double>(value.val));
            lua_setfield(script, -2, field);
        }
    };
    number("by", e->by);
    number("player", e->player);
    number("creature", e->creature);
    lua_pushboolean(script, e->ends);
    lua_setfield(script, -2, "ends");
    number("stack", e->stack);
    mossholm_script_api_types_projectiles_met_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_PROJECTILES_MET, ret, err);
}

extern "C" bool exports_mod_items_crafted(mod_items_crafted_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    word("recipe", e->recipe);
    lua_pushnumber(script, e->times);
    lua_setfield(script, -2, "times");
    mossholm_script_api_types_items_crafted_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_CRAFTED, ret, err);
}

// Who or what holds the stack an event tells of, and which it is.
template <typename Event>
void held_by(const Event* e) {
    lua_createtable(script, 0, 6);
    if (e->player.is_some) {
        lua_pushnumber(script, static_cast<double>(e->player.val));
        lua_setfield(script, -2, "player");
    }
    if (e->at.is_some) {
        push_position(script, e->at.val);
        lua_setfield(script, -2, "at");
    }
    lua_pushnumber(script, e->slot);
    lua_setfield(script, -2, "slot");
    word("item", e->item);
}

extern "C" bool exports_mod_items_improved(mod_items_improved_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    held_by(e);
    word("improvement", e->improvement);
    lua_pushnumber(script, e->level);
    lua_setfield(script, -2, "level");
    lua_pushnumber(script, e->was);
    lua_setfield(script, -2, "was");
    mossholm_script_api_types_items_improved_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_IMPROVED, ret, err);
}

extern "C" bool exports_mod_items_mended(mod_items_mended_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    held_by(e);
    lua_pushnumber(script, e->uses);
    lua_setfield(script, -2, "uses");
    mossholm_script_api_types_items_mended_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_MENDED, ret, err);
}

extern "C" bool exports_mod_items_crafting(mod_items_crafting_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    word("recipe", e->recipe);
    lua_pushnumber(script, e->times);
    lua_setfield(script, -2, "times");
    mossholm_script_api_types_items_crafting_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_CRAFTING, ret, err);
}

// `gives` of the event on the top of the stack: a list that is only read, as each of its stacks.
template <typename Stacks> void push_gives(const Stacks& stacks) {
    lua_createtable(script, static_cast<int>(stacks.len), 0);
    for (size_t i = 0; i < stacks.len; i++) {
        lua_createtable(script, 0, 3);
        word("item", stacks.ptr[i].item);
        lua_pushnumber(script, stacks.ptr[i].count);
        lua_setfield(script, -2, "count");
        lua_pushnumber(script, stacks.ptr[i].wear);
        lua_setfield(script, -2, "wear");
        lua_setreadonly(script, -1, true);
        lua_rawseti(script, -2, static_cast<int>(i) + 1);
    }
    lua_setreadonly(script, -1, true);
    lua_setfield(script, -2, "gives");
}

extern "C" bool exports_mod_items_block_gives(mod_items_block_gives_event_t* e,
        mod_list_command_t* ret, mod_string_t* err) {
    lua_createtable(script, 0, 6);
    if (e->player.is_some) {
        lua_pushnumber(script, static_cast<double>(e->player.val));
        lua_setfield(script, -2, "player");
    }
    cell(e->at, e->block);
    word("way", e->way);
    if (e->tool.is_some)
        word("tool", e->tool.val);
    push_gives(e->gives);
    mossholm_script_api_types_items_block_gives_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_BLOCK_GIVES, ret, err);
}

extern "C" bool exports_mod_ground_picking_up(mod_ground_picking_up_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    lua_pushnumber(script, static_cast<double>(e->id));
    lua_setfield(script, -2, "id");
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    mossholm_script_api_types_ground_picking_up_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_GROUND_PICKING_UP, ret, err);
}

extern "C" bool exports_mod_ground_throwing(mod_ground_throwing_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    if (e->from_slot.is_some) {
        lua_pushnumber(script, e->from_slot.val);
        lua_setfield(script, -2, "from_slot");
    }
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    mossholm_script_api_types_ground_throwing_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_GROUND_THROWING, ret, err);
}

extern "C" bool exports_mod_ground_picked_up(mod_ground_picked_up_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    lua_pushnumber(script, static_cast<double>(e->id));
    lua_setfield(script, -2, "id");
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    if (e->source.is_some)
        word("source", e->source.val);
    mossholm_script_api_types_ground_picked_up_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_GROUND_PICKED_UP, ret, err);
}

extern "C" bool exports_mod_ground_thrown(mod_ground_thrown_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    lua_pushnumber(script, static_cast<double>(e->id));
    lua_setfield(script, -2, "id");
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    mossholm_script_api_types_ground_thrown_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_GROUND_THROWN, ret, err);
}

extern "C" bool exports_mod_items_wearing(mod_items_wearing_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    word("place", e->place);
    lua_pushnumber(script, e->slot);
    lua_setfield(script, -2, "slot");
    if (e->from_slot.is_some) {
        lua_pushnumber(script, e->from_slot.val);
        lua_setfield(script, -2, "from_slot");
    }
    mossholm_script_api_types_items_wearing_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_WEARING, ret, err);
}

extern "C" bool exports_mod_items_taking_off(mod_items_taking_off_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    word("place", e->place);
    lua_pushnumber(script, e->slot);
    lua_setfield(script, -2, "slot");
    mossholm_script_api_types_items_taking_off_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_TAKING_OFF, ret, err);
}

extern "C" bool exports_mod_items_worn(mod_items_worn_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    word("place", e->place);
    lua_pushnumber(script, e->slot);
    lua_setfield(script, -2, "slot");
    mossholm_script_api_types_items_worn_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_WORN, ret, err);
}

extern "C" bool exports_mod_items_taken_off(mod_items_taken_off_event_t* e, mod_list_command_t* ret,
        mod_string_t* err) {
    event(e->player);
    word("item", e->item);
    word("place", e->place);
    lua_pushnumber(script, e->slot);
    lua_setfield(script, -2, "slot");
    mossholm_script_api_types_items_taken_off_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_TAKEN_OFF, ret, err);
}

extern "C" bool exports_mod_containers_taken(mod_containers_taken_event_t* e,
                                             mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    push_position(script, e->at);
    lua_setfield(script, -2, "at");
    word("item", e->item);
    lua_pushnumber(script, e->count);
    lua_setfield(script, -2, "count");
    mossholm_script_api_types_containers_taken_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CONTAINERS_TAKEN, ret, err);
}

// The id, the kind and the cell every event of a creature has, in a new table.
void creature(uint32_t id, const mod_string_t& kind, const mossholm_script_api_types_pos_t& at) {
    lua_createtable(script, 0, 6);
    lua_pushnumber(script, static_cast<double>(id));
    lua_setfield(script, -2, "id");
    word("kind", kind);
    push_position(script, at);
    lua_setfield(script, -2, "at");
}

extern "C" bool exports_mod_creatures_using(mod_creatures_using_event_t* e, mod_list_command_t* ret,
                                            mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    lua_pushnumber(script, static_cast<double>(e->player));
    lua_setfield(script, -2, "player");
    if (e->item.is_some)
        word("item", e->item.val);
    mossholm_script_api_types_creatures_using_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_USING, ret, err);
}

extern "C" bool exports_mod_creatures_harming(mod_creatures_harming_event_t* e,
                                              mod_list_command_t* ret, mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    lua_pushnumber(script, static_cast<double>(e->player));
    lua_setfield(script, -2, "player");
    if (e->item.is_some)
        word("item", e->item.val);
    word("harm", e->harm);
    mossholm_script_api_types_creatures_harming_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_HARMING, ret, err);
}

extern "C" bool exports_mod_creatures_harmed(mod_creatures_harmed_event_t* e,
                                             mod_list_command_t* ret, mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    if (e->by.is_some) {
        lua_pushnumber(script, static_cast<double>(e->by.val));
        lua_setfield(script, -2, "by");
    }
    if (e->by_creature.is_some) {
        lua_pushnumber(script, static_cast<double>(e->by_creature.val));
        lua_setfield(script, -2, "by_creature");
    }
    word("harm", e->harm);
    mossholm_script_api_types_creatures_harmed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_HARMED, ret, err);
}

extern "C" bool exports_mod_creatures_deed(mod_creatures_deed_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    if (e->player.is_some) {
        lua_pushnumber(script, static_cast<double>(e->player.val));
        lua_setfield(script, -2, "player");
    }
    if (e->other.is_some) {
        lua_pushnumber(script, static_cast<double>(e->other.val));
        lua_setfield(script, -2, "other");
    }
    word("deed", e->deed);
    word("phase", e->phase);
    mossholm_script_api_types_creatures_deed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_DEED, ret, err);
}

extern "C" bool exports_mod_creatures_used(mod_creatures_used_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    lua_pushnumber(script, static_cast<double>(e->player));
    lua_setfield(script, -2, "player");
    if (e->item.is_some)
        word("item", e->item.val);
    lua_pushboolean(script, e->taken);
    lua_setfield(script, -2, "taken");
    mossholm_script_api_types_creatures_used_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_USED, ret, err);
}

extern "C" bool exports_mod_creatures_died(mod_creatures_died_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    if (e->by.is_some) {
        lua_pushnumber(script, static_cast<double>(e->by.val));
        lua_setfield(script, -2, "by");
    }
    if (e->item.is_some)
        word("item", e->item.val);
    if (e->by_creature.is_some) {
        lua_pushnumber(script, static_cast<double>(e->by_creature.val));
        lua_setfield(script, -2, "by_creature");
    }
    mossholm_script_api_types_creatures_died_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_DIED, ret, err);
}

extern "C" bool exports_mod_items_creature_gives(mod_items_creature_gives_event_t* e,
        mod_list_command_t* ret, mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    if (e->by.is_some) {
        lua_pushnumber(script, static_cast<double>(e->by.val));
        lua_setfield(script, -2, "by");
    }
    if (e->item.is_some)
        word("item", e->item.val);
    if (e->by_creature.is_some) {
        lua_pushnumber(script, static_cast<double>(e->by_creature.val));
        lua_setfield(script, -2, "by_creature");
    }
    push_gives(e->gives);
    mossholm_script_api_types_items_creature_gives_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_ITEMS_CREATURE_GIVES, ret, err);
}

extern "C" bool exports_mod_creatures_came(mod_creatures_came_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    if (e->was.is_some) {
        lua_pushnumber(script, static_cast<double>(e->was.val));
        lua_setfield(script, -2, "was");
    }
    word("how", e->how);
    mossholm_script_api_types_creatures_came_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_CAME, ret, err);
}

extern "C" bool exports_mod_creatures_made(mod_creatures_made_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    creature(e->id, e->kind, e->at);
    if (e->tag.is_some)
        word("tag", e->tag.val);
    mossholm_script_api_types_creatures_made_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_CREATURES_MADE, ret, err);
}

extern "C" bool exports_mod_time_part(mod_time_part_event_t* e, mod_list_command_t* ret,
                                      mod_string_t* err) {
    lua_createtable(script, 0, 1);
    word("part", e->part);
    mossholm_script_api_types_time_part_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_TIME_PART, ret, err);
}

extern "C" bool exports_mod_weather_changed(mod_weather_changed_event_t* e, mod_list_command_t* ret,
                                            mod_string_t* err) {
    lua_createtable(script, 0, 1);
    word("weather", e->weather);
    mossholm_script_api_types_weather_changed_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_WEATHER_CHANGED, ret, err);
}

extern "C" bool exports_mod_statuses_started(mod_statuses_started_event_t* e,
                                             mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    word("status", e->status);
    mossholm_script_api_types_statuses_started_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_STATUSES_STARTED, ret, err);
}

extern "C" bool exports_mod_statuses_ended(mod_statuses_ended_event_t* e, mod_list_command_t* ret,
                                           mod_string_t* err) {
    event(e->player);
    word("status", e->status);
    word("why", e->why);
    mossholm_script_api_types_statuses_ended_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_STATUSES_ENDED, ret, err);
}

extern "C" bool exports_mod_harms_dealt(mod_harms_dealt_event_t* e, mod_list_command_t* ret,
                                        mod_string_t* err) {
    event(e->player);
    word("harm", e->harm);
    lua_pushnumber(script, e->amount);
    lua_setfield(script, -2, "amount");
    word("source", e->source);
    if (e->by.is_some) {
        lua_pushnumber(script, static_cast<double>(e->by.val));
        lua_setfield(script, -2, "by");
    }
    if (e->item.is_some)
        word("item", e->item.val);
    mossholm_script_api_types_harms_dealt_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_HARMS_DEALT, ret, err);
}

extern "C" bool exports_mod_harms_died(mod_harms_died_event_t* e, mod_list_command_t* ret,
                                       mod_string_t* err) {
    event(e->player);
    if (e->harm.is_some)
        word("harm", e->harm.val);
    if (e->by.is_some) {
        lua_pushnumber(script, static_cast<double>(e->by.val));
        lua_setfield(script, -2, "by");
    }
    mossholm_script_api_types_harms_died_event_free(e);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_HARMS_DIED, ret, err);
}

extern "C" bool exports_mod_harms_respawned(mod_harms_respawned_event_t* e,
                                            mod_list_command_t* ret, mod_string_t* err) {
    event(e->player);
    return run(MOSSHOLM_SCRIPT_API_TYPES_HOOK_HARMS_RESPAWNED, ret, err);
}
