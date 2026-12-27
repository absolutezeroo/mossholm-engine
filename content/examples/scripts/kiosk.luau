-- A sale paid from an account that another mod keeps: a contract between two mods, over
-- `mods.send`. Without that mod, or with one that counts otherwise, the kiosk takes coins in hand.
--
-- The contract "account", major 1. Every message names the player and the request (`id`):
--   charge     to the bank   { major, unit, id, player, amount }
--   charged    to the kiosk  { major, unit, id, player, ok, why }
--   cancel     to the bank   { major, unit, id, player, amount }  gives back what `id` took, and
--                                                                 never takes it after that
--   cancelled  to the kiosk  { major, unit, id, player, ok }
-- `why` is "major", "unit", "funds", "reused", "cancelled" or "full". Nothing is converted: a bank
-- that does not count in the unit asked refuses. One request at most waits for each player, kept in
-- `storage` until the bank says how it ended, so that nothing paid is forgotten.

local BANK = "examples_bank:bank"
local MAJOR = 1
-- Seconds the bank has to answer before the sale is called off.
local PATIENCE = 5
-- The units the bank refused, until the scripts are read again: the bank may have changed by then.
local refused = {}

local function key(player)
    return "kiosk/" .. player
end

-- The tag of the exchange that gives what a request paid for.
local function tag(waiting)
    return "account " .. waiting.id
end

local function send(topic, player, waiting)
    mods.send(BANK, topic, {
        major = MAJOR,
        unit = waiting.unit,
        id = waiting.id,
        player = player,
        amount = waiting.amount,
    })
end

-- Calls a request off, whatever became of it: asked again until the bank answers.
local function cancel(player, waiting)
    waiting.cancelling = true
    storage.set(key(player), waiting)
    timers.start(key(player), PATIENCE, player)
    send("cancel", player, waiting)
end

local function forget(player)
    storage.set(key(player), nil)
    timers.stop(key(player))
end

local function buy_in_hand(player, coins)
    transactions.open("coins", player)
    items.take(player, "examples:coin", coins)
    items.give(player, "examples:ticket", 1)
end

local function buy_from_account(player, amount, unit)
    if storage.get(key(player)) then
        players.tell(player, "The bank has not answered yet.")
        return
    end
    local id = (storage.get("kiosk/next") or 0) + 1
    local waiting = { id = id, unit = unit, amount = amount, cancelling = false }
    -- Remembered before it is asked: what is not remembered could never be called off.
    if not (storage.set("kiosk/next", id) and storage.set(key(player), waiting)
        and timers.start(key(player), PATIENCE, player))
    then
        forget(player)
        players.tell(player, "The kiosk is full.")
        return
    end
    send("charge", player, waiting)
end

blocks.on_used(function(event)
    local params = blocks.params(event.block)
    if not params then
        return
    end
    if mods.has(BANK) and not refused[params.unit] then
        buy_from_account(event.player, params.amount, params.unit)
    else
        buy_in_hand(event.player, params.coins)
    end
end)

mods.on_message(function(message)
    local reply = message.value
    if message.sender ~= BANK or type(reply) ~= "table" or reply.major ~= MAJOR then
        return
    end
    local player = reply.player
    if type(player) ~= "number" then
        return
    end
    local waiting = storage.get(key(player))
    -- An answer to a request that has ended is late: there is nothing left to do.
    if not waiting or waiting.id ~= reply.id then
        return
    end
    if message.topic == "cancelled" then
        forget(player)
        players.tell(player, "The sale is off: your account is as it was.")
    elseif message.topic ~= "charged" or waiting.cancelling then
        return
    elseif reply.ok then
        -- Forgotten only if the ticket is given: the storage and the timer follow the exchange.
        transactions.open(tag(waiting), player)
        items.give(player, "examples:ticket", 1)
        forget(player)
    else
        forget(player)
        if reply.why == "unit" or reply.why == "major" then
            refused[waiting.unit] = true
            players.tell(player, "This bank does not count in " .. waiting.unit .. ": pay with coins.")
        elseif reply.why == "funds" then
            players.tell(player, "Not enough on your account.")
        else
            players.tell(player, "The bank refused.")
        end
    end
end)

-- No answer in time, or none to the call to cancel.
timers.on_fired(function(event)
    local player = event.value
    local waiting = storage.get(key(player))
    if waiting then
        cancel(player, waiting)
    end
end)

transactions.on_ended(function(event)
    local player = event.player
    if not player then
        return
    end
    if event.done then
        players.tell(player, "Here is your ticket.")
        return
    end
    players.tell(player, "No sale: " .. (event.why or "refused"))
    -- The bank took its price for a ticket that was not given.
    local waiting = storage.get(key(player))
    if waiting and tag(waiting) == event.tag then
        cancel(player, waiting)
    end
end)
