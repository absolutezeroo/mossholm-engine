-- Draws from loot tables (`loot`), for what no block and no creature gives: a reward, a chest that is found, a shop that
-- changes each day. What is drawn is nobody's until it is given. Every table of the group is drawn from, those that other
-- packs put there too. `/treasure` finds one, once for each player, `/treasure take` takes it, `/treasure odds` tells
-- what may be in it.
local GROUP = "examples:treasures"
-- A line told to a player has 256 bytes at most, and an item's name alone may have half of them.
local LINE = 120

local function key(player)
    return "treasure/" .. player
end

-- What a table may hold, in words: `loot.entries` tells it as it is once the packs changed it. Cut where a line is full,
-- as nobody knows how long a table other packs make of it.
local function said(table_name)
    local words = ""
    for _, entry in loot.entries(table_name) or {} do
        -- One of several goes by its name.
        local what = entry.item or entry.name or entry.table
        if what then
            if #words + #what > LINE then
                return words .. "..."
            end
            local odds = entry.conditional and "for some" or (entry.chance / 10 .. "%")
            words ..= what .. " " .. odds .. "; "
        end
    end
    return words
end

local function find(player)
    if storage.get(key(player)) then
        players.tell(player, "There was one treasure for you, and you found it.")
        return
    end
    local at, held = players.position(player), players.held(player)
    local found = {}
    for _, name in loot.in_group(GROUP) do
        for _, drawn in loot.draw(name, at, held) or {} do
            table.insert(found, drawn)
        end
    end
    -- Kept before it is given: who has no room takes the same one later, and cannot try for a better one.
    storage.set(key(player), { left = found })
    players.tell(player, "A treasure! /treasure take")
end

local function take(player)
    local kept = storage.get(key(player))
    if not kept or not kept.left then
        players.tell(player, "There is nothing to take.")
        return
    end
    -- All of it or nothing; what is written here follows.
    transactions.open("treasure", player)
    for _, drawn in kept.left do
        items.give(player, drawn.item, drawn.count)
    end
    storage.set(key(player), { taken = true })
end

commands.add("treasure")
commands.on_typed(function(event)
    if event.args == "take" then
        take(event.player)
    elseif event.args == "odds" then
        for number, name in loot.in_group(GROUP) do
            -- A player is told four lines a tick.
            if number <= 4 then
                players.tell(event.player, said(name))
            end
        end
    else
        find(event.player)
    end
end)

transactions.on_ended(function(event)
    if event.player and event.tag == "treasure" then
        players.tell(event.player, event.done and "It is yours." or "Make room first.")
    end
end)
