-- Asked before a player picks a stack up, throws one or makes a recipe, and refusing it. Nothing is lost by a refusal:
-- the stack stays where it is, and what a recipe takes stays in the grid.
local RING, CHARM = "examples:ring", "examples:charm"

-- The recipes that wait for the first task (`gatherer.luau`), whichever pack they are of.
local LEARNT = { ["mossholm_survival:golden_pickaxe"] = true }

-- A ring lies there for its owner (`bound.luau`), however far it is thrown and whoever walks by first. Asked again two
-- seconds later while somebody stays on it; what is said, once. Blocks ask nobody, so they are told apart, below.
ground.on_picking_up(function(event)
    if event.item ~= RING then
        return
    end
    local kept = ground.data(event.id)
    if kept and kept.owner ~= event.player then
        ground.refuse("It is bound to somebody else.")
    end
end)

-- No block gathers a ring that is somebody's: out of a container anybody would have it. One that nobody wore is gathered as
-- anything else. Said at each throw: it is forgotten once the ring is picked up.
ground.on_thrown(function(event)
    local kept = event.item == RING and ground.data(event.id)
    if kept and kept.owner then
        ground.set_gathered(event.id, false)
    end
end)

-- A charm is not thrown by a key pressed too fast, nor by a grid that closes on a full inventory: there it stays in the
-- grid until there is room. It goes into a box, or to whoever finds what a death leaves.
ground.on_throwing(function(event)
    if event.item == CHARM then
        ground.refuse("It is worth more than that.")
    end
end)

-- Once for all those made at once.
items.on_crafting(function(event)
    if not LEARNT[event.recipe] then
        return
    end
    local task = storage.get("gatherer/" .. event.player)
    if not task or not task.done then
        items.refuse("Do the first task before: ten coins, and two things made.")
    end
end)
