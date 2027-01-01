-- `/lasting` has what is in hand last longer, for more ingots at each level. What is paid is paid only if the item is
-- improved: both are made together, or neither.
local LASTING, PRICE = "examples_hands:lasting", "mossholm_survival:iron_ingot"

commands.add("lasting")

commands.on_typed(function(event)
    local slot = players.slot(event.player)
    if not slot or not items.slot(event.player, slot) then
        players.tell(event.player, "You hold nothing.")
        return
    end
    local level = 0
    for _, improved in items.improvements(event.player, slot) do
        if improved.name == LASTING then
            level = improved.level
        end
    end
    local price = level + 1
    if items.count(event.player, PRICE) < price then
        players.tell(event.player, "It takes " .. price .. " ingots.")
        return
    end
    items.take(event.player, PRICE, price)
    items.improve(event.player, slot, LASTING)
end)
