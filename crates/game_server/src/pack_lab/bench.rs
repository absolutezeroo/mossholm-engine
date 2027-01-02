//! Where a check is played: the whole server on a small land, without a network nor a database, and one player on a flat
//! floor. Its link is made by hand, as the tests of the edits make theirs: nothing comes from it and nothing leaves by
//! it, and what its client would have asked is put where the server keeps what it read.

use std::sync::Arc;

use bevy::ecs::system::RunSystemOnce as _;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_content::blocks::ServerRules;
use game_content::modes::ModeTable;
use game_net::{DEV_PRIVATE_KEY, PROTOCOL_ID, PlayerAction, PlayerGaze};
use game_persistence::{IdentityKey, IdentityProvider, PlayerSession};
use game_protocol::PlayerId;
use game_sim::{
    Bodies, GaugeNames, Items, PlayerMode, Statuses, TICK_DURATION, Tick, player_bundle,
};
use game_voxel::{BlockFlags, BlockId, BlockPos, BlockRegistry, SubBlockPos};
use game_worldgen::WorldGenerator;
use lightyear::prelude::server::{ClientOf, NetcodeConfig};
use lightyear::prelude::{ControlledBy, Lifetime};

use crate::ServerPlugin;
use crate::edit::{EditLimiter, EditLimits};
use crate::far::TileGenerator;
use crate::gauges::{GaugeRules, PlayerGauges};
use crate::gaze::SaidHand;
use crate::inventory::{Inventory, ItemIds, ItemSystem};
use crate::joining::insert_world_registry;
use crate::mechanisms::{ContentRules, TimedWorld};
use crate::realm::{MainState as _, RealmBlocks};
use crate::rights::ServerRights;
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::skies::{WorldDay, WorldWeather};
use crate::startup::{insert_content_rules, insert_loot, start_netcode};
use crate::world::{PackWorldgen, ServerWorld, SpawnPoint, WorldClock};

/// The world's seed, and how far around the player there is land, in chunks.
const SEED: u64 = 7;
const LAND: i32 = 1;
/// The half side of the floor, and how much air there is over it, in blocks.
const HALF_FLOOR: i32 = 4;
const AIR: i32 = 4;

/// A stack that a player has.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Lies {
    pub slot: u16,
    pub name: String,
    pub count: u16,
}

/// A server and its one player.
pub(super) struct Bench {
    app: App,
    now: Instant,
    /// Where the player stands.
    feet: SubBlockPos,
    /// The mode it is in: one where what it uses is paid for.
    mode: Option<PlayerMode>,
    link: Entity,
    player: Entity,
}

impl Bench {
    /// A server with the content of a world to be made of `blocks` and `content`, and its player. Why there is none, in
    /// words.
    pub(super) fn new(blocks: &BlockRegistry, content: &PackWorldgen) -> Result<Self, String> {
        let parts = &content.content;
        let mode = paying_mode(&parts.modes)?;
        let land = content.merged.as_ref().map_err(Clone::clone)?;
        let generator = || {
            WorldGenerator::with_fluids(SEED, land, blocks, &content.rules.fluids)
                .map_err(|error| format!("the land: {error}"))
        };

        // In the order of the binaries (`startup::insert_world`), without what a world on a disk has.
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, ServerPlugin));
        // To the tick: a check says when a block may go, and when it may not yet.
        app.insert_resource(EditLimits {
            mining_tolerance_ticks: 0,
            ..EditLimits::default()
        });
        let sky = parts.skies.world().map(|(_, rules)| rules);
        app.insert_main(WorldDay::first(sky, 0))
            .insert_main(WorldWeather::first(sky, [0; 32]));
        insert_world_registry(
            &mut app,
            blocks.clone(),
            parts.items.clone(),
            &parts.bodies,
            parts.screens.clone(),
            parts.skies.clone(),
            &parts.gauges,
            parts.recipes.clone(),
            parts.modes.clone(),
            &content.packs.ids,
        )
        .map_err(|error| format!("the content: {error}"))?;
        // Nothing here is old enough for time to have changed it.
        let world = TimedWorld::default();
        let rules = ContentRules::new(&content.rules, blocks, world);
        insert_content_rules(&mut app, Arc::new(rules));
        insert_loot(&mut app, &parts.loot, &content.biomes());
        app.insert_resource(ItemIds::default())
            .insert_main(TileGenerator::new(Arc::new(generator()?)));
        ServerWorld::new(generator()?, LAND)
            .map_err(|error| format!("the land: {error}"))?
            .insert_into(&mut app);
        app.finish();
        app.cleanup();
        let now = Instant::now();
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        // The ticks are lightyear's, which counts them once its server is started. No transport: nobody can join.
        start_netcode(
            &mut app,
            NetcodeConfig {
                protocol_id: PROTOCOL_ID,
                private_key: DEV_PRIVATE_KEY,
                // There is no address to check a token against.
                server_addr_check: false,
                ..NetcodeConfig::default()
            },
            (),
        );

        let feet = (app.world().main_state::<SpawnPoint>())
            .ok_or("the land has no place to start from")?
            .0;
        lay_floor(&mut app, feet, whole_block(blocks, &content.rules)?)?;
        let (link, player) = stand(&mut app, feet, mode)?;
        let mut bench = Self {
            app,
            now,
            feet,
            mode,
            link,
            player,
        };
        let before = bench.now_tick();
        bench.tick(2);
        if bench.now_tick() == before {
            return Err("the server does not count its ticks".to_owned());
        }
        Ok(bench)
    }

    /// Another player in the place of the last one: it has nothing, and each gauge as one who enters.
    pub(super) fn someone_new(&mut self) -> Result<(), String> {
        let world = self.app.world_mut();
        world.despawn(self.player);
        world.despawn(self.link);
        (self.link, self.player) = stand(&mut self.app, self.feet, self.mode)?;
        // What it holds is counted at the end of a tick.
        self.tick(1);
        Ok(())
    }

    /// Lets `ticks` ticks go by.
    pub(super) fn tick(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.now += TICK_DURATION;
            self.app
                .insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
            self.app.update();
        }
    }

    fn now_tick(&self) -> Tick {
        *self.app.world().resource::<Tick>()
    }

    /// Gives `count` of `item` to the player, as `/give` does, and says how many it had room for.
    pub(super) fn give(&mut self, item: &str, count: u32) -> u32 {
        let world = self.app.world_mut();
        let Some(kind) = world.resource::<Items>().id_of(item) else {
            return 0;
        };
        let player = self.player;
        let given = world.run_system_once(move |mut items: ItemSystem<'_, '_>| {
            items.give_now(player, kind, count)
        });
        given.ok().and_then(Result::ok).unwrap_or(0)
    }

    /// What the player has, in slot order.
    pub(super) fn stacks(&self) -> Vec<Lies> {
        let inventory = self.app.world().get::<Inventory>(self.player);
        let stacks = inventory.into_iter().flat_map(Inventory::all);
        let lies = stacks.map(|(slot, held)| Lies {
            slot,
            name: held.name.clone(),
            count: held.quantity.get(),
        });
        lies.collect()
    }
}

/// The first mode where what a player uses is paid for and a block takes its time; a world without modes is such a one.
pub(super) fn paying_mode(modes: &ModeTable) -> Result<Option<PlayerMode>, String> {
    if modes.iter().len() == 0 {
        return Ok(None);
    }
    let pays = |(_, rules): (&str, &game_content::modes::ModeRules)| {
        !rules.free_items && !rules.breaks_at_once && rules.builds
    };
    (modes.iter().position(pays))
        .and_then(|number| u8::try_from(number).ok())
        .map(|number| Some(PlayerMode(number)))
        .ok_or_else(|| "no mode of the packs has players pay for what they use".to_owned())
}

/// The first block that fills its cell, that a player may place, and that does not fall.
fn whole_block(blocks: &BlockRegistry, rules: &ServerRules) -> Result<BlockId, String> {
    let plain = BlockFlags::SOLID
        .union(BlockFlags::OPAQUE)
        .union(BlockFlags::PLACEABLE);
    (blocks.iter())
        .find(|(id, name, ..)| {
            blocks.is(*id, plain)
                && blocks.collision(*id).is_full()
                && !rules.falls.contains_key(*name)
        })
        .map(|(id, ..)| id)
        .ok_or_else(|| "no pack has a whole block to stand on".to_owned())
}

/// A floor of `block` under `feet`, and air over it, whatever the land was.
fn lay_floor(app: &mut App, feet: SubBlockPos, block: BlockId) -> Result<(), String> {
    let feet = feet.block();
    let mut land =
        (app.world_mut().main_state_mut::<RealmBlocks>()).ok_or("the server has no land")?;
    let side = -HALF_FLOOR..=HALF_FLOOR;
    for (x, z) in side.clone().flat_map(|x| side.clone().map(move |z| (x, z))) {
        for y in -1..AIR {
            let block = if y < 0 { block } else { BlockId::AIR };
            let cell = BlockPos::new(feet.x + x, feet.y + y, feet.z + z);
            land.set_block(cell, block)
                .ok_or("the floor does not fit in the land")?;
        }
    }
    Ok(())
}

/// A player at `feet` and the link it would be played by.
fn stand(
    app: &mut App,
    feet: SubBlockPos,
    mode: Option<PlayerMode>,
) -> Result<(Entity, Entity), String> {
    let player = PlayerId::new(1).ok_or("no number for the player")?;
    let identity = IdentityKey::dev_client(1);
    let world = app.world_mut();
    let rights = (world.resource::<ServerRights>()).rights_of(IdentityProvider::DevClient);
    let limiter = EditLimiter::new(*world.resource::<Tick>(), world.resource::<EditLimits>());
    let gauges = PlayerGauges::entering(
        &world.resource::<GaugeRules>().0,
        world.resource::<GaugeNames>(),
        &[],
        world.resource::<WorldClock>().ticks(),
    );
    let body = world.resource::<Bodies>().players();
    let link = world
        .spawn((ClientOf, limiter, LinkIdentity(identity.clone()), rights))
        .id();
    // As `joining` spawns one, but for what only a network or a database asks. Not placed (`Placing`): it stands there.
    let entity = world
        .spawn((
            player_bundle(feet),
            body,
            SessionPlayer {
                player,
                session: PlayerSession::FIRST,
            },
            ControlledBy {
                owner: link,
                lifetime: Lifetime::SessionBased,
            },
            (
                PlayerAction::default(),
                PlayerGaze::default(),
                SaidHand::default(),
            ),
            (Inventory::default(), gauges, Statuses::default()),
        ))
        .id();
    if let Some(mode) = mode {
        world.entity_mut(entity).insert(mode);
    }
    let mut sessions = world.resource_mut::<Sessions>();
    sessions.know(identity, player);
    sessions.mark_online(player, entity);
    Ok((link, entity))
}
