-- Draws from loot tables (`loot`), for what no block and no creature gives: a reward, a chest that is found, a shop that
-- changes each day. What is drawn is nobody's until it is given. Every table of the group is drawn from, those that other
-- packs put there too.
local GROUP = "examples:treasures"

-- What a table may hold, in words: `loot.entries` tells it as it is once the packs changed it.
local function said(table_name)
    local words = {}
    for _, entry in loot.entries(table_name) or {} do
        -- A table in the table, or one of several, goes by its name.
        local what = entry.item or entry.name or entry.table
        if what then
            local odds = entry.conditional and "for some" or (entry.chance / 10 .. "%")
            table.insert(words, what .. " " .. odds)
        end
    end
    return table.concat(words, ", ")
end

commands.add("treasure")
commands.on_typed(function(event)
    local player = event.player
    if event.args == "odds" then
        for number, name in loot.in_group(GROUP) do
            -- A player is told four lines a tick.
            if number <= 4 then
                players.tell(player, said(name))
            end
        end
        return
    end
    if storage.get("treasure/" .. player) then
        players.tell(player, "There was one treasure, and you had it.")
        return
    end

    local at, held = players.position(player), players.held(player)
    -- All of it or nothing: with no room for everything, the player comes back later, for another draw.
    transactions.open("treasure", player)
    for _, name in loot.in_group(GROUP) do
        for _, drawn in loot.draw(name, at, held) or {} do
            items.give(player, drawn.item, drawn.count)
        end
    end
    storage.set("treasure/" .. player, true)
end)

transactions.on_ended(function(event)
    if event.player and event.tag == "treasure" then
        players.tell(event.player, event.done and "What a find!" or "Make room first.")
    end
end)
