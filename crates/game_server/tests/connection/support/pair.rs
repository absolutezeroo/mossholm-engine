//! Two players in one world on disk, over real links: what the playtest cases share (`docs/specs/playtesting.md`). Who
//! asks what goes through here, so that the [`Case`] keeps it; a link may be cut without a word, and the world closed
//! as a server that stops does.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use bevy::prelude::*;
use game_content::recipes::RecipeTable;
use game_persistence::{RealmId, WriterThread};
use game_protocol::{
    ClientIntent, CommandLine, CommandOutcome, Container, Edit, EditResult, ItemId, PlaceAim,
    PlayerId, PreGameToClient, Seen, SlotAction, SlotRef, UiToClient, WorldToClient,
};
use game_server::{ChunkSaves, Inventory, Placing, SessionPlayer};
use game_server::{MainState as _, RealmBlocks};
use game_sim::{EDIT_COOLDOWN_TICKS, Tick};
use game_voxel::{BlockId, BlockPos, Face};
use lightyear::prelude::client::Disconnect;

use super::{
    Case, DEADLINE, Guest, Net, NetOptions, PreGame, Received, registry, send, server_block,
};
use crate::commands::command_replies;
use crate::items::open_with;

/// One of the two.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Who {
    /// The harness's own client, in memory.
    Host,
    /// The second one, over UDP.
    Guest,
}

impl Who {
    pub(crate) const BOTH: [Self; 2] = [Self::Host, Self::Guest];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Guest => "guest",
        }
    }

    pub(crate) const fn other(self) -> Self {
        match self {
            Self::Host => Self::Guest,
            Self::Guest => Self::Host,
        }
    }
}

/// What a client was told of one container.
#[derive(Default, Debug)]
pub(crate) struct View {
    pub(crate) revision: u32,
    /// How many times it was sent whole.
    pub(crate) wholes: usize,
    pub(crate) slots: BTreeMap<u16, (ItemId, NonZeroU16)>,
}

/// What the client was told of the container `of`, message after message.
pub(crate) fn view(app: &App, of: Container) -> View {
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
pub(crate) fn session(app: &App) -> Option<u16> {
    let ui = &app.world().resource::<Received>().ui;
    ui.iter().fold(None, |open, message| match *message {
        UiToClient::OpenScreen { session, .. } => Some(session),
        UiToClient::CloseScreen { session } if open == Some(session) => None,
        _ => open,
    })
}

/// The whole stack that lies in `from`, as the client sees it, to the slot `to`.
pub(crate) fn all_of(app: &App, from: SlotRef, to: SlotRef) -> ClientIntent {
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
pub(crate) fn answer(app: &App, seq: u32) -> Option<EditResult> {
    let messages = &app.world().resource::<Received>().messages;
    messages.iter().find_map(|message| match message {
        WorldToClient::EditAck { seq: of, result } if *of == seq => Some(*result),
        _ => None,
    })
}

pub(crate) fn request(net: &Net, seq: u32, edit: Edit) -> ClientIntent {
    ClientIntent::EditRequest {
        seq,
        tick: net.server.world().resource::<Tick>().0,
        edit,
    }
}

/// A whole block two blocks from where players come in, with room for `height` blocks on it, whatever the land is there.
pub(crate) fn floor(net: &mut Net, height: i32) -> BlockPos {
    let feet = net.server_players()[0].1.0.block();
    let floor = BlockPos::new(feet.x + 2, feet.y - 1, feet.z);
    let block = registry().id_of("mossholm_survival:oak_planks").unwrap();
    let mut world = net
        .server
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.set_block(floor, block).unwrap();
    for up in 1..=height {
        let cell = BlockPos::new(floor.x, floor.y + up, floor.z);
        world.set_block(cell, BlockId::AIR).unwrap();
    }
    floor
}

/// The host puts the block `name` on `under`, by an edit, so that the world saves it: in its default state, for one that
/// has several. `seq`: a number of its own.
pub(crate) fn place_on(net: &mut Net, seq: u32, under: BlockPos, name: &str) -> BlockPos {
    net.steps(EDIT_COOLDOWN_TICKS as usize);
    let kinds = registry();
    let kind = kinds.type_of(name).unwrap();
    let place = Edit::Place {
        against: under,
        face: Face::PosY,
        block: kinds.default_state(kind).unwrap(),
        aim: PlaceAim::at_face_centre(Face::PosY),
    };
    let (client, asked) = (net.client_entity, request(net, seq, place));
    send(&mut net.client, client, asked);
    net.step_until(|net| answer(&net.client, seq).is_some());
    assert_eq!(
        answer(&net.client, seq),
        Some(EditResult::Accepted),
        "{name}"
    );
    BlockPos::new(under.x, under.y + 1, under.z)
}

/// Two players in one world, and what is kept of what they do.
pub(crate) struct Pair<'c> {
    pub(crate) case: &'c mut Case,
    /// How many messages of each client are in the trace already: on the interface's channel, and on the world's.
    heard: [(usize, usize); 2],
    pub(crate) net: Net,
    pub(crate) guest: Guest,
    writer: WriterThread,
    /// The host's player, then the guest's.
    pub(crate) players: [PlayerId; 2],
    /// The blocks they are there for: saved before the world closes.
    cells: Vec<BlockPos>,
    /// The number of the next edit: those of `place_on` are lower.
    seq: u32,
    /// Whose link is cut: its client is never stepped again.
    gone: Option<Who>,
}

impl<'c> Pair<'c> {
    /// Opens the case's world, makes it ready with the host alone (`setup`), then lets the guest in. `recipes`: those of
    /// the shipped packs if none are given. `setup` says the blocks the players are there for.
    pub(crate) fn open(
        case: &'c mut Case,
        recipes: Option<RecipeTable>,
        setup: impl FnOnce(&mut Net) -> Vec<BlockPos>,
    ) -> Self {
        let options = NetOptions {
            container_rules: true,
            recipes,
            ..NetOptions::default()
        };
        let (mut net, writer, host) = open_with(&case.world_file(), options);
        let announced =
            (net.client.world().resource::<PreGame>().received.iter()).find_map(|message| {
                match message {
                    PreGameToClient::Announce { content_hash, .. } => Some(*content_hash),
                    _ => None,
                }
            });
        case.content(announced.unwrap());
        let cells = setup(&mut net);
        let guest = Guest::join(&mut net);
        let world = net.server.world_mut();
        let other = (world.query::<&SessionPlayer>().iter(world))
            .map(|session| session.player)
            .find(|&player| player != host)
            .unwrap();
        let mut pair = Self {
            case,
            heard: [(0, 0); 2],
            net,
            guest,
            writer,
            players: [host, other],
            cells,
            seq: 100,
            gone: None,
        };
        pair.until("both stand there, with the land around them", |pair| {
            let world = pair.net.server.world_mut();
            let placed = world.query::<&Placing>().iter(world).next().is_none();
            placed
                && Who::BOTH.iter().all(|&who| {
                    let received = pair.app(who).world().resource::<Received>();
                    pair.cells
                        .iter()
                        .all(|cell| received.held.contains(&cell.chunk()))
                })
        });
        pair
    }

    pub(crate) fn app(&self, who: Who) -> &App {
        match who {
            Who::Host => &self.net.client,
            Who::Guest => &self.guest.app,
        }
    }

    pub(crate) fn tick(&self) -> Option<u32> {
        Some(self.net.server.world().resource::<Tick>().0)
    }

    pub(crate) fn send(&mut self, who: Who, intent: ClientIntent) {
        let tick = self.tick();
        self.case.note(tick, who.name(), "sent", &intent);
        match who {
            Who::Host => send(&mut self.net.client, self.net.client_entity, intent),
            Who::Guest => send(&mut self.guest.app, self.guest.entity, intent),
        }
    }

    /// Puts in the trace what each client was told since the last time: its interface, and the answers to its edits
    /// and commands.
    pub(crate) fn hear(&mut self) {
        let tick = self.tick();
        for who in Who::BOTH {
            let (ui, world) = self.heard[who as usize];
            // Not through `app`: only the clients are borrowed, and the case is written to.
            let app = match who {
                Who::Host => &self.net.client,
                Who::Guest => &self.guest.app,
            };
            let received = app.world().resource::<Received>();
            for message in &received.ui[ui..] {
                self.case.note(tick, who.name(), "told", message);
            }
            for message in &received.messages[world..] {
                if matches!(
                    message,
                    WorldToClient::EditAck { .. } | WorldToClient::CommandReply { .. }
                ) {
                    self.case.note(tick, who.name(), "told", message);
                }
            }
            self.heard[who as usize] = (received.ui.len(), received.messages.len());
        }
    }

    /// From now on `who` sends and receives nothing.
    pub(crate) fn cut(&mut self, who: Who) {
        self.gone = Some(who);
        let tick = self.tick();
        self.case.note(tick, who.name(), "cut", &());
    }

    /// Those whose link is not cut.
    pub(crate) fn present(&self) -> impl Iterator<Item = Who> + use<> {
        let gone = self.gone;
        Who::BOTH.into_iter().filter(move |&who| Some(who) != gone)
    }

    /// One tick of the server, and of every client whose link is not cut.
    pub(crate) fn step(&mut self) {
        match self.gone {
            None => self.guest.step(&mut self.net),
            Some(Who::Guest) => self.net.step(),
            Some(Who::Host) => {
                self.net.server_step();
                self.guest.catch_up(&self.net);
            }
        }
        self.hear();
    }

    #[track_caller]
    pub(crate) fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = std::time::Instant::now() + DEADLINE;
        self.case.waits_for(Some(what));
        while !done(self) {
            assert!(std::time::Instant::now() < deadline, "never: {what}");
            self.step();
        }
        self.case.waits_for(None);
    }

    /// `who` uses the block in `cell`, which must be a `name`, and has its screen open.
    pub(crate) fn use_block(&mut self, who: Who, cell: BlockPos, name: &str) {
        // The cooldown of an earlier edit has passed.
        for _ in 0..EDIT_COOLDOWN_TICKS {
            self.step();
        }
        let expected = server_block(&self.net, cell).unwrap();
        let kinds = registry();
        let there = kinds
            .block_type(expected)
            .and_then(|kind| kinds.type_name(kind));
        assert_eq!(there, Some(name), "what stands in {cell:?}");
        let face = Face::PosY;
        let edit = Edit::Interact {
            block: cell,
            face,
            hit: PlaceAim::at_face_centre(face).hit,
            expected,
        };
        self.seq += 1;
        let (seq, before) = (self.seq, session(self.app(who)));
        let asked = request(&self.net, seq, edit);
        self.send(who, asked);
        self.until("the use is answered", |pair| {
            answer(pair.app(who), seq).is_some()
        });
        assert_eq!(answer(self.app(who), seq), Some(EditResult::Accepted));
        self.until("the block's screen is open", |pair| {
            let open = session(pair.app(who));
            open.is_some() && open != before
        });
    }

    /// [`Self::use_block`], of one that holds stacks: `who` is shown what it holds too.
    pub(crate) fn use_container(&mut self, who: Who, cell: BlockPos, name: &str) {
        self.use_block(who, cell, name);
        self.until("what the block holds is shown", |pair| {
            pair.container(who).wholes > 0
        });
    }

    /// What `who` was told of the container it has open.
    pub(crate) fn container(&self, who: Who) -> View {
        let session = session(self.app(who)).unwrap();
        view(self.app(who), Container::Screen { session })
    }

    /// The slot `slot` of the container that `who` has open.
    pub(crate) fn there(&self, who: Who, slot: u16) -> SlotRef {
        let session = session(self.app(who)).unwrap();
        SlotRef {
            container: Container::Screen { session },
            slot,
        }
    }

    /// How many items `who` reads in the container it has open.
    pub(crate) fn shown(&self, who: Who) -> u16 {
        (self.container(who).slots.values())
            .map(|(_, count)| count.get())
            .sum()
    }

    /// The host types `line`, a command, which must be done.
    pub(crate) fn command(&mut self, line: &str) {
        let before = command_replies(&self.net).len();
        self.seq += 1;
        let asked = ClientIntent::Command {
            request_id: self.seq,
            line: CommandLine::new(line).unwrap(),
        };
        self.send(Who::Host, asked);
        self.until("the command is answered", |pair| {
            command_replies(&pair.net).len() > before
        });
        let answer = command_replies(&self.net).pop().unwrap().1;
        assert!(
            matches!(answer, CommandOutcome::Done(_)),
            "{line}: {answer:?}"
        );
    }

    /// How many times `who` was sent its whole inventory: again at each action refused as stale.
    pub(crate) fn wholes(&self, who: Who) -> usize {
        view(self.app(who), Container::Player).wholes
    }

    /// Server: what `who` carries, slot by slot; nothing once it left.
    pub(crate) fn carried(&mut self, who: Who) -> BTreeMap<u16, (ItemId, NonZeroU16)> {
        let player = self.players[who as usize];
        let world = self.net.server.world_mut();
        let mut players = world.query::<(&SessionPlayer, &Inventory)>();
        (players.iter(world))
            .filter(|(session, _)| session.player == player)
            .flat_map(|(_, inventory)| inventory.iter())
            .map(|(slot, stack)| (slot, (stack.item, stack.quantity)))
            .collect()
    }

    /// Server: how many `item` that `who` carries, its grid included.
    pub(crate) fn carries(&mut self, who: Who, item: &str) -> u16 {
        let player = self.players[who as usize];
        let world = self.net.server.world_mut();
        let mut players = world.query::<(&SessionPlayer, &Inventory)>();
        (players.iter(world))
            .filter(|(session, _)| session.player == player)
            .flat_map(|(_, inventory)| inventory.iter())
            .filter(|(_, stack)| stack.name == item)
            .map(|(_, stack)| stack.quantity.get())
            .sum()
    }

    /// Server: the uses taken from each `item` that `who` carries.
    pub(crate) fn wear_of(&mut self, who: Who, item: &str) -> Vec<u16> {
        let player = self.players[who as usize];
        let world = self.net.server.world_mut();
        let mut players = world.query::<(&SessionPlayer, &Inventory)>();
        (players.iter(world))
            .filter(|(session, _)| session.player == player)
            .flat_map(|(_, inventory)| inventory.iter())
            .filter(|(_, stack)| stack.name == item)
            .map(|(_, stack)| stack.wear)
            .collect()
    }

    /// Whether every client still there reads its inventory as the server holds it.
    pub(crate) fn agree(&mut self) -> bool {
        (self.present())
            .all(|who| view(self.app(who), Container::Player).slots == self.carried(who))
    }

    /// The server finds out that the link cut is gone, and lets its player go.
    pub(crate) fn given_up(&mut self) {
        self.until("the server gives the lost link up", |pair| {
            pair.net.server_players().len() == 1
        });
    }

    /// Who is still there leaves, everything is saved, and the file closes.
    pub(crate) fn close(mut self) {
        for who in self.present() {
            let (app, entity) = match who {
                Who::Host => (&mut self.net.client, self.net.client_entity),
                Who::Guest => (&mut self.guest.app, self.guest.entity),
            };
            app.world_mut().trigger(Disconnect { entity });
        }
        self.until("both left and all is saved", |pair| {
            let left = pair.net.server_players().is_empty();
            let saves = pair.net.server.world().resource::<ChunkSaves>();
            let unsaved = |&player: &PlayerId| saves.is_player_unconfirmed(player);
            let unwritten = |cell: &BlockPos| saves.of(RealmId::MAIN).is_unconfirmed(cell.chunk());
            left && !pair.players.iter().any(unsaved) && !pair.cells.iter().any(unwritten)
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
