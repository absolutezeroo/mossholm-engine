//! Two players, one chest, one stack of 64: whoever the server hears first has it, and a client that leaves at the
//! worst moment neither loses it nor makes a second one, in the world's file and after a restart.
//!
//! The order the server hears them in is set by the test, never left to chance: a client that is not stepped sends and
//! receives nothing. What each player reads comes from its own messages; where the stack is in the end, from the rows
//! of the closed file ([`stored_stacks`]).

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::path::Path;

use bevy::prelude::*;
use game_persistence::WriterThread;
use game_protocol::{
    ClientIntent, Container, Edit, EditResult, ItemId, PlaceAim, PlayerId, Seen, SlotAction,
    SlotRef, UiToClient, WorldToClient,
};
use game_server::{ChunkSaves, Inventory, Placing, SessionPlayer};
use game_sim::{EDIT_COOLDOWN_TICKS, Tick, VoxelWorld};
use game_voxel::{BlockId, BlockPos, Face};
use lightyear::prelude::client::Disconnect;

use crate::items::{command, open};
use crate::slots::here;
use crate::support::{
    DEADLINE, Guest, Net, Place, Received, TempDir, faults, registry, send, server_block,
    stored_stacks,
};

const CHEST: &str = "mossholm_survival:chest";
const ITEM: &str = "mossholm_survival:iron_ingot";
const STACK: u16 = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Who {
    /// The harness's own client, in memory.
    Host,
    /// The second one, over UDP.
    Guest,
}

impl Who {
    const BOTH: [Self; 2] = [Self::Host, Self::Guest];

    const fn other(self) -> Self {
        match self {
            Self::Host => Self::Guest,
            Self::Guest => Self::Host,
        }
    }
}

/// Who asks for the stack, and whom the server hears first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    /// One player asks, the other only looks.
    Alone(Who),
    /// The other asks once the server has given the stack to this one, before either is told.
    First(Who),
    /// Both requests are on their way at once.
    Together,
}

/// Whose link is cut without a word, as a cable pulled out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cut {
    Nobody,
    /// Once the server gave it the stack, before it is told.
    Winner,
    /// Once the server refused it.
    Loser,
}

/// What a client was told of one container.
#[derive(Default, Debug)]
struct View {
    revision: u32,
    /// How many times it was sent whole.
    wholes: usize,
    slots: BTreeMap<u16, (ItemId, NonZeroU16)>,
}

fn view(app: &App, of: Container) -> View {
    let mut view = View::default();
    for message in &app.world().resource::<Received>().ui {
        let UiToClient::Slots {
            container,
            revision,
            clear,
            changes,
        } = message
        else {
            continue;
        };
        if *container != of {
            continue;
        }
        view.revision = *revision;
        if *clear {
            view.wholes += 1;
            view.slots.clear();
        }
        for change in changes.as_slice() {
            match change.stack {
                Some(stack) => view.slots.insert(change.slot, (stack.item, stack.count)),
                None => view.slots.remove(&change.slot),
            };
        }
    }
    view
}

/// The screen the client has open.
fn session(app: &App) -> Option<u16> {
    let ui = &app.world().resource::<Received>().ui;
    ui.iter().fold(None, |open, message| match *message {
        UiToClient::OpenScreen { session, .. } => Some(session),
        UiToClient::CloseScreen { session } if open == Some(session) => None,
        _ => open,
    })
}

/// The whole stack in slot 0 of `from`, as the client sees it, to the slot 0 of `to`.
fn all_of(app: &App, from: SlotRef, to: SlotRef) -> ClientIntent {
    let seen = view(app, from.container);
    let (item, count) = seen.slots[&from.slot];
    ClientIntent::Slot(SlotAction::Move {
        from: Seen {
            at: from,
            item,
            count,
            revision: seen.revision,
        },
        to,
        count,
    })
}

/// The server's answer to the edit `seq`.
fn answer(app: &App, seq: u32) -> Option<EditResult> {
    let messages = &app.world().resource::<Received>().messages;
    messages.iter().find_map(|message| match message {
        WorldToClient::EditAck { seq: of, result } if *of == seq => Some(*result),
        _ => None,
    })
}

fn request(net: &Net, seq: u32, edit: Edit) -> ClientIntent {
    ClientIntent::EditRequest {
        seq,
        tick: net.server.world().resource::<Tick>().0,
        edit,
    }
}

/// The host places a chest two blocks from where players come in, so that the world saves it.
fn place_chest(net: &mut Net) -> BlockPos {
    let registry = registry();
    let feet = net.server_players()[0].1.0.block();
    let cell = BlockPos::new(feet.x + 2, feet.y, feet.z);
    let under = BlockPos::new(cell.x, cell.y - 1, cell.z);
    {
        // Whatever the land is there: a whole block to click, and room on it.
        let floor = registry.id_of("mossholm_survival:oak_planks").unwrap();
        let mut world = net.server.world_mut().resource_mut::<VoxelWorld>();
        world.set_block(under, floor).unwrap();
        world.set_block(cell, BlockId::AIR).unwrap();
    }
    let place = Edit::Place {
        against: under,
        face: Face::PosY,
        block: registry.id_of(CHEST).unwrap(),
        aim: PlaceAim::at_face_centre(Face::PosY),
    };
    let (client, asked) = (net.client_entity, request(net, 0, place));
    send(&mut net.client, client, asked);
    net.step_until(|net| answer(&net.client, 0).is_some());
    assert_eq!(answer(&net.client, 0), Some(EditResult::Accepted));
    cell
}

/// Two players at a chest, in a world on disk.
struct Table {
    net: Net,
    guest: Guest,
    writer: WriterThread,
    /// The host's player, then the guest's.
    players: [PlayerId; 2],
    cell: BlockPos,
    /// Whose link is cut: its client is never stepped again.
    gone: Option<Who>,
}

impl Table {
    /// Both in game, the chest open before each. `cell`: where it is, `None` in a new world, where the host puts it
    /// down with the stack in it.
    fn open(path: &Path, cell: Option<BlockPos>) -> Self {
        let (mut net, writer, host) = open(path);
        let new = cell.is_none();
        let cell = cell.unwrap_or_else(|| {
            command(&mut net, 1, "give iron_ingot 64");
            place_chest(&mut net)
        });
        let guest = Guest::join(&mut net);
        let world = net.server.world_mut();
        let other = (world.query::<&SessionPlayer>().iter(world))
            .map(|session| session.player)
            .find(|&player| player != host)
            .unwrap();
        let mut table = Self {
            net,
            guest,
            writer,
            players: [host, other],
            cell,
            gone: None,
        };
        table.until(
            "both stand by the chest, with the land around it",
            |table| {
                let world = table.net.server.world_mut();
                let placed = world.query::<&Placing>().iter(world).next().is_none();
                let chunk = table.cell.chunk();
                placed
                    && Who::BOTH.iter().all(|&who| {
                        let received = table.app(who).world().resource::<Received>();
                        received.held.contains(&chunk)
                    })
            },
        );
        for who in Who::BOTH {
            table.use_chest(who);
        }
        if new {
            let host = &table.net.client;
            let put = all_of(host, here(0), table.in_chest(Who::Host));
            table.send(Who::Host, put);
            table.until("both see the stack in the chest", |table| {
                let shown = Who::BOTH.map(|who| table.shown_in_chest(who));
                shown == [STACK, STACK] && table.carried(Who::Host).is_empty()
            });
        }
        table
    }

    fn app(&self, who: Who) -> &App {
        match who {
            Who::Host => &self.net.client,
            Who::Guest => &self.guest.app,
        }
    }

    fn send(&mut self, who: Who, intent: ClientIntent) {
        match who {
            Who::Host => send(&mut self.net.client, self.net.client_entity, intent),
            Who::Guest => send(&mut self.guest.app, self.guest.entity, intent),
        }
    }

    fn present(&self) -> impl Iterator<Item = Who> + use<> {
        let gone = self.gone;
        Who::BOTH.into_iter().filter(move |&who| Some(who) != gone)
    }

    /// One tick of the server, and of every client whose link is not cut.
    fn step(&mut self) {
        match self.gone {
            None => self.guest.step(&mut self.net),
            Some(Who::Guest) => self.net.step(),
            Some(Who::Host) => {
                self.net.server_step();
                self.guest.catch_up(&self.net);
            }
        }
    }

    #[track_caller]
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = std::time::Instant::now() + DEADLINE;
        while !done(self) {
            assert!(std::time::Instant::now() < deadline, "never: {what}");
            self.step();
        }
    }

    /// `who` uses the chest, and is shown what it holds.
    fn use_chest(&mut self, who: Who) {
        // The cooldown of an earlier edit has passed.
        for _ in 0..EDIT_COOLDOWN_TICKS {
            self.step();
        }
        let expected = server_block(&self.net, self.cell).unwrap();
        assert_eq!(Some(expected), registry().id_of(CHEST), "the chest stands");
        let face = Face::PosY;
        let edit = Edit::Interact {
            block: self.cell,
            face,
            hit: PlaceAim::at_face_centre(face).hit,
            expected,
        };
        let asked = request(&self.net, 1, edit);
        self.send(who, asked);
        self.until("the use is answered", |table| {
            answer(table.app(who), 1).is_some()
        });
        assert_eq!(answer(self.app(who), 1), Some(EditResult::Accepted));
        self.until("the chest is open and shown", |table| {
            session(table.app(who)).is_some_and(|session| {
                view(table.app(who), Container::Screen { session }).wholes > 0
            })
        });
    }

    /// The slot 0 of the chest, on the screen of `who`.
    fn in_chest(&self, who: Who) -> SlotRef {
        let session = session(self.app(who)).unwrap();
        SlotRef {
            container: Container::Screen { session },
            slot: 0,
        }
    }

    /// How many items `who` reads in the whole chest.
    fn shown_in_chest(&self, who: Who) -> u16 {
        let seen = view(self.app(who), self.in_chest(who).container);
        seen.slots.values().map(|(_, count)| count.get()).sum()
    }

    /// How many times `who` was sent its whole inventory: again at each action refused as stale.
    fn wholes(&self, who: Who) -> usize {
        view(self.app(who), Container::Player).wholes
    }

    /// Server: what `who` carries, slot by slot; nothing once it left.
    fn carried(&mut self, who: Who) -> BTreeMap<u16, (ItemId, NonZeroU16)> {
        let player = self.players[who as usize];
        let world = self.net.server.world_mut();
        let mut players = world.query::<(&SessionPlayer, &Inventory)>();
        (players.iter(world))
            .filter(|(session, _)| session.player == player)
            .flat_map(|(_, inventory)| inventory.iter())
            .map(|(slot, stack)| (slot, (stack.item, stack.quantity)))
            .collect()
    }

    /// Steps until the server gave the stack, and stops there: who has it, neither client being told yet.
    fn given(&mut self) -> Who {
        let deadline = std::time::Instant::now() + DEADLINE;
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "never: the stack is taken"
            );
            // The host's client goes before the server and the guest's after it, so the tick that gives the stack is
            // the last one stepped and both still have to hear of it.
            self.net.step();
            let taken = Who::BOTH.map(|who| !self.carried(who).is_empty());
            match taken {
                [false, false] => self.guest.catch_up(&self.net),
                [host, guest] => {
                    assert!(host != guest, "both have the stack");
                    return if host { Who::Host } else { Who::Guest };
                }
            }
        }
    }

    /// Both ask for the whole stack on what they read before, in that order; the winner.
    fn race(&mut self, order: Order, cut: Cut) -> Who {
        let asked = Who::BOTH.map(|who| all_of(self.app(who), self.in_chest(who), here(0)));
        let wholes = Who::BOTH.map(|who| self.wholes(who));
        let ask = |table: &mut Self, who: Who| table.send(who, asked[who as usize].clone());
        match order {
            Order::Alone(who) | Order::First(who) => ask(self, who),
            Order::Together => {
                // The guest's leaves after the server's tick and the host's before the next: one tick reads both.
                ask(self, Who::Guest);
                self.step();
                ask(self, Who::Host);
            }
        }
        let winner = self.given();
        let loser = winner.other();
        for who in Who::BOTH {
            assert_eq!(self.shown_in_chest(who), STACK, "{who:?} is not told yet");
        }
        if let Order::Alone(who) | Order::First(who) = order {
            assert_eq!(winner, who, "the one the server heard first");
        }
        if cut == Cut::Winner {
            self.gone = Some(winner);
        }
        if let Order::First(_) = order {
            ask(self, loser);
        }
        if !matches!(order, Order::Alone(_)) {
            self.until("the second request is refused", |table| {
                table.wholes(loser) > wholes[loser as usize]
            });
        }
        if cut == Cut::Loser {
            self.gone = Some(loser);
        }
        if self.gone.is_some() {
            self.until("the server gives the lost link up", |table| {
                table.net.server_players().len() == 1
            });
        }
        winner
    }

    /// Every client still there reads what the server holds, and an empty chest.
    fn settle(&mut self) {
        self.until("each client reads what is", |table| {
            table.present().all(|who| {
                let read = view(table.app(who), Container::Player).slots;
                read == table.carried(who) && table.shown_in_chest(who) == 0
            })
        });
    }

    /// Who is still there leaves, everything is saved, and the file closes.
    fn close(mut self) {
        for who in self.present() {
            let (app, entity) = match who {
                Who::Host => (&mut self.net.client, self.net.client_entity),
                Who::Guest => (&mut self.guest.app, self.guest.entity),
            };
            app.world_mut().trigger(Disconnect { entity });
        }
        self.until("both left and all is saved", |table| {
            let left = table.net.server_players().is_empty();
            let saves = table.net.server.world().resource::<ChunkSaves>();
            let unsaved = |&player: &PlayerId| saves.is_player_unconfirmed(player);
            left && !table.players.iter().any(unsaved) && !saves.is_unconfirmed(table.cell.chunk())
        });
        let saves = self.net.server.world().resource::<ChunkSaves>();
        assert!(!saves.halted(), "each stack was where the file had it");
        let Self {
            net, guest, writer, ..
        } = self;
        drop((net, guest));
        writer.shutdown().unwrap();
    }
}

/// The race, then the file, then the same world opened again by both.
fn play(name: &str, order: Order, cut: Cut) {
    let temp = TempDir::new(name);
    let path = temp.path().join("world.sqlite");
    let mut table = Table::open(&path, None);
    let winner = table.race(order, cut);
    table.settle();
    if cut == Cut::Winner {
        let told = view(table.app(winner), Container::Player).slots;
        assert!(told.is_empty(), "cut before it was told: {told:?}");
    } else {
        assert_eq!(
            table.carried(winner).len(),
            1,
            "{winner:?} still has the stack"
        );
    }
    let (cell, players) = (table.cell, table.players);
    let owner = Place::Player(i64::from(players[winner as usize].get()));
    table.close();
    let check = |when: &str| {
        let stored = stored_stacks(&path);
        let fault = faults(&stored, ITEM, i64::from(STACK), owner);
        assert_eq!(fault, None, "{when}, {winner:?} being {owner:?}");
    };
    check("once closed");

    let mut table = Table::open(&path, Some(cell));
    assert_eq!(table.players, players, "the same two players");
    table.settle();
    let held = Who::BOTH.map(|who| -> u16 {
        let carried = table.carried(who);
        carried.values().map(|(_, count)| count.get()).sum()
    });
    let mut expected = [0, 0];
    expected[winner as usize] = STACK;
    assert_eq!(held, expected, "the host's, then the guest's");
    table.close();
    check("opened and closed again");
}

/// Nobody else asks: what the other player sees goes all the same.
#[test]
fn a_stack_taken_alone_leaves_the_chest_of_both() {
    play("chest-alone", Order::Alone(Who::Guest), Cut::Nobody);
}

#[test]
fn the_first_heard_has_the_stack_when_it_is_the_host() {
    play("chest-host", Order::First(Who::Host), Cut::Nobody);
}

#[test]
fn the_first_heard_has_the_stack_when_it_is_the_guest() {
    play("chest-guest", Order::First(Who::Guest), Cut::Nobody);
}

#[test]
fn two_requests_at_once_give_one_stack() {
    play("chest-together", Order::Together, Cut::Nobody);
}

/// The server gave it, its client never knew: it is there when the player comes back.
#[test]
fn a_host_cut_off_before_it_is_told_keeps_what_it_took() {
    play("chest-host-cut", Order::First(Who::Host), Cut::Winner);
}

#[test]
fn a_guest_cut_off_before_it_is_told_keeps_what_it_took() {
    play("chest-guest-cut", Order::First(Who::Guest), Cut::Winner);
}

#[test]
fn a_guest_refused_then_cut_off_takes_nothing_with_it() {
    play("chest-guest-refused", Order::First(Who::Host), Cut::Loser);
}

#[test]
fn a_host_refused_then_cut_off_takes_nothing_with_it() {
    play("chest-host-refused", Order::First(Who::Guest), Cut::Loser);
}
