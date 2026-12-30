-- A donkey under a pack saddle carries from one chest to another, a stack at a time, for whom saddled it.
--
-- Its file says how it goes and what it plays; this script says where, and waits to hear that it is there. It never
-- thinks for it: while a deed is under way nothing runs here.
--
-- What it carries stays in the first chest until it stands at the second: then it is taken from the one and put in the
-- other at once or not at all (`transactions`). So a porter that dies, is cut off or forgotten loses nothing, and
-- nothing is ever there twice.
local PORTER = "examples_creatures:pack_donkey"
local DONKEY = "mossholm_survival:donkey"
local SADDLE = "examples_creatures:pack_saddle"
local BELL = "examples_creatures:porter_bell"
local CHEST = "mossholm_survival:chest"

-- How far apart the two chests may be, in blocks, and from a player a porter still works. An engine sends one 48 at most.
local FAR = 32
local NEAR_A_PLAYER = 48
-- How many of an item it takes at once.
local LOAD = 16
-- How often the idle ones look for work, in seconds, and for how many times one may be at a deed.
local ROUND = 5
local PATIENCE = 24
-- Under so much of it, it is left to graze.
local HUNGER = "mossholm_survival:hunger"
local HUNGRY = 25

-- What each porter is at: { deed, item, rounds }. Lost with a reload, which only makes it begin again.
local work = {}
-- What each could not carry last, tried again after the others.
local stuck = {}
-- The porter each player rang at, and the first chest they showed: { id, from }.
local shown = {}
-- The donkeys whose saddled self is on its way: two presses make one porter.
local saddling = {}

-- Every porter with a way is kept under its id. An id is another after a restart: `on_came` says it anew, and the round
-- forgets those that lead nowhere.
local function key(id)
    return "porter/" .. id
end

local function apart(a, b)
    return math.max(math.abs(a.x - b.x), math.abs(a.y - b.y), math.abs(a.z - b.z))
end

local function same(a, b)
    return apart(a, b) == 0
end

local function is_chest(at)
    local block = blocks.get(at)
    return block ~= nil and string.match(block, "^[^%[]+") == CHEST
end

local function anybody_near(at)
    for _, player in players.all() do
        local there = players.position(player)
        if there and apart(there, at) <= NEAR_A_PLAYER then
            return true
        end
    end
    return false
end

-- How many of `item` can go from the one chest to the other now.
local function fits(way, item)
    local there = containers.count(way.from, item) or 0
    local room = containers.space(way.to, item) or 0
    return math.min(there, room, LOAD)
end

-- Something to carry, if both chests are read; they are asked for when they are not.
local function pick(id, way)
    local ready = true
    for _, at in { way.from, way.to } do
        if containers.count(at, SADDLE) == nil then
            containers.load(at)
            ready = false
        end
    end
    if not ready then
        return nil
    end
    local last = nil
    for _, item in containers.items(way.from) do
        if fits(way, item) > 0 then
            if item ~= stuck[id] then
                return item
            end
            last = item
        end
    end
    stuck[id] = nil
    return last
end

local function begin(id, at)
    local way = creatures.data(id)
    if not (way and way.from and way.to) or not anybody_near(at) then
        return
    end
    if (creatures.gauge(id, HUNGER) or 100) < HUNGRY then
        return
    end
    -- One that somebody took away: it waits for another to stand there.
    if not (is_chest(way.from) and is_chest(way.to)) then
        return
    end
    local item = pick(id, way)
    if item then
        work[id] = { deed = "fetch", item = item, rounds = 0 }
        creatures.request_deed(id, "fetch", { at = way.from })
    end
end

-- Each porter that does nothing looks for work; one whose deed was never told as over is let go.
local function round()
    local after = nil
    repeat
        local keys = storage.keys("porter/", after)
        for _, name in keys do
            after = name
            local id = tonumber(string.sub(name, #"porter/" + 1))
            local porter = id and creatures.get(id)
            if not porter or porter.kind ~= PORTER then
                storage.set(name, nil)
                if id then
                    work[id], stuck[id] = nil, nil
                end
            elseif work[id] then
                work[id].rounds += 1
                if work[id].rounds > PATIENCE then
                    work[id] = nil
                end
            else
                begin(id, porter.at)
            end
        end
    until #keys < 256
end

local function keep_going()
    if not timers.left("round") then
        timers.start("round", ROUND)
    end
end

creatures.on_came(function(event)
    if event.kind == PORTER and creatures.data(event.id) then
        storage.set(key(event.id), true)
        keep_going()
    end
end)

-- It is at the first chest, then at the second; or it could not go there, or was called away: the next round tries again.
creatures.on_deed(function(event)
    local at = work[event.id]
    if event.kind ~= PORTER or not at or event.deed ~= at.deed or event.phase == "began" then
        return
    end
    local way = creatures.data(event.id)
    if event.phase ~= "done" or not (way and way.from and way.to) then
        work[event.id] = nil
    elseif at.deed == "fetch" then
        work[event.id] = { deed = "deliver", item = at.item, rounds = 0 }
        creatures.request_deed(event.id, "deliver", { at = way.to })
    else
        -- Somebody may have been at the chests since.
        local count = fits(way, at.item)
        if count > 0 then
            transactions.open("carry/" .. event.id)
            containers.take(way.from, at.item, count)
            containers.give(way.to, at.item, count)
        else
            work[event.id] = nil
        end
    end
end)

transactions.on_ended(function(event)
    local kind, id = string.match(event.tag, "^(%a+)/(%d+)$")
    id = id and tonumber(id)
    if not id then
        return
    end
    if kind == "carry" then
        -- Stacks another mod keeps something on are left where they are: the next thing first.
        stuck[id] = if event.done then nil else work[id] and work[id].item
        work[id] = nil
        local porter = creatures.get(id)
        if event.done and porter then
            begin(id, porter.at)
        end
    elseif kind == "saddle" and not event.done then
        -- Nobody paid for this one, and the donkey it was to replace is still there.
        creatures.remove(id)
    end
end)

creatures.on_died(function(event)
    if event.kind == PORTER then
        storage.set(key(event.id), nil)
        work[event.id], stuck[event.id] = nil, nil
    end
end)

-- A saddle used on a donkey: the one that bears it stands there first, then the saddle is paid for and the donkey goes, at once
-- or not at all.
creatures.on_made(function(event)
    local player, donkey = string.match(event.tag or "", "^(%d+)/(%d+)$")
    player, donkey = tonumber(player or ""), tonumber(donkey or "")
    if not player or not donkey then
        return
    end
    saddling[donkey] = nil
    if not creatures.get(donkey) then
        creatures.remove(event.id)
        return
    end
    transactions.open("saddle/" .. event.id, player)
    items.take(player, SADDLE, 1)
    creatures.remove(donkey)
    creatures.set_data(event.id, { owner = player })
    creatures.set_trust(event.id, player, 100)
    players.tell(player, "It bears its load. Ring a bell at it, then at two chests.")
end)

-- No room for it there: the donkey may be saddled again.
server.on_refused(function(event)
    if event.command == "creatures.spawn" then
        table.clear(saddling)
    end
end)

creatures.add_use(DONKEY, SADDLE)
creatures.add_use(PORTER, BELL)
creatures.add_use(PORTER, nil)

creatures.on_used(function(event)
    if event.kind == DONKEY and event.item == SADDLE and not saddling[event.id] then
        saddling[event.id] = true
        creatures.spawn(PORTER, event.at, event.player .. "/" .. event.id)
    end
    if event.kind ~= PORTER then
        return
    end
    local way = creatures.data(event.id)
    local owner = way and way.owner
    if event.item == BELL then
        if owner and owner ~= event.player then
            players.tell(event.player, "It does not listen to you.")
            return
        end
        shown[event.player] = { id = event.id }
        work[event.id] = nil
        creatures.request_deed(event.id, "heed", event.player)
        players.tell(event.player, "It listens. Ring at the chest it takes from.")
    elseif not event.item then
        local at = work[event.id]
        if at then
            players.tell(event.player, "It carries " .. at.item .. ".")
        elseif way and way.from then
            players.tell(event.player, "It has nothing to carry.")
        else
            players.tell(event.player, "It waits to be shown two chests.")
        end
    end
end)

-- A chest somebody uses with the bell in hand is shown, not opened. The server asked first whether they may use it, so
-- nobody sends a porter to a chest an area keeps them from. What is decided here writes no data: a timer does.
blocks.on_using(function(event)
    if players.held(event.player) ~= BELL or string.match(event.block, "^[^%[]+") ~= CHEST then
        return
    end
    local way = shown[event.player]
    if not way then
        blocks.refuse("Ring at a donkey with a pack saddle first.")
    elseif not way.from then
        way.from = event.at
        blocks.refuse("It takes from here. Now the chest it carries to.")
    elseif same(way.from, event.at) then
        blocks.refuse("It takes from here already: another one.")
    elseif apart(way.from, event.at) > FAR then
        blocks.refuse("That is too far from the first.")
    else
        shown[event.player] = nil
        timers.start("way/" .. way.id, 0, { id = way.id, player = event.player, from = way.from, to = event.at })
        blocks.refuse("It carries here from now on.")
    end
end)

timers.on_fired(function(event)
    if event.name == "round" then
        round()
        -- Only while there is one to look after.
        if #storage.keys("porter/") > 0 then
            keep_going()
        end
        return
    end
    local way = event.value
    if not way or not creatures.get(way.id) then
        return
    end
    creatures.set_data(way.id, { owner = way.player, from = way.from, to = way.to })
    storage.set(key(way.id), true)
    keep_going()
end)

players.on_left(function(event)
    shown[event.player] = nil
end)
