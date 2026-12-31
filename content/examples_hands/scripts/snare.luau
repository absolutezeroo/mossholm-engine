-- The wand sends a snare the way its player looks, faster the longer it was drawn, and a web grows where that ends.
local WAND, SNARE, WEB = "examples_hands:snare_wand", "examples_hands:snare", "mossholm_survival:cobweb"

items.on_released(function(event)
    if event.item ~= WAND then
        return
    end
    local yaw, pitch = players.yaw(event.player), players.pitch(event.player)
    if yaw and pitch then
        projectiles.launch(SNARE, yaw, pitch, 10 + event.power / 5, nil, event.player)
    end
end)

projectiles.on_met(function(event)
    -- Not one that flew until its time was over.
    local met = event.block or event.player or event.creature
    if event.projectile == SNARE and met and blocks.get(event.at) == "mossholm:air" then
        blocks.set(event.at, WEB)
    end
end)
