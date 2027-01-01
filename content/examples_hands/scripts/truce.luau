-- `/truce` has a player keep the peace until they type it again: they draw and throw nothing, and what others throw goes
-- through them. Nothing is lost by a refusal: what was to leave stays in the hand, and what flies goes on.
commands.add("truce")

local function keeps_peace(player)
    return storage.get("truce/" .. player) == true
end

commands.on_typed(function(event)
    local keeps = not keeps_peace(event.player)
    storage.set("truce/" .. event.player, keeps or nil)
    players.tell(event.player, if keeps then "You keep the peace." else "You keep the peace no more.")
end)

-- Before the arm goes up, so that nobody draws for nothing.
items.on_drawing(function(event)
    if keeps_peace(event.player) then
        items.refuse("You keep the peace.")
    end
end)

-- What is thrown at once is not drawn, and a truce may begin while something is.
items.on_releasing(function(event)
    if event.throws and keeps_peace(event.player) then
        items.refuse("You keep the peace.")
    end
end)

projectiles.on_striking(function(event)
    if event.player and keeps_peace(event.player) then
        projectiles.refuse("They keep the peace.")
    end
end)
