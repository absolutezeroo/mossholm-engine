-- Data whose shape changed (`data_version` of pack.ron): version 0 kept a number for each
-- player, version 1 keeps a table. The keys are listed 256 at a time, to the last.
storage.on_upgrade(function(event)
    if event.was < 1 then
        local page = storage.keys("visits/")
        while #page > 0 do
            for _, key in page do
                local kept = storage.get(key)
                if type(kept) == "number" then
                    storage.set(key, { count = kept })
                end
            end
            page = storage.keys("visits/", page[#page])
        end
    end
end)

blocks.on_used(function(event)
    if not blocks.params(event.block) then
        return
    end
    local key = "visits/" .. event.player
    local kept = storage.get(key) or { count = 0 }
    kept.count += 1
    storage.set(key, kept)
    players.tell(event.player, "Visit " .. kept.count)
end)
