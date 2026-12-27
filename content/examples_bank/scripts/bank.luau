-- Keeps an account for each player, and lets the scripts it names take from it: the other half of
-- the contract that `examples:kiosk` writes down.

local MAJOR = 1
local UNIT = "coin"
-- Only these may take from an account: any script can send a message.
local CLIENTS = { ["examples:kiosk"] = true }

local function account(player)
    return "account/" .. player
end

-- The last receipt of a client for a player: a client has one request at most waiting for each.
local function receipt(client, player)
    return "receipt/" .. client .. "/" .. player
end

local function whole(number, most)
    return type(number) == "number" and number % 1 == 0 and number >= 1 and number <= most
end

-- Whether the price was taken, and why not.
local function charge(client, request)
    if request.major ~= MAJOR then
        return false, "major"
    end
    if request.unit ~= UNIT then
        return false, "unit"
    end
    local kept = storage.get(receipt(client, request.player))
    if kept and kept.id == request.id then
        -- Asked again, the answer lost: the same outcome, and nothing taken twice.
        if kept.amount ~= request.amount then
            return false, "reused"
        end
        return kept.why == nil, kept.why
    end
    local balance = storage.get(account(request.player)) or 0
    local why = if balance < request.amount then "funds" else nil
    -- The receipt first: what cannot be written down is not taken.
    local written = { id = request.id, amount = request.amount, why = why }
    if not storage.set(receipt(client, request.player), written) then
        return false, "full"
    end
    if why then
        return false, why
    end
    storage.set(account(request.player), balance - request.amount)
    return true
end

-- Gives back what a request took. Written down even when it took nothing: a charge heard later is
-- refused.
local function cancel(client, request)
    local kept = storage.get(receipt(client, request.player))
    local paid = kept ~= nil and kept.id == request.id and kept.why == nil
    local written = { id = request.id, amount = request.amount, why = "cancelled" }
    if not storage.set(receipt(client, request.player), written) then
        return false
    end
    if paid then
        storage.set(account(request.player), (storage.get(account(request.player)) or 0) + kept.amount)
    end
    return true
end

mods.on_message(function(message)
    local request = message.value
    if not CLIENTS[message.sender] or type(request) ~= "table" then
        return
    end
    if not (type(request.player) == "number" and whole(request.id, 2 ^ 53)
        and whole(request.amount, 1000000))
    then
        return
    end
    local topic, ok, why
    if message.topic == "charge" then
        topic = "charged"
        ok, why = charge(message.sender, request)
    elseif message.topic == "cancel" and cancel(message.sender, request) then
        topic, ok = "cancelled", true
    else
        return
    end
    mods.send(message.sender, topic, {
        major = MAJOR,
        unit = UNIT,
        id = request.id,
        player = request.player,
        ok = ok,
        why = why,
    })
end)

commands.add("balance")
commands.add("deposit")
commands.on_typed(function(event)
    local key = account(event.player)
    local balance = storage.get(key) or 0
    if event.name == "balance" then
        players.tell(event.player, "Account: " .. balance .. " " .. UNIT)
        return
    end
    local amount = tonumber(event.args)
    if not whole(amount, 999) then
        players.tell(event.player, "/deposit 1 to 999")
        return
    end
    -- Written first: a full storage takes no coin.
    if not storage.set(key, balance + amount) then
        players.tell(event.player, "The bank is full.")
        return
    end
    transactions.open("deposit", event.player)
    items.take(event.player, "examples:coin", amount)
end)

transactions.on_ended(function(event)
    if not event.player then
        return
    end
    if event.done then
        players.tell(event.player, "Deposited.")
    else
        players.tell(event.player, "Nothing deposited: " .. (event.why or "refused"))
    end
end)
