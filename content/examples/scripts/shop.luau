-- An exchange made whole or not at all (`transactions`): a player with too few coins, or no
-- room for the ticket, loses nothing, and nothing is counted or told to the ledger.
blocks.on_used(function(event)
    local params = blocks.params(event.block)
    if not params then
        return
    end
    transactions.open("ticket", event.player)
    items.take(event.player, "examples:coin", params.price)
    items.give(event.player, "examples:ticket", 1)
    -- Both follow the exchange: taken back, or not sent, if it is not made.
    storage.set("sold", (storage.get("sold") or 0) + 1)
    mods.send("examples:ledger", "sold", params.price)
end)

-- Success is shown once it is confirmed, never before.
transactions.on_ended(function(event)
    if not event.player then
        return
    end
    if event.done then
        players.tell(event.player, "Here is your ticket.")
    else
        players.tell(event.player, "No sale: " .. (event.why or "refused"))
    end
end)
