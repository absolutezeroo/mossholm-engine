-- A first task: gather ten coins, then make anything twice. What is thrown is taken off again: thrown and
-- picked up a hundred times, a coin counts once.
local COIN = "examples:coin"
local COINS, MADE = 10, 2

local function change(player, by)
    local key = "gatherer/" .. player
    local kept = storage.get(key) or { coins = 0, made = 0 }
    if kept.done then
        return
    end
    by(kept)
    if kept.coins >= COINS and kept.made >= MADE then
        kept.done = true
        players.tell(player, "The first task is done")
    end
    storage.set(key, kept)
end

ground.on_picked_up(function(event)
    if event.item == COIN then
        change(event.player, function(kept) kept.coins += event.count end)
    end
end)

ground.on_thrown(function(event)
    if event.item == COIN then
        change(event.player, function(kept) kept.coins -= event.count end)
    end
end)

items.on_crafted(function(event)
    change(event.player, function(kept) kept.made += event.times end)
end)
