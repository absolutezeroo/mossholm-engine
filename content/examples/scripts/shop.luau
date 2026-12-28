-- Stalls that ask how many tickets, and sell them in an exchange made whole or not at all
-- (`transactions`): a player with too few coins, or no room for the tickets, loses nothing, and
-- nothing is counted or told to the ledger.
--
-- The screens are `screens/stall.ron` and `screens/booth.ron`. Their `confirms` has the server take
-- each press once, and only of the price the player read: nothing here guards against two clicks.

-- The tickets there are, all stalls together, until `/restock`.
local STOCK = 20
local CHOICES = { "one", "five", "ten" }
local COUNTS = { one = 1, five = 5, ten = 10 }
local SCREENS = { ["examples:stall"] = true, ["examples:booth"] = true }

-- The stall each player is at: its screen, and what a ticket costs there.
local stalls = {}

local function left()
    return storage.get("left") or STOCK
end

-- Tells the screen of `player`, where `quantity` is chosen, what can be bought and for how much.
local function show(player, stall, quantity)
    local tickets = left()
    for _, choice in CHOICES do
        if COUNTS[choice] > tickets then
            screens.refuse_option(player, stall.screen, "quantity", choice, "sold_out")
        else
            screens.allow_option(player, stall.screen, "quantity", choice)
        end
    end
    local price = stall.price * COUNTS[quantity]
    screens.set_number(player, stall.screen, "left", tickets)
    screens.set_flag(player, stall.screen, "short", items.count(player, "examples:coin") < price)
    -- Set again even when it is the same: "Buy" waits for it after each choice and each sale.
    screens.set_number(player, stall.screen, "price", price)
end

local function refresh(player)
    local stall = stalls[player]
    local quantity = stall and screens.input(player, stall.screen, "quantity")
    if quantity then
        show(player, stall, quantity)
    else
        stalls[player] = nil
    end
end

-- Has the others at a stall told what is left, a player an event: an event asks 64 commands at
-- most, and there may be any number of players.
local function refresh_later(but)
    for player in stalls do
        if player ~= but then
            timers.start("stall/" .. player, 0, player)
        end
    end
end

timers.on_fired(function(event)
    refresh(event.value)
end)

blocks.on_used(function(event)
    local params = blocks.params(event.block)
    if not params then
        return
    end
    local stall = { screen = params.screen, price = params.price }
    stalls[event.player] = stall
    screens.open(event.player, stall.screen)
    -- What a screen opens with: it is not open yet for `screens.input` to say.
    show(event.player, stall, "one")
end)

screens.on_entered(function(event)
    if not SCREENS[event.screen] then
        return
    end
    if stalls[event.player] then
        refresh(event.player)
    else
        screens.close(event.player, event.screen)
    end
end)

screens.on_pressed(function(event)
    local player = event.player
    if not SCREENS[event.screen] then
        return
    end
    local stall = stalls[player]
    if not stall then
        -- Opened before the scripts were read again, as above: nothing says what it sells.
        screens.close(player, event.screen)
        return
    end
    local count = COUNTS[event.inputs.quantity]
    -- Another player may have had the last ones since the price was read.
    if count > left() then
        refresh(player)
        return
    end
    local price = stall.price * count
    transactions.open("tickets", player)
    items.take(player, "examples:coin", price)
    items.give(player, "examples:ticket", count)
    -- These follow the exchange: taken back, or not sent, if it is not made.
    storage.set("left", left() - count)
    storage.set("sold", (storage.get("sold") or 0) + count)
    mods.send("examples:ledger", "sold", price)
end)

-- Success is shown once it is confirmed, never before.
transactions.on_ended(function(event)
    if event.player then
        if event.done then
            players.tell(event.player, "Here you are.")
        else
            players.tell(event.player, "No sale: " .. (event.why or "refused"))
        end
    end
    if event.player then
        refresh(event.player)
    end
    if event.done then
        refresh_later(event.player)
    end
end)

screens.on_closed(function(event)
    if SCREENS[event.screen] then
        stalls[event.player] = nil
    end
end)

players.on_left(function(event)
    stalls[event.player] = nil
end)

commands.add("restock")
commands.on_typed(function(event)
    if not event.admin then
        players.tell(event.player, "Only an administrator fills the stalls.")
        return
    end
    storage.set("left", STOCK)
    refresh_later(nil)
end)
