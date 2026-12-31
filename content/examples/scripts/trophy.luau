-- What a creature leaves as it dies: a ticket that says what it was won from, for whoever killed it, and nothing at all
-- when another creature did, so that two kinds penned together make nobody rich.
local TICKET = "examples:ticket"

items.on_creature_gives(function(event)
    if event.by_creature then
        for _, given in event.gives do
            items.give_less(given.item, given.count)
        end
    end
    -- Nobody for one that died by itself, or whose killer left since.
    if not event.by then
        return
    end
    -- What stands in a line is 32 bytes at most. Two tickets won from one kind have the same data, so they stack.
    local kind = string.sub(string.match(event.kind, ":(.+)$") or event.kind, 1, 32)
    items.give_more(TICKET, 1, { won = event.kind }, { { "examples.ticket.won", kind } })
end)
