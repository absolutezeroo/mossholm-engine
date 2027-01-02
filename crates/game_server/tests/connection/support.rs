//! The harness: a started server and one connected client, the messages the client keeps,
//! and the helpers more than one topic uses.

mod evidence;
mod guest;
mod options;
pub(crate) mod pair;
mod players;
mod received;
mod start;
mod stored;

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{IntentChannel, MAX_UNCONFIRMED_SPAN, UnconfirmedBytes, WorldChannel};
use game_protocol::{ClientIntent, RefusalReason, WorldToClient};
use game_server::{ChunkStream, Interest, LinkPhase, SpawnPoint};
use game_server::{MainState as _, RealmBlocks};
use game_sim::{SimPos, TICK_DURATION};
use game_voxel::{BlockRegistry, ChunkPos, LocalPos, SubBlockPos};
use lightyear::prelude::{ControlledBy, MessageSender};

pub(crate) use evidence::{Case, Finding, Stage};
pub(crate) use guest::{Guest, send};
pub(crate) use options::{Handshake, NetOptions, PreGame, answer_pre_game};
pub(crate) use players::{
    break_and_save, hold_buttons, hold_input, hold_move, leave, send_break, send_break_at,
    server_block, server_player, session_player, sessions,
};
pub(crate) use received::{
    CreaturesReceived, FarReceived, Received, drain_creatures, drain_far_messages,
    drain_world_messages,
};
pub(crate) use stored::{Expected, Fault, Place, StoredCount, faults, stored_stacks, wear_out};

pub(crate) const SERVER_ADDR: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
/// The seed of every world here.
pub(crate) const WORLD_SEED: u64 = 7;
/// What the server's weather is drawn with (ADR 0081): eight bytes in a row are in no message by chance.
pub(crate) const WEATHER_SECRET: [u8; 32] = *b"no client ever reads these bytes";
/// Generous: generation runs unoptimized in test builds.
pub(crate) const DEADLINE: Duration = Duration::from_secs(60);
/// Spawn area: every chunk within distance² 2 of the spawn chunk is generated at startup, so
/// the first windows of chunks never wait for generation.
pub(crate) const PREGEN_RADIUS: i32 = 2;

/// The shipped land without the plants strewn over it: the tests dig and build on its ground wherever the
/// spawn is.
pub(crate) fn worldgen(registry: &BlockRegistry) -> game_content::worldgen::WorldgenSettings {
    let mut land = game_content::worldgen::load_worldgen(
        include_str!("../../../../content/mossholm_survival/world/worldgen.ron"),
        registry,
    )
    .unwrap();
    let scatters = &mut land.features.scatters;
    scatters.retain(|scatter| scatter.depth.is_some());
    land
}

pub(crate) fn registry() -> BlockRegistry {
    game_content::test_support::shipped_registry()
}

pub(crate) struct Net {
    pub(crate) server: App,
    pub(crate) client: App,
    /// The `Client` entity in `client`.
    pub(crate) client_entity: Entity,
    /// Its link entity in `server`.
    pub(crate) link: Entity,
    pub(crate) now: Instant,
    /// Server: the client's player is put back here before every step (a held position, so
    /// that gravity never moves it to another chunk).
    pub(crate) hold: Option<SubBlockPos>,
    /// A second sender of the server-to-client channel, so that the channel stays open when
    /// the server drops its end of the link: a stopping server can then tell the client only
    /// through its disconnect packets, as over UDP.
    pub(crate) _keep_open: Box<dyn std::any::Any>,
}

impl Net {
    pub(crate) fn step(&mut self) {
        if let Some(feet) = self.hold {
            self.teleport(feet);
        }
        self.now += TICK_DURATION;
        for app in [&mut self.client, &mut self.server] {
            app.insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
            app.update();
        }
    }

    /// One tick of the server alone: the client's app stands still, its link up, and its packets
    /// confirm nothing.
    pub(crate) fn server_step(&mut self) {
        self.now += TICK_DURATION;
        self.server
            .insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
        self.server.update();
    }

    /// Server: what the client has not confirmed.
    pub(crate) fn unconfirmed(&self) -> &UnconfirmedBytes {
        self.server
            .world()
            .get::<UnconfirmedBytes>(self.link)
            .unwrap()
    }

    /// Has the client's link cut off, as a client that asks for small answers and confirms none
    /// of them gets it (here they are sent at once, by the test); then the client confirms and
    /// receives all of them, so that only the server decides what it is sent from there. The
    /// link is refused by then.
    #[track_caller]
    pub(crate) fn cut_off(&mut self) {
        let answers = |net: &Self| {
            let received = net.client.world().resource::<Received>();
            let small = |m: &&WorldToClient| matches!(m, WorldToClient::SavesStopped);
            received.messages.iter().filter(small).count()
        };
        // Nothing else on its way: the small messages have the channel's next numbers.
        self.step_until(|net| {
            net.stream().chunks().queued_len() == 0 && net.unconfirmed().span() == 0
        });
        let mut sender = self
            .server
            .world_mut()
            .get_mut::<MessageSender<WorldToClient>>(self.link)
            .unwrap();
        for _ in 0..MAX_UNCONFIRMED_SPAN {
            sender.send::<WorldChannel>(WorldToClient::SavesStopped);
        }
        self.server_step();
        assert_eq!(self.unconfirmed().span(), MAX_UNCONFIRMED_SPAN);
        assert!(!self.stream().cut_off());
        self.server_step();
        assert!(self.stream().cut_off(), "cut off by their number");
        self.step_until(|net| net.unconfirmed().span() == 0);
        assert_eq!(answers(self), MAX_UNCONFIRMED_SPAN);
        assert_eq!(
            self.server.world().get::<LinkPhase>(self.link),
            Some(&LinkPhase::Refused(RefusalReason::Timeout))
        );
    }

    pub(crate) fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    #[track_caller]
    pub(crate) fn step_until(&mut self, done: impl FnMut(&mut Self) -> bool) {
        self.step_until_or(done, |_| String::new());
    }

    /// `step_until`, and on the deadline the panic tells what `describe` says of the state
    /// (to diagnose a wait that never ends instead of guessing).
    #[track_caller]
    pub(crate) fn step_until_or(
        &mut self,
        mut done: impl FnMut(&mut Self) -> bool,
        describe: impl Fn(&Self) -> String,
    ) {
        let deadline = std::time::Instant::now() + DEADLINE;
        while !done(&mut *self) {
            assert!(
                std::time::Instant::now() < deadline,
                "condition not reached after {DEADLINE:?}: {}",
                describe(self)
            );
            self.step();
        }
    }

    /// Server: holds the client's player in the middle of chunk `pos` (see `hold`).
    pub(crate) fn hold_in(&mut self, pos: ChunkPos) {
        let block = pos.block(LocalPos::new(16, 16, 16).unwrap());
        self.hold = Some(SubBlockPos::from_block(block));
    }

    /// Server: the chunk of the spawn point.
    pub(crate) fn spawn_chunk(&self) -> ChunkPos {
        self.server
            .world()
            .main_state::<SpawnPoint>()
            .unwrap()
            .0
            .block()
            .chunk()
    }

    /// The cylinder `interest` around `centre`.
    pub(crate) fn wanted(interest: Interest, centre: ChunkPos) -> BTreeSet<ChunkPos> {
        interest.wanted(centre).into_iter().collect()
    }

    /// Server: whether chunk `pos` is loaded.
    pub(crate) fn server_has(&self, pos: ChunkPos) -> bool {
        self.server
            .world()
            .main_state::<RealmBlocks>()
            .unwrap()
            .chunk(pos)
            .is_some()
    }

    /// Server: the client's chunk stream.
    pub(crate) fn stream(&self) -> ChunkStream {
        self.server
            .world()
            .get::<ChunkStream>(self.link)
            .unwrap()
            .clone()
    }

    /// Client: what it holds (received and not unloaded) and how many `ChunkData` it got.
    pub(crate) fn received(&self) -> (BTreeSet<ChunkPos>, usize) {
        let received = self.client.world().resource::<Received>();
        (received.held.clone(), received.chunk_data)
    }

    /// Client: sends `ChunkAck`s with these counts, in one frame.
    pub(crate) fn ack(&mut self, counts: &[u16]) {
        let mut sender = self
            .client
            .world_mut()
            .get_mut::<MessageSender<ClientIntent>>(self.client_entity)
            .unwrap();
        for &count in counts {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
        }
    }

    /// Client: sends `SetViewDistance` requests with these radii, in one frame.
    pub(crate) fn view(&mut self, radii: &[u8]) {
        let mut sender = self
            .client
            .world_mut()
            .get_mut::<MessageSender<ClientIntent>>(self.client_entity)
            .unwrap();
        for &chunks in radii {
            sender.send::<IntentChannel>(ClientIntent::SetViewDistance { chunks });
        }
    }

    /// Client: the `ViewDistance` answers received so far, in order.
    pub(crate) fn view_answers(&self) -> Vec<u8> {
        let received = self.client.world().resource::<Received>();
        received
            .messages
            .iter()
            .filter_map(|message| match message {
                WorldToClient::ViewDistance { chunks } => Some(*chunks),
                _ => None,
            })
            .collect()
    }

    /// Server: moves the client's player to `feet` (an admin teleport).
    pub(crate) fn teleport(&mut self, feet: SubBlockPos) {
        let link = self.link;
        let world = self.server.world_mut();
        let player = world
            .query::<(Entity, &ControlledBy)>()
            .iter(world)
            .find(|(_, owner)| owner.owner == link)
            .map(|(player, _)| player)
            .unwrap();
        world.get_mut::<SimPos>(player).unwrap().0 = feet;
    }
}

/// A temporary folder, removed when dropped (a failed test included). Integration tests do
/// not see the crate's `cfg(test)` helpers.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    /// An empty folder `voxel-connection-<name>-<process id>` in the system's temporary folder.
    pub(crate) fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("voxel-connection-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
