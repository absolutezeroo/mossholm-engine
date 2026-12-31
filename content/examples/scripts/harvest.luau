-- Counts the coins a player gathers from blocks and from creatures, and says each tenth. One thrown and picked up again,
-- or taken out of a chest that breaks, is not counted twice; nor is one whose source is not sure, as it may have been
-- counted before. A coin is no block: of one that is, a player could place it and break it again to be counted anew.
local COIN = "examples:coin"
local GATHERED = { block = true, creature = true }
local EVERY = 10

ground.on_picked_up(function(event)
    if event.item ~= COIN or not (event.source and GATHERED[event.source]) then
        return
    end
    local key = "harvest/" .. event.player
    local before = storage.get(key) or 0
    local now = before + event.count
    storage.set(key, now)
    if now // EVERY > before // EVERY then
        players.tell(event.player, `You gathered {now} coins`)
    end
end)
