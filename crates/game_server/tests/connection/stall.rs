//! Screens that commit a player to what it reads, end to end: the ticket stall of `content/examples`, with two
//! clients and its last ticket, a confirmation of which nothing is a sale, then lists that a script fills.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::screens::{ScreenDef, ScreenDefs};
use game_protocol::{
    ClientIntent, Edit, InputAnswer, InputValue, RowNumber, ScreenValue, UiToClient,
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

/// Gives the server the script `name` and the one screen it opens.
fn run(net: &mut Net, name: &str, source: String, (screen, file): (&str, &str)) {
    net.server.insert_resource(PackScreens {
        defs: ScreenDefs::new([(screen.to_owned(), definition(file))].into()),
        inventory: None,
    });
    let script = PackScript {
        name: name.to_owned(),
        source,
        data_version: 0,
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
    run(net, "examples:shop", source, ("examples:stall", file));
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
    run(&mut net, "ns:test", source.to_owned(), ("ns:gate", file));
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

/// The rows of a list as the client puts them together: why each is refused, and its numbers.
fn rows_of(app: &App, of: u8) -> BTreeMap<u64, (Option<u8>, Vec<i32>)> {
    let mut held = BTreeMap::new();
    for message in &app.world().resource::<Received>().ui {
        match message {
            UiToClient::ListShown { list, .. } if *list == of => held.clear(),
            UiToClient::ListRows { list, rows, .. } if *list == of => {
                for row in rows.read().unwrap() {
                    let columns = row.says.columns.as_slice().iter();
                    let numbers = columns.map(|value| match value {
                        ScreenValue::Number(number) => Some(*number),
                        _ => None,
                    });
                    let numbers = numbers.collect::<Option<_>>().unwrap();
                    held.insert(row.number.0, (row.says.refused, numbers));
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
    run(&mut net, "ns:test", source.to_owned(), ("ns:market", file));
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
