-- A task written over the game: `screens/errand.ron` is what may be said there, `assets/ui/hud/errand.ron` how it
-- looks. A post put up again counts again: gatherer.luau is a task that cannot be done twice with the same thing.
local ERRAND, POST, POSTS = "examples:errand", "examples:post", 5

local function done_by(player)
    return storage.get("errand/" .. player) or 0
end

-- All of it each time: what the player reads already is not sent again, and a reload of the scripts hid it.
local function write(player, done)
    displays.show(player, ERRAND)
    displays.set_text(player, ERRAND, "title", "Put up posts")
    displays.set_number(player, ERRAND, "done", done)
    displays.set_flag(player, ERRAND, "last", done == POSTS - 1)
end

-- It begins with the first post. Displays are not saved: it is written again for who comes back to it.
players.on_joined(function(event)
    local done = done_by(event.player)
    if done > 0 and done < POSTS then
        write(event.player, done)
    end
end)

blocks.on_placed(function(event)
    local player = event.player
    local done = done_by(player)
    if event.block ~= POST or done >= POSTS then
        return
    end
    storage.set("errand/" .. player, done + 1)
    if done + 1 < POSTS then
        write(player, done + 1)
    else
        displays.hide(player, ERRAND)
        players.tell(player, "The posts are up")
    end
end)
