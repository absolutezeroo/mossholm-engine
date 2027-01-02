-- What holds in the arena (`world/realms/arena.ron`), and who goes there. `pack.ron` says `realms: true`: without it this script would
-- hear nothing of what happens there. The arena says `guards: ["examples_realms"]`: nobody goes in while this script is stopped.
local ARENA = "examples_realms:arena"

-- A place says the number of its realm, `nil` in the world every player starts in. The same numbers x, y and z are in each of them.
local function is_arena(realm)
    return realm ~= nil and realms.name(realm) == ARENA
end

-- The floor stays as it is, for the next ones.
local function keep(event)
    if is_arena(event.at.realm) then
        blocks.refuse("The arena stays as it is.")
    end
end
blocks.on_breaking(keep)
blocks.on_placing(keep)

-- `/duel` goes there, and back to where the player was.
commands.add("duel")
commands.on_typed(function(event)
    local at = players.position(event.player)
    local there = at and is_arena(at.realm)
    -- Asked only: the arena may have to open first.
    players.send(event.player, if there then "back" else ARENA)
end)

players.on_realm_changed(function(event)
    if not is_arena(event.to) then
        return
    end
    for _, other in realms.players(event.to) do
        if other ~= event.player then
            players.tell(other, "Somebody comes to fight.")
        end
    end
end)

players.on_realm_refused(function(event)
    if event.to ~= ARENA then
        return
    end
    -- One word of a few, always the same: what a script may act on.
    local text = if event.why == "slow" or event.why == "unsaved"
        then "The arena does not open now. Try again later."
        else "You cannot go to the arena."
    players.tell(event.player, text)
end)
