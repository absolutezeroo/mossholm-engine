-- A lock: what a player places is theirs, and opens for them or for who holds a key cut for it.
-- No component of the engine does this. The blocks' own files close the other ways in: a push
-- leaves them where they are, no signal opens the door, nothing holds it from below, and the box
-- lets no machine reach its stacks by its sides.
local KEY = "examples:key"

-- The admins whom every lock lets pass, until they say otherwise, leave, or the scripts reload.
local passing = {}

-- What a lock is kept under: the first cell of its block, the same for both halves of a door, and its realm, or the lock of a
-- box would be that of whatever is at the same numbers elsewhere. The main realm has no number.
local function place_of(at)
    local first = blocks.origin(at) or at
    local realm = if first.realm then `{first.realm}/` else ""
    return `lock/{realm}{first.x},{first.y},{first.z}`
end

local function lock_of(at, block)
    return if block and blocks.params(block) then storage.get(place_of(at)) else nil
end

local function owns(player, lock)
    return lock.owner == player or passing[player] == true
end

local function has_key(player, lock)
    local slot = players.slot(player)
    local cut = if slot and players.held(player) == KEY then items.data(player, slot) else nil
    return cut ~= nil and cut.lock == lock.number
end

-- Each block placed is a lock of its own: a key cut for the one before it opens it no more.
blocks.on_placed(function(event)
    if not blocks.params(event.block) then
        return
    end
    local place = place_of(event.origin)
    -- First what may be left of a block whose going was not told: a full storage still forgets.
    storage.set(place, nil)
    local number = (storage.get("locks") or 0) + 1
    local kept = storage.set("locks", number)
        and storage.set(place, { owner = event.player, number = number })
    if not kept then
        players.tell(event.player, "No room for one more lock: anybody may open this.")
    end
end)

-- Gone, whatever took it. One placed there since is a lock again: it is left alone.
blocks.on_changed(function(event)
    local now = blocks.get(event.origin)
    if blocks.params(event.block) or now and blocks.params(now) then
        return
    end
    storage.set(place_of(event.origin), nil)
end)

-- Asked before anything is done. A script that fails here refuses everything it is asked about,
-- so a fault opens no lock.
blocks.on_using(function(event)
    local lock = lock_of(event.at, event.block)
    if lock and not owns(event.player, lock) and not has_key(event.player, lock) then
        blocks.refuse("It is locked.")
    end
end)

-- A key opens: it does not give the right to take the block away.
blocks.on_breaking(function(event)
    local lock = lock_of(event.at, event.block)
    if lock and not owns(event.player, lock) then
        blocks.refuse("It is not yours.")
    end
end)

-- Asked again at each move, so that a box left open is closed to who puts the key down.
containers.on_putting(function(event)
    local lock = lock_of(event.at, blocks.get(event.at))
    if not lock or owns(event.player, lock) then
        return
    end
    if not has_key(event.player, lock) then
        containers.refuse("It is locked.")
    elseif event.item == KEY then
        containers.refuse("The key would be locked in.")
    end
end)

containers.on_taking(function(event)
    local lock = lock_of(event.at, blocks.get(event.at))
    if lock and not owns(event.player, lock) and not has_key(event.player, lock) then
        containers.refuse("It is locked.")
    end
end)

-- The owner uses it with new keys in hand: the whole stack is cut for it.
blocks.on_used(function(event)
    local lock = lock_of(event.origin, event.block)
    local slot = players.slot(event.player)
    if not lock or not slot or lock.owner ~= event.player then
        return
    end
    if players.held(event.player) ~= KEY or items.data(event.player, slot) then
        return
    end
    items.set_data(event.player, slot, { lock = lock.number })
    items.set_label(event.player, slot, { { "examples.key.opens", lock.number } })
    players.tell(event.player, "The key in your hand opens it now.")
end)

-- For the locks of who will not come back.
commands.add("locks")
commands.on_typed(function(event)
    if not event.admin then
        players.tell(event.player, "Only an admin may pass every lock.")
        return
    end
    passing[event.player] = if passing[event.player] then nil else true
    local text = if passing[event.player] then "Every lock lets you pass." else "Locks hold you again."
    players.tell(event.player, text)
end)

players.on_left(function(event)
    passing[event.player] = nil
end)
