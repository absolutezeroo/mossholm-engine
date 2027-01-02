-- A land for each player who asks for it (`world/realms/trial.ron`): `/trial` goes there, `/trial end` ends it, and what was left in it is
-- told and given back.
local TRIAL = "examples_realms:trial"

-- Which one is anybody's word for it. This is the key of a block that leads to a realm `for: player` (`blocks/trial_gate.ron`): the
-- command and the block lead to the same one.
local function key_of(player)
    return "player/" .. player
end

commands.add("trial")
commands.on_typed(function(event)
    local player = event.player
    if event.args == "end" then
        -- Who is in it is sent back first.
        realms.close(TRIAL, key_of(player))
        return
    end
    -- For that player alone: another who is sent there stays where it is.
    realms.open(TRIAL, key_of(player), { player })
    players.send(player, TRIAL, key_of(player))
end)

-- Asked before the land opens, whoever sends them there.
players.on_going(function(event)
    if event.to == TRIAL and items.count(event.player, "mossholm_survival:stone") > 0 then
        players.refuse("No stone in the trial: put yours away first.")
    end
end)

realms.on_refused(function(event)
    if event.realm == TRIAL then
        players.tell(tonumber(string.match(event.key, "%d+")), "The trial does not open now. Try again later.")
    end
end)

realms.on_ended(function(event)
    if event.realm == TRIAL then
        print("the trial of " .. event.key .. " is over")
    end
end)

-- A pack could show them on a screen of its own. `/held take` gives them whatever becomes of this script.
held.on_added(function(event)
    if event.realm ~= TRIAL then
        return
    end
    for number, left in held.list(event.player) do
        -- A script asks for 64 things at once, at most.
        if number <= 60 then
            held.give(event.player, left.slot)
        end
    end
    players.tell(event.player, "You left things in the trial: /held says what you had no room for, and /held take gives it.")
end)
