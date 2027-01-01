-- Offers that everyone at the market reads in one list (`lists`): filled once, told row by row to whoever
-- looks, however many they are. What a player bought is a list for that player alone, what the members of the
-- club bought one for them alone: the server shows a list to nobody else, whatever this script asks.
--
-- The screens are `screens/market.ron` (rows) and `screens/gallery.ron` (pictures). An offer is a row, and
-- `confirms` has the server take each press once, for the row as the player read it.

local MARKET, GALLERY = "examples:market", "examples:gallery"
-- The rows are shown from a source, which is of one list of one screen: the same offers have two.
local OFFERS = { [MARKET] = "offers", [GALLERY] = "pictures" }
local CLUB = "club"
-- How many of the last things bought the club shows, and how many players it takes.
local NEWS, MEMBERS = 20, 100

local SELLERS = { "Ada", "Bram", "Cleo", "Dagny", "Edda" }
local WARES = {
    { name = "key", item = "examples:key", price = 4, stock = 12 },
    { name = "ring", item = "examples:ring", price = 40, stock = 1 },
    { name = "charm", item = "examples:charm", price = 25, stock = 2 },
    { name = "ticket", item = "examples:ticket", price = 3, stock = 50 },
    { name = "strongbox", item = "examples:strongbox", price = 18, stock = 4 },
    { name = "door", item = "examples:iron_door", price = 15, stock = 6 },
    { name = "post", item = "examples:post", price = 2, stock = 99 },
    { name = "cable", item = "examples:cable", price = 1, stock = 99 },
}

-- Each seller has every ware, each at a price of their own.
local offers, by_id = {}, {}
for number, seller in SELLERS do
    for _, ware in WARES do
        local offer = {
            id = ware.name .. "/" .. seller,
            item = ware.item,
            seller = seller,
            price = ware.price + number - 1,
            stock = ware.stock,
        }
        table.insert(offers, offer)
        by_id[offer.id] = offer
    end
end

-- What is kept: how many of each offer are sold, who is of the club, and what each player bought.
local function sold()
    return storage.get("market/sold") or {}
end

local function members()
    return storage.get("market/club") or {}
end

local function bought(player)
    return storage.get("market/bought/" .. player) or {}
end

local function row(offer, count)
    local left = offer.stock - count
    return {
        id = offer.id,
        ware = offer.item,
        seller = offer.seller,
        price = offer.price,
        left = left,
        refused = left == 0 and "sold_out",
    }
end

local function tell_offers(which)
    local count, rows = sold(), {}
    for _, offer in which do
        table.insert(rows, row(offer, count[offer.id] or 0))
    end
    for _, source in OFFERS do
        lists.set(source, rows)
    end
end

-- Rows are not saved: they are made from the storage, once, by the first who comes after a start or a reload.
local filled = false
-- Who has a list of what they bought, and how many things the club was told of.
local own, news = {}, 0

local function fill()
    if filled then
        return
    end
    filled = true
    for screen, source in OFFERS do
        lists.create(source, screen, "offers")
    end
    lists.create(CLUB, MARKET, "club", members())
    tell_offers(offers)
end

local function own_list(player)
    return "bought/" .. player
end

local function show_own(player)
    own[player] = true
    lists.create(own_list(player), MARKET, "bought", { player })
    local rows = {}
    for item, count in bought(player) do
        table.insert(rows, { id = item, ware = item, count = count })
    end
    if #rows > 0 then
        lists.set(own_list(player), rows)
    end
    screens.show_list(player, MARKET, "bought", own_list(player))
end

local function forget_own(player)
    if own[player] then
        own[player] = nil
        lists.drop(own_list(player))
    end
end

local function is_member(player)
    return table.find(members(), player) ~= nil
end

local function show_club(player)
    local member = is_member(player)
    screens.set_flag(player, MARKET, "member", member)
    screens.set_flag(player, MARKET, "guest", not member)
    if member then
        screens.show_list(player, MARKET, "club", CLUB)
    end
end

blocks.on_used(function(event)
    local params = blocks.params(event.block)
    if not params then
        return
    end
    fill()
    local player, screen = event.player, params.screen
    screens.open(player, screen)
    screens.show_list(player, screen, "offers", OFFERS[screen])
    if screen == MARKET then
        show_own(player)
        show_club(player)
    end
end)

local function join(player)
    local all = members()
    if table.find(all, player) then
        return
    end
    if #all >= MEMBERS then
        players.tell(player, "The club is full.")
        return
    end
    table.insert(all, player)
    storage.set("market/club", all)
    -- First allowed, then shown: the other way round, the server refuses.
    lists.allow(CLUB, player)
    show_club(player)
end

local function leave(player)
    local all = members()
    local at = table.find(all, player)
    if at then
        table.remove(all, at)
        storage.set("market/club", all)
        -- The list is empty in that player's screen from now on.
        lists.forbid(CLUB, player)
    end
    show_club(player)
end

local function buy(player, offer)
    local count = sold()
    local before = count[offer.id] or 0
    -- Two players may press for the last one in the same tick: the second is told so here.
    if before >= offer.stock then
        players.tell(player, "Somebody else had the last one.")
        return
    end
    transactions.open(offer.id, player)
    items.take(player, "examples:coin", offer.price)
    items.give(player, offer.item, 1)
    -- These follow the exchange: taken back if it is not made.
    count[offer.id] = before + 1
    storage.set("market/sold", count)
    local things = bought(player)
    things[offer.item] = (things[offer.item] or 0) + 1
    storage.set("market/bought/" .. player, things)
end

screens.on_pressed(function(event)
    if not OFFERS[event.screen] then
        return
    end
    fill()
    if event.action == "join" then
        join(event.player)
    elseif event.action == "leave" then
        leave(event.player)
    else
        buy(event.player, by_id[event.inputs.offer])
    end
end)

-- The rows change once the sale is made, never before.
transactions.on_ended(function(event)
    local player, offer = event.player, by_id[event.tag]
    if not player or not offer then
        return
    end
    if not event.done then
        players.tell(player, "No sale: " .. (event.why or "refused"))
        return
    end
    -- Heard once it is sold: the press of the button says nothing of what comes of it.
    local at = players.position(player)
    if at then
        sounds.play("mossholm:item_taken", at)
    end
    tell_offers({ offer })
    if own[player] then
        local count = bought(player)[offer.item]
        lists.set(own_list(player), { { id = offer.item, ware = offer.item, count = count } })
    end
    if is_member(player) then
        news += 1
        lists.set(CLUB, { { id = "news-" .. news, who = "Player " .. player, ware = offer.item } })
        if news > NEWS then
            lists.remove(CLUB, { "news-" .. (news - NEWS) })
        end
    end
end)

screens.on_closed(function(event)
    if event.screen == MARKET then
        forget_own(event.player)
    end
end)

players.on_left(function(event)
    forget_own(event.player)
end)

commands.add("refill")
commands.on_typed(function(event)
    if not event.admin then
        players.tell(event.player, "Only an administrator fills the market.")
        return
    end
    storage.set("market/sold", nil)
    if filled then
        tell_offers(offers)
    end
end)
