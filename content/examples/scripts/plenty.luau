-- The ring finds more: who wears it when a block breaks under its hand gets one more of each thing the block gives.
-- Never of the block itself, or placing it and breaking it again would make as many as one likes. A mod whose blocks are
-- made of what they give, or placed by an item of another name, had better name the items it adds to.
local RING = "examples:ring"

local function wears(player, item)
    for _, worn in items.worn(player) do
        if worn.item == item then
            return true
        end
    end
    return false
end

items.on_block_gives(function(event)
    -- What falls, burns or is washed away was broken by nobody.
    if not event.player or not wears(event.player, RING) then
        return
    end
    local itself = string.match(event.block, "^[^%[]+")
    for _, given in event.gives do
        if given.item ~= itself then
            items.give_more(given.item, 1)
        end
    end
end)
