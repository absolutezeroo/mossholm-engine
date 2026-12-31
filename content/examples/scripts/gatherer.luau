-- A first task: hold ten coins at once, then make anything twice. What a player holds is asked, never added up from
-- what it picks up: a coin thrown, or left by a chest that breaks, may be picked up again and again. To count what is
-- gathered instead, see harvest.luau.
local COIN = "examples:coin"
local COINS, MADE = 10, 2

local function look(player, made)
    local key = "gatherer/" .. player
    local kept = storage.get(key) or { coins = false, made = 0 }
    if kept.done then
        return
    end
    kept.made += made
    kept.coins = kept.coins or items.count(player, COIN) >= COINS
    if kept.coins and kept.made >= MADE then
        kept.done = true
        players.tell(player, "The first task is done")
    end
    storage.set(key, kept)
end

ground.on_picked_up(function(event)
    if event.item == COIN then
        look(event.player, 0)
    end
end)

items.on_crafted(function(event)
    look(event.player, event.times)
end)
