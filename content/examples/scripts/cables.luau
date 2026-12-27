-- Blocks joined face to face (`networks`): the server keeps the networks, a script asks them
-- and hears them change, and never walks them itself.
networks.on_changed(function(event)
    if event.kind == "examples:cable" then
        storage.set("changes", (storage.get("changes") or 0) + 1)
    end
end)

blocks.on_used(function(event)
    if not blocks.params(event.block) then
        return
    end
    local network = networks.at(event.at, "examples:cable")
    local size = if network then networks.count(network) else 0
    players.tell(event.player, size .. " blocks in this network")
end)
