-- `/fortune` has what is in hand improved by one of all that may be on it, drawn at random, whatever pack it is of: no
-- improvement is named here. What one is on, its levels and what it is never beside are asked of the game. And whoever has
-- an item improved by something else, another mod or a command, is told.
local PRICE = "mossholm_survival:gold_ingot"

commands.add("fortune")

-- All that may be on `item`, a page at a time.
local function fitting(item)
    local found, after = {}, nil
    repeat
        local page = improvements.fitting(item, after)
        for _, name in page do
            table.insert(found, name)
        end
        after = page[#page]
    until #page < 64
    return found
end

-- Whether a stack that carries `carried` may have one more level of `name`.
local function takes(carried, name)
    for _, has in carried do
        if has.name == name then
            return has.level < (improvements.levels(name) or 0)
        elseif improvements.excludes(name, has.name) then
            return false
        end
    end
    return true
end

commands.on_typed(function(event)
    local slot = players.slot(event.player)
    local held = slot and items.slot(event.player, slot)
    if not held then
        players.tell(event.player, "You hold nothing.")
        return
    end
    local carried, may = items.improvements(event.player, slot), {}
    for _, name in fitting(held.item) do
        if takes(carried, name) then
            table.insert(may, name)
        end
    end
    if #may == 0 then
        players.tell(event.player, "Nothing may improve it further.")
        return
    end
    if items.count(event.player, PRICE) < 1 then
        players.tell(event.player, "It takes a gold ingot.")
        return
    end
    -- Both or neither: what is paid is paid for something.
    items.take(event.player, PRICE, 1)
    items.improve(event.player, slot, may[math.random(#may)])
end)

items.on_improved(function(event)
    if event.player and event.level > event.was then
        players.tell(event.player, "Improved: " .. event.improvement .. ", level " .. event.level .. ".")
    end
end)
