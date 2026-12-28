//! Screens that commit a player to what it reads, end to end: the ticket stall of `content/examples`, with two
//! clients and its last ticket, then a confirmation of which nothing is a sale.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_content::screens::{ScreenDef, ScreenDefs};
use game_net::{DEV_PRIVATE_KEY, IntentChannel, NetClientPlugin, PROTOCOL_ID};
use game_protocol::{ClientIntent, Edit, InputAnswer, InputValue, UiToClient};
use game_server::{Inventory, PackScreens, PackScript, insert_scripts};
use game_sim::{Blocks, LocalTickPlugin, SimPlugin, Tick};
use game_voxel::{BlockId, BlockPos};
use lightyear::prelude::client::{Client, Connect, NetcodeClient};
use lightyear::prelude::server::NetcodeServer;
use lightyear::prelude::{
    Authentication, LocalAddr, MessageSender, PeerAddr, ReplicationReceiver, UdpIo,
};

use crate::support::{
    CreaturesReceived, DEADLINE, FarReceived, Handshake, Net, PreGame, Received, answer_pre_game,
    drain_creatures, drain_far_messages, drain_world_messages, registry, server_block,
};

/// The place of the one action of these screens.
const BUY: u8 = 0;

/// A second player, joined over UDP: the harness has one client.
struct Guest {
    app: App,
    entity: Entity,
}

impl Guest {
    fn join(net: &mut Net) -> Self {
        let world = net.server.world_mut();
        let server = world
            .query_filtered::<Entity, With<NetcodeServer>>()
            .single(world)
            .unwrap();
        let local = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let bound = game_server::open_lan(net.server.world_mut(), server, local).unwrap();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, NetClientPlugin))
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .insert_resource(Blocks(registry()))
            .insert_resource(Received {
                auto_ack: true,
                ..default()
            })
            .insert_resource(PreGame {
                handshake: Handshake::Ready,
                received: Vec::new(),
            })
            .insert_resource(FarReceived {
                auto_ack: true,
                ..default()
            })
            .init_resource::<CreaturesReceived>()
            .add_systems(
                Update,
                (
                    drain_world_messages,
                    answer_pre_game,
                    drain_far_messages,
                    drain_creatures,
                ),
            );
        app.finish();
        app.cleanup();
        let auth = Authentication::Manual {
            server_addr: bound,
            client_id: 2,
            private_key: DEV_PRIVATE_KEY,
            protocol_id: PROTOCOL_ID,
        };
        let entity = app
            .world_mut()
            .spawn((
                Client,
                ReplicationReceiver,
                NetcodeClient::new(auth, default()).unwrap(),
                UdpIo::default(),
                LocalAddr(local),
                PeerAddr(bound),
            ))
            .id();
        app.world_mut().trigger(Connect { entity });
        let mut guest = Self { app, entity };
        guest.step_until(net, "the second player joins", |net, _| {
            net.server_players().len() == 2
        });
        guest
    }

    /// One step of the server and of both clients.
    fn step(&mut self, net: &mut Net) {
        net.step();
        self.app
            .insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        self.app.update();
    }

    #[track_caller]
    fn step_until(
        &mut self,
        net: &mut Net,
        what: &str,
        mut done: impl FnMut(&mut Net, &Self) -> bool,
    ) {
        let deadline = std::time::Instant::now() + DEADLINE;
        while !done(net, self) {
            assert!(std::time::Instant::now() < deadline, "never: {what}");
            self.step(net);
        }
    }
}

fn send(app: &mut App, client: Entity, intent: ClientIntent) {
    app.world_mut()
        .get_mut::<MessageSender<ClientIntent>>(client)
        .unwrap()
        .send::<IntentChannel>(intent);
}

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
