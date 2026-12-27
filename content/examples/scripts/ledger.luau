-- Hears what another script sends (`mods`): only the sender the engine names is trusted.
mods.on_message(function(message)
    if message.sender == "examples:shop" and message.topic == "sold" then
        storage.set("takings", (storage.get("takings") or 0) + message.value)
    end
end)

commands.add("takings")
commands.on_typed(function(event)
    players.tell(event.player, "Takings: " .. (storage.get("takings") or 0) .. " coins")
end)
