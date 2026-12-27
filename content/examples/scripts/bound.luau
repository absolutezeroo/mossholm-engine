-- A ring that keeps who first wore it: nobody else puts it on, wherever it was left.
local RING = "examples:ring"

-- Asked before it is put on, dragged there, clicked with Shift or used in hand.
items.on_wearing(function(event)
    if event.item ~= RING then
        return
    end
    -- Out of a container, what is kept on it is not read: it goes through the inventory first.
    if not event.from_slot then
        items.refuse("Take it first.")
        return
    end
    local kept = items.data(event.player, event.from_slot)
    if kept and kept.owner ~= event.player then
        items.refuse("It is bound to somebody else.")
    end
end)

-- Heard whatever put it on. It may be off again by now: what the slot holds is looked at.
items.on_worn(function(event)
    local there = items.slot(event.player, event.slot)
    if event.item ~= RING or not there or there.item ~= RING then
        return
    end
    if items.data(event.player, event.slot) then
        return
    end
    items.set_data(event.player, event.slot, { owner = event.player })
    items.set_label(event.player, event.slot, { "examples.ring.bound" })
    players.tell(event.player, "The ring is yours alone now.")
end)
