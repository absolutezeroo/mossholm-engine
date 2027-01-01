-- What the elder has left, written over the game of those who fight it: `screens/elder.ron` is what may be said there,
-- `assets/ui/hud/elder.ron` how it looks. Everything else of it is its own file, `creatures/elder.ron`: a game where
-- scripts do not run has the same beast, without this.
local ELDER, LIFE, DISPLAY = "mossholm_survival:elder", "mossholm_survival:life", "mossholm_survival:elder"

-- From how near it is shown, in blocks; every how many seconds it is looked at; and how many looks after the last blow it
-- is over.
local NEAR, EVERY, LOOKS = 48, 1, 30
-- The `max` of `screens/elder.ron`: no script reads the greatest value of a gauge of a creature.
local MOST = 120

-- Each that somebody fights, by its id, and the looks it has left. A reload forgets them: the next blow says it again.
local fought = {}
-- Which one each player is shown: one at most.
local shown = {}

local function apart(a, b)
    return math.max(math.abs(a.x - b.x), math.abs(a.y - b.y), math.abs(a.z - b.z))
end

local function hide(player)
    shown[player] = nil
    displays.hide(player, DISPLAY)
end

-- Writes it for those near it and hides it from the others; whether anybody is near.
local function write(id)
    local elder, life = creatures.get(id), creatures.gauge(id, LIFE)
    local near = false
    for _, player in players.all() do
        local at = elder and life and players.position(player)
        if at and apart(at, elder.at) <= NEAR then
            if not shown[player] or shown[player] == id then
                shown[player] = id
                near = true
                displays.show(player, DISPLAY)
                -- A pack may have changed its life: no more than the bar says.
                displays.set_number(player, DISPLAY, "life", math.min(life, MOST))
            end
        elseif shown[player] == id then
            hide(player)
        end
    end
    return near
end

local function is_over(id)
    fought[id] = nil
    for player, one in shown do
        if one == id then
            hide(player)
        end
    end
end

creatures.on_harmed(function(event)
    if event.kind ~= ELDER then
        return
    end
    fought[event.id] = LOOKS
    write(event.id)
    if not timers.left("look") then
        timers.start("look", EVERY)
    end
end)

timers.on_fired(function(event)
    if event.name ~= "look" then
        return
    end
    for id, left in fought do
        if left > 1 and write(id) then
            fought[id] = left - 1
        else
            is_over(id)
        end
    end
    -- Nothing runs while nobody fights one.
    if next(fought) then
        timers.start("look", EVERY)
    end
end)

creatures.on_died(function(event)
    if fought[event.id] then
        is_over(event.id)
    end
end)

players.on_left(function(event)
    shown[event.player] = nil
end)
