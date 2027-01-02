//! Screens that commit a player to what it reads, end to end: the ticket stall of `content/examples`, with two
//! clients and its last ticket, a confirmation of which nothing is a sale, then lists that a script fills, up to the
//! market of `content/examples`.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::screens::{ScreenDef, ScreenDefs};
use game_protocol::{
    ClientIntent, Edit, InputAnswer, InputValue, RowNumber, RowSays, ScreenValue, UiToClient,
};
use game_server::{Inventory, PackScreens, PackScript, insert_scripts};
use game_sim::Tick;
use game_voxel::{BlockId, BlockPos};

use crate::support::{Guest, Net, Received, send, server_block};

/// The place of the one action of these screens.
const BUY: u8 = 0;

/// What the client was told of its screens, without its inventory.
fn told(app: &App) -> Vec<UiToClient> {
    let ui = &app.world().resource::<Received>().ui;
    let of_screens = |message: &&UiToClient| {
        matches!(
            message,
            UiToClient::OpenScreen { .. }
                | UiToClient::ScreenValue { .. }
                | UiToClient::ScreenInput { .. }
                | UiToClient::ScreenOption { .. }
                | UiToClient::ScreenOffer { .. }
        )
    };
    ui.iter().filter(of_screens).cloned().collect()
}

/// What the first action commits to, as last told; `None` if nothing.
fn offered(app: &App) -> Option<u32> {
    let told = told(app);
    let last = told.iter().rev().find_map(|message| match message {
        UiToClient::ScreenOffer {
            action: BUY, offer, ..
        } => Some(*offer),
        _ => None,
    });
    last.flatten()
}

/// Whether the client reads that the first option is refused, and for the first reason.
fn reads_why(app: &App) -> bool {
    let told = told(app);
    let last = told.iter().rev().find_map(|message| match message {
        UiToClient::ScreenOption {
            input: 0,
            option: 0,
            refused,
            ..
        } => Some(*refused),
        _ => None,
    });
    last.flatten() == Some(0)
}

/// How many of each of `items` each player has, the players in no order.
fn held(net: &mut Net, items: [&str; 2]) -> Vec<[u32; 2]> {
    let world = net.server.world_mut();
    let mut players = world.query::<&Inventory>();
    let mut held: Vec<_> = (players.iter(world))
        .map(|inventory| {
            items.map(|item| {
                (inventory.iter())
                    .filter(|(_, stack)| stack.name == item)
                    .map(|(_, stack)| u32::from(stack.quantity.get()))
                    .sum()
            })
        })
        .collect();
    held.sort_unstable();
    held
}

fn definition(source: &str) -> ScreenDef {
    ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str(source)
        .unwrap()
}

/// Gives the server the script `name` and the screens it opens, each with its file.
fn run(net: &mut Net, name: &str, source: String, screens: &[(&str, &str)]) {
    let defs = (screens.iter()).map(|(screen, file)| ((*screen).to_owned(), definition(file)));
    net.server.insert_resource(PackScreens {
        defs: ScreenDefs::new(defs.collect()),
        inventory: None,
    });
    let script = PackScript {
        name: name.to_owned(),
        source,
        data_version: 0,
        realms: false,
    };
    insert_scripts(&mut net.server, &[script], &[]);
}

/// Two solid blocks both players reach: they stand where players come in.
fn two_blocks(net: &mut Net) -> [BlockPos; 2] {
    let (_, feet) = net.server_players()[0];
    let under = feet.0.block();
    let cells = [1, -1].map(|east| BlockPos::new(under.x + east, under.y - 1, under.z));
    net.step_until(|net| {
        let solid = |&cell| server_block(net, cell).is_some_and(|block| block != BlockId::AIR);
        cells.iter().all(solid)
    });
    cells
}

fn break_block(net: &Net, block: BlockPos) -> ClientIntent {
    ClientIntent::EditRequest {
        seq: 0,
        tick: net.server.world().resource::<Tick>().0,
        edit: Edit::Break { block },
    }
}

/// The stall's own script and screen file, run by the server of `net` with `stock` tickets: the names of what stands for
/// the coins and for the tickets.
///
/// A broken block stands for a used stall, and gives who breaks it `coins`: the blocks and items of `examples` are not in
/// this world. A ticket costs three.
fn run_stall(net: &mut Net, stock: u32, coins: u32) -> [String; 2] {
    let shipped = game_content::test_support::shipped();
    let mut stacks =
        (shipped.items.iter()).filter(|(_, item)| u32::from(item.max_stack) >= coins.max(8));
    let mut name = || stacks.next().unwrap().1.name.clone();
    let (coin, ticket) = (name(), name());
    let stands_in = format!(
        r#"local engine = blocks
        local blocks = {{
            on_used = function(heard)
                engine.on_broken(function(event)
                    items.give(event.player, "{coin}", {coins})
                    heard(event)
                end)
            end,
            params = function()
                return {{ screen = "examples:stall", price = 3 }}
            end,
        }}
        "#
    );
    let shop = include_str!("../../../../content/examples/scripts/shop.luau");
    let shipped_stock = "local STOCK = 20";
    assert!(shop.contains(shipped_stock));
    let shop = (shop.replace(shipped_stock, &format!("local STOCK = {stock}")))
        .replace("examples:coin", &coin)
        .replace("examples:ticket", &ticket);
    let file = include_str!("../../../../content/examples/screens/stall.ron");
    let source = stands_in + &shop;
    run(net, "examples:shop", source, &[("examples:stall", file)]);
    [coin, ticket]
}

/// Buys at the price the client was last told.
fn press(app: &App) -> ClientIntent {
    ClientIntent::ScreenConfirm {
        session: 1,
        action: BUY,
        offer: offered(app).unwrap(),
    }
}

/// Coins and tickets for three sales: only the offer keeps the second click from being the second sale.
#[test]
fn two_clicks_are_one_sale() {
    let mut net = Net::new();
    net.own_player();
    let [coin, ticket] = run_stall(&mut net, 3, 9);
    let [block, _] = two_blocks(&mut net);
    let client = net.client_entity;
    let asked = break_block(&net, block);
    send(&mut net.client, client, asked);
    net.step_until(|net| offered(&net.client).is_some());
    let read = offered(&net.client);
    let pressed = press(&net.client);
    for _ in 0..2 {
        send(&mut net.client, client, pressed.clone());
    }
    net.step_until(|net| offered(&net.client).is_some_and(|now| Some(now) != read));
    // Nor does the same press, sent again later.
    send(&mut net.client, client, pressed);
    net.steps(30);
    assert_eq!(held(&mut net, [&coin, &ticket]), [[6, 1]]);
    // Pressed for what it reads now, it buys again.
    let again = press(&net.client);
    send(&mut net.client, client, again);
    net.step_until(|net| held(net, [&coin, &ticket]) == [[3, 2]]);
}

/// Both players read the price of the last ticket, and both press twice: one pays once and has it, the other keeps its
/// coins and reads why.
#[test]
fn the_last_ticket_is_sold_once_and_the_other_player_keeps_its_coins() {
    let mut net = Net::new();
    net.own_player();
    let mut guest = Guest::join(&mut net);
    let [coin, ticket] = run_stall(&mut net, 1, 5);
    let [first, second] = two_blocks(&mut net);
    guest.step_until(&mut net, "the second player has the land", |_, guest| {
        let received = guest.app.world().resource::<Received>();
        received.held.contains(&second.chunk())
    });
    let client = net.client_entity;
    let asked = break_block(&net, first);
    send(&mut net.client, client, asked);
    send(&mut guest.app, guest.entity, break_block(&net, second));
    guest.step_until(&mut net, "both read the price", |net, guest| {
        offered(&net.client).is_some() && offered(&guest.app).is_some()
    });
    assert_eq!(held(&mut net, [&coin, &ticket]), [[5, 0], [5, 0]]);

    let (own, other) = (press(&net.client), press(&guest.app));
    for _ in 0..2 {
        send(&mut net.client, client, own.clone());
        send(&mut guest.app, guest.entity, other.clone());
    }
    guest.step_until(&mut net, "both read that none is left", |net, guest| {
        reads_why(&net.client) && reads_why(&guest.app)
    });
    for _ in 0..30 {
        guest.step(&mut net);
    }
    assert_eq!(held(&mut net, [&coin, &ticket]), [[2, 1], [5, 0]]);
    // Nothing more can be agreed to: the choice made is refused.
    assert_eq!((offered(&net.client), offered(&guest.app)), (None, None));
}

/// A way to take, then a promise: no price, no item. The script hears of the choice and of one press, with what was
/// chosen as it was pressed, and says by what it breaks what it heard.
#[test]
fn a_confirmation_is_of_anything_and_is_heard_once() {
    let source = r#"
        local presses = 0
        blocks.on_broken(function(event)
            storage.set("at", event.at)
            screens.open(event.player, "ns:gate")
            screens.refuse_option(event.player, "ns:gate", "way", "back", "shut")
        end)
        screens.on_entered(function(event)
            assert(event.name == "way" and event.value == "right")
            assert(screens.input(event.player, "ns:gate", "way") == "right")
        end)
        screens.on_pressed(function(event)
            assert(event.action == "leave" and event.inputs.way == "right")
            presses += 1
            -- The client is told which press was heard last.
            screens.set_input(event.player, "ns:gate", "way", if presses == 1 then "left" else "back")
            local at = storage.get("at")
            blocks.set({ x = at.x - 2, y = at.y, z = at.z }, "mossholm:air")
        end)
    "#;
    let file = r#"(
        actions: ["leave"],
        inputs: [(name: "way", kind: Choice(options: ["left", "right", "back"]), reasons: ["shut"])],
        confirms: [(action: "leave", of: ["way"])],
    )"#;
    let mut net = Net::new();
    net.own_player();
    run(&mut net, "ns:test", source.to_owned(), &[("ns:gate", file)]);
    let [first, second] = two_blocks(&mut net);
    let client = net.client_entity;
    let ask = |net: &mut Net, intent| send(&mut net.client, client, intent);
    let answers = |net: &Net| -> Vec<(InputValue, Option<InputAnswer>)> {
        (told(&net.client).into_iter())
            .filter_map(|message| match message {
                UiToClient::ScreenInput { now, answer, .. } => Some((now, answer)),
                _ => None,
            })
            .collect()
    };
    let choose = |option| ClientIntent::ScreenInput {
        session: 1,
        input: 0,
        value: InputValue::Choice(option),
    };
    let asked = break_block(&net, first);
    ask(&mut net, asked);
    net.step_until(|net| offered(&net.client).is_some());
    let before = offered(&net.client).unwrap();

    // One refused by the script, then one that may be made: another offer stands for it.
    ask(&mut net, choose(2));
    ask(&mut net, choose(1));
    net.step_until(|net| {
        answers(net).len() == 2 && offered(&net.client).is_some_and(|now| now != before)
    });
    let (left, right) = (InputValue::Choice(0), InputValue::Choice(1));
    assert_eq!(
        answers(&net),
        [
            (left.clone(), Some(InputAnswer::NotAllowed)),
            (right, Some(InputAnswer::Accepted)),
        ]
    );
    let now = offered(&net.client).unwrap();
    let press = |offer| ClientIntent::ScreenConfirm {
        session: 1,
        action: BUY,
        offer,
    };
    // Of what it read before, by the other intent, then twice of what it reads.
    ask(&mut net, press(before));
    ask(
        &mut net,
        ClientIntent::ScreenAction {
            session: 1,
            action: BUY,
        },
    );
    ask(&mut net, press(now));
    ask(&mut net, press(now));
    net.step_until(|net| server_block(net, second) == Some(BlockId::AIR));
    net.steps(30);
    // What the script set at the first press: it heard no other.
    assert_eq!(answers(&net).last(), Some(&(left, None)));
}

/// The rows of a list as the client puts them together.
fn told_rows(app: &App, of: u8) -> BTreeMap<u64, RowSays> {
    let mut held = BTreeMap::new();
    for message in &app.world().resource::<Received>().ui {
        match message {
            UiToClient::ListShown { list, .. } if *list == of => held.clear(),
            UiToClient::ListRows { list, rows, .. } if *list == of => {
                for row in rows.read().unwrap() {
                    held.insert(row.number.0, row.says);
                }
            }
            UiToClient::ListGone { list, rows, .. } if *list == of => {
                for row in rows.as_slice() {
                    held.remove(&row.0);
                }
            }
            _ => {}
        }
    }
    held
}

/// Why each row of a list is refused, and the numbers it says.
fn rows_of(app: &App, of: u8) -> BTreeMap<u64, (Option<u8>, Vec<i32>)> {
    let numbers = |says: &RowSays| {
        let columns = says.columns.as_slice().iter();
        let numbers = columns.filter_map(|value| match value {
            ScreenValue::Number(number) => Some(*number),
            _ => None,
        });
        numbers.collect()
    };
    let told = told_rows(app, of);
    (told.iter())
        .map(|(number, says)| (*number, (says.refused, numbers(says))))
        .collect()
}

/// Whether the client was told anything at all of a list.
fn heard_of(app: &App, of: u8) -> bool {
    let ui = &app.world().resource::<Received>().ui;
    ui.iter().any(|message| match message {
        UiToClient::ListShown { list, .. }
        | UiToClient::ListRows { list, .. }
        | UiToClient::ListGone { list, .. } => *list == of,
        _ => false,
    })
}

/// Two players read one list, and press for the same last ware in the same tick: one sale, which both read. Each has a
/// second list of its own, of which the other is told nothing.
#[test]
fn a_list_filled_once_is_read_by_all_and_its_last_ware_sold_once() {
    let source = r#"
        local SCREEN = "ns:market"
        local filled, sold = false, {}
        blocks.on_broken(function(event)
            if not filled then
                filled = true
                local rows = {}
                for at = 1, 40 do
                    rows[at] = { id = "ware-" .. at, price = at, by = 0 }
                end
                lists.create("wares", SCREEN, "offers")
                lists.set("wares", rows)
            end
            local mine = "mine-" .. event.player
            lists.create(mine, SCREEN, "mine", { event.player })
            lists.set(mine, { { id = "own", price = event.player } })
            screens.open(event.player, SCREEN)
            screens.show_list(event.player, SCREEN, "offers", "wares")
            screens.show_list(event.player, SCREEN, "mine", mine)
        end)
        screens.on_entered(function(event)
            assert(event.name == "offer" and event.value == "ware-7")
            assert(screens.input(event.player, SCREEN, "offer") == "ware-7")
        end)
        screens.on_pressed(function(event)
            local id = event.inputs.offer
            assert(id == "ware-7")
            if sold[id] then
                return
            end
            sold[id] = true
            lists.set("wares", { { id = id, price = 7, by = event.player, refused = "sold_out" } })
        end)
    "#;
    let file = r#"(
        actions: ["buy"],
        lists: [
            (
                name: "offers",
                columns: [
                    (name: "price", kind: Number(min: 0, max: 99)),
                    (name: "by", kind: Number(min: 0, max: 9999)),
                ],
                reasons: ["sold_out"],
            ),
            (name: "mine", columns: [(name: "price", kind: Number(min: 0, max: 9999))]),
        ],
        inputs: [(name: "offer", kind: Row(of: "offers"))],
        confirms: [(action: "buy", of: ["offer"])],
    )"#;
    let mut net = Net::new();
    net.own_player();
    let mut guest = Guest::join(&mut net);
    run(
        &mut net,
        "ns:test",
        source.to_owned(),
        &[("ns:market", file)],
    );
    let [first, second] = two_blocks(&mut net);
    guest.step_until(&mut net, "the second player has the land", |_, guest| {
        let received = guest.app.world().resource::<Received>();
        received.held.contains(&second.chunk())
    });
    let client = net.client_entity;
    let asked = break_block(&net, first);
    send(&mut net.client, client, asked);
    send(&mut guest.app, guest.entity, break_block(&net, second));
    let whole = |app: &App| rows_of(app, 0).len() == 40 && rows_of(app, 1).len() == 1;
    guest.step_until(&mut net, "both have the lists", |net, guest| {
        whole(&net.client) && whole(&guest.app)
    });
    assert_eq!(rows_of(&net.client, 0), rows_of(&guest.app, 0));
    assert_ne!(rows_of(&net.client, 1), rows_of(&guest.app, 1));
    assert_eq!((offered(&net.client), offered(&guest.app)), (None, None));

    let offers = rows_of(&net.client, 0);
    let (&row, says) = offers.iter().nth(6).unwrap();
    assert_eq!(*says, (None, vec![7, 0]), "in the order they were given");
    let choice = ClientIntent::ScreenInput {
        session: 1,
        input: 0,
        value: InputValue::Row(Some(RowNumber(row))),
    };
    send(&mut net.client, client, choice.clone());
    send(&mut guest.app, guest.entity, choice);
    guest.step_until(&mut net, "both may buy it", |net, guest| {
        offered(&net.client).is_some() && offered(&guest.app).is_some()
    });
    let (own, other) = (press(&net.client), press(&guest.app));
    send(&mut net.client, client, own);
    send(&mut guest.app, guest.entity, other);
    let sold = |app: &App| rows_of(app, 0)[&row].0 == Some(0);
    guest.step_until(&mut net, "both read that it is sold", |net, guest| {
        sold(&net.client) && sold(&guest.app)
    });
    let after = rows_of(&net.client, 0);
    assert_ne!(after[&row].1, [7, 0], "someone has it");
    for _ in 0..30 {
        guest.step(&mut net);
    }
    assert_eq!(rows_of(&net.client, 0), after);
    assert_eq!(rows_of(&guest.app, 0), after);
    assert_eq!(after.len(), 40);
    assert_eq!((offered(&net.client), offered(&guest.app)), (None, None));
}

/// The places of the market's lists in its screen.
const OFFERS: u8 = 0;
const BOUGHT: u8 = 1;
const CLUB: u8 = 2;
/// The place of the action that makes a player one of the club.
const JOIN: u8 = 1;

/// The market's own script and screens, run by the server of `net`: the names of what stands for the coins and for the
/// rings.
///
/// As for the stall, a broken block stands for one used, and gives `coins`. The first to break one is at the first of
/// `screens`, the next at the second.
fn run_market(net: &mut Net, screens: [&str; 2], coins: u32) -> [String; 2] {
    let market = include_str!("../../../../content/examples/scripts/market.luau");
    let shipped = game_content::test_support::shipped();
    let stacks = (shipped.items.iter()).filter(|(_, item)| u32::from(item.max_stack) >= coins);
    let mut names = stacks.map(|(_, item)| item.name.clone());
    let [coin, ring] = [(); 2].map(|()| names.next().unwrap());
    let mut market = (market.replace("\"examples:coin\"", &format!("\"{coin}\"")))
        .replace("\"examples:ring\"", &format!("\"{ring}\""));
    for ware in [
        "key",
        "charm",
        "ticket",
        "strongbox",
        "iron_door",
        "post",
        "cable",
    ] {
        let shipped = format!("\"examples:{ware}\"");
        assert!(market.contains(&shipped), "{ware}");
        market = market.replace(&shipped, &format!("\"{}\"", names.next().unwrap()));
    }
    let [first, second] = screens;
    let stands_in = format!(
        r#"local engine = blocks
        local uses = 0
        local blocks = {{
            on_used = function(heard)
                engine.on_broken(function(event)
                    items.give(event.player, "{coin}", {coins})
                    uses += 1
                    heard(event)
                end)
            end,
            params = function()
                return {{ screen = if uses == 1 then "{first}" else "{second}" }}
            end,
        }}
        "#
    );
    let files = [
        (
            "examples:market",
            include_str!("../../../../content/examples/screens/market.ron"),
        ),
        (
            "examples:gallery",
            include_str!("../../../../content/examples/screens/gallery.ron"),
        ),
    ];
    run(net, "examples:market", stands_in + &market, &files);
    [coin, ring]
}

/// Has the client of `net` open the first screen of the market, then the guest the second: both have the forty offers.
fn both_at_the_market(net: &mut Net, guest: &mut Guest) {
    let [first, second] = two_blocks(net);
    guest.step_until(net, "the second player has the land", |_, guest| {
        let received = guest.app.world().resource::<Received>();
        received.held.contains(&second.chunk())
    });
    let client = net.client_entity;
    let asked = break_block(net, first);
    send(&mut net.client, client, asked);
    guest.step_until(net, "the first has the offers", |net, _| {
        rows_of(&net.client, OFFERS).len() == 40
    });
    send(&mut guest.app, guest.entity, break_block(net, second));
    guest.step_until(net, "the second has them", |_, guest| {
        rows_of(&guest.app, OFFERS).len() == 40
    });
}

/// The number, for that client, of the offer at `price` of which `left` are left.
fn offer_at(app: &App, price: i32, left: i32) -> u64 {
    let offers = rows_of(app, OFFERS);
    let mut found = (offers.iter()).filter(|(_, (_, numbers))| *numbers == [price, left]);
    let (&number, _) = found.next().unwrap();
    assert!(found.next().is_none(), "one offer at {price}");
    number
}

fn choose_row(number: u64) -> ClientIntent {
    ClientIntent::ScreenInput {
        session: 1,
        input: 0,
        value: InputValue::Row(Some(RowNumber(number))),
    }
}

/// The market of `content/examples`: both players want the one ring of a seller. Then the first, who is of the club, buys
/// a key: the other is told of what is left, and neither of the club nor of what the first bought.
#[test]
fn the_market_sells_its_last_ring_once_and_tells_each_player_its_own() {
    const RING: (i32, i32) = (40, 1);
    const KEY: (i32, i32) = (4, 12);
    let mut net = Net::new();
    net.own_player();
    let mut guest = Guest::join(&mut net);
    let [coin, ring] = run_market(&mut net, ["examples:market"; 2], 50);
    both_at_the_market(&mut net, &mut guest);
    guest.step_until(&mut net, "both have their own list", |net, guest| {
        heard_of(&net.client, BOUGHT) && heard_of(&guest.app, BOUGHT)
    });
    let client = net.client_entity;
    let join = ClientIntent::ScreenAction {
        session: 1,
        action: JOIN,
    };
    send(&mut net.client, client, join);
    guest.step_until(&mut net, "the first is of the club", |net, _| {
        heard_of(&net.client, CLUB)
    });

    let number = offer_at(&net.client, RING.0, RING.1);
    assert_eq!(number, offer_at(&guest.app, RING.0, RING.1));
    send(&mut net.client, client, choose_row(number));
    send(&mut guest.app, guest.entity, choose_row(number));
    guest.step_until(&mut net, "both may buy it", |net, guest| {
        offered(&net.client).is_some() && offered(&guest.app).is_some()
    });
    let (own, other) = (press(&net.client), press(&guest.app));
    for _ in 0..2 {
        send(&mut net.client, client, own.clone());
        send(&mut guest.app, guest.entity, other.clone());
    }
    let sold = |app: &App| rows_of(app, OFFERS)[&number] == (Some(0), vec![RING.0, 0]);
    guest.step_until(&mut net, "both read that it is sold", |net, guest| {
        sold(&net.client) && sold(&guest.app)
    });
    for _ in 0..30 {
        guest.step(&mut net);
    }
    assert_eq!(held(&mut net, [&coin, &ring]), [[10, 1], [50, 0]]);
    assert_eq!((offered(&net.client), offered(&guest.app)), (None, None));
    let bought = [&net.client, &guest.app].map(|app| rows_of(app, BOUGHT).len());
    assert!(bought == [1, 0] || bought == [0, 1], "{bought:?}");

    let number = offer_at(&net.client, KEY.0, KEY.1);
    send(&mut net.client, client, choose_row(number));
    guest.step_until(&mut net, "the first may buy a key", |net, _| {
        offered(&net.client).is_some()
    });
    let pressed = press(&net.client);
    send(&mut net.client, client, pressed);
    let left = |app: &App| rows_of(app, OFFERS)[&number] == (None, vec![KEY.0, KEY.1 - 1]);
    guest.step_until(&mut net, "both read what is left", |net, guest| {
        left(&net.client) && left(&guest.app)
    });
    for _ in 0..30 {
        guest.step(&mut net);
    }
    assert_eq!(rows_of(&net.client, BOUGHT).len(), bought[0] + 1);
    assert_eq!(rows_of(&guest.app, BOUGHT).len(), bought[1]);
    // The club hears of its member alone, and nobody else of the club.
    assert_eq!(told_rows(&net.client, CLUB).len(), bought[0] + 1);
    assert!(!heard_of(&guest.app, CLUB));
}

/// The same offers in two screens, a list for each: what is bought at one is read at the other.
#[test]
fn what_the_gallery_sells_is_read_at_the_market() {
    const POST: (i32, i32) = (2, 99);
    let mut net = Net::new();
    net.own_player();
    let mut guest = Guest::join(&mut net);
    let screens = ["examples:market", "examples:gallery"];
    let [coin, ring] = run_market(&mut net, screens, 50);
    both_at_the_market(&mut net, &mut guest);
    let as_said = |app: &App| -> Vec<RowSays> { told_rows(app, OFFERS).into_values().collect() };
    assert_eq!(as_said(&net.client), as_said(&guest.app));

    // Another seller has something else at that price, and as many of it: the first of both is meant.
    let number = |app: &App| {
        let offers = rows_of(app, OFFERS);
        let mut found = (offers.iter()).filter(|(_, (_, says))| *says == [POST.0, POST.1]);
        *found.next().unwrap().0
    };
    let (own, other) = (number(&net.client), number(&guest.app));
    send(&mut guest.app, guest.entity, choose_row(other));
    guest.step_until(&mut net, "it may be bought", |_, guest| {
        offered(&guest.app).is_some()
    });
    let pressed = press(&guest.app);
    send(&mut guest.app, guest.entity, pressed);
    let left = (None, vec![POST.0, POST.1 - 1]);
    guest.step_until(&mut net, "both read what is left", |net, guest| {
        rows_of(&net.client, OFFERS)[&own] == left && rows_of(&guest.app, OFFERS)[&other] == left
    });
    assert_eq!(as_said(&net.client), as_said(&guest.app));
    assert_eq!(held(&mut net, [&coin, &ring]), [[48, 0], [50, 0]]);
    // The gallery has no other list.
    assert!(!heard_of(&guest.app, BOUGHT) && !heard_of(&guest.app, CLUB));
}
