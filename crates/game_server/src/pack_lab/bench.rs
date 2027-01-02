//! Where a check is played: the whole server on a small land, without a network nor a database, and one player on a flat
//! floor. Its link is made by hand, as the tests of the edits make theirs: nothing comes from it and nothing leaves by
//! it, and what its client would have asked is put where the server keeps what it read.

use std::collections::BTreeSet;
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::ecs::system::RunSystemOnce as _;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_content::blocks::ServerRules;
use game_content::gauges::GaugeBounds;
use game_content::modes::ModeTable;
use game_net::{Act, DEV_PRIVATE_KEY, PROTOCOL_ID, PlayerAction, PlayerGaze};
use game_persistence::{IdentityKey, IdentityProvider, PlayerSession, StoredStack};
use game_protocol::{Edit, LyingEnd, PlayerId};
use game_sim::{
    Blocks, Bodies, EDIT_COOLDOWN_TICKS, GaugeNames, Items, PlayerMode, Statuses, TICK_DURATION,
    Tick, player_bundle,
};
use game_voxel::motion::Motion;
use game_voxel::registry::BlockType;
use game_voxel::{BlockFlags, BlockId, BlockPos, BlockRegistry, ChunkPos, ItemTypeId, SubBlockPos};
use game_worldgen::WorldGenerator;
use lightyear::prelude::server::{ClientOf, NetcodeConfig};
use lightyear::prelude::{ControlledBy, Lifetime};

use crate::ServerPlugin;
use crate::consuming::Consuming;
use crate::edit::{EditLimiter, EditLimits, HeldEdit, HeldEdits, HeldRequest};
use crate::far::TileGenerator;
use crate::gauges::{BodyRules, Dead, GaugeRules, Lasting, Moment, PlayerGauges};
use crate::gaze::SaidHand;
use crate::inventory::{Inventory, ItemIds, ItemSystem};
use crate::joining::insert_world_registry;
use crate::lying::Lying;
use crate::mechanisms::{ContentRules, TimedWorld};
use crate::realm::{MainState as _, RealmBlocks};
use crate::rights::ServerRights;
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::skies::{WorldDay, WorldWeather};
use crate::startup::{insert_content_rules, insert_loot, start_netcode};
use crate::world::{PackWorldgen, ServerWorld, SpawnPoint, WorldClock, WorldContent};

/// The world's seed, and how far around the player there is land, in chunks.
const SEED: u64 = 7;
const LAND: i32 = 1;
/// The half side of the floor, walls included, and how much air there is over it, in blocks.
const HALF_FLOOR: i32 = 4;
const AIR: i32 = 4;
/// How far from the player the block that it mines is, in blocks: within reach, and what comes out of it lies out of
/// its way.
const WORK: i32 = 3;

/// A stack that a player has.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Lies {
    pub slot: u16,
    pub name: String,
    pub count: u16,
    /// How many of its uses are taken.
    pub wear: u16,
}

/// A block that a tool is tried on.
pub(super) struct Target {
    kind: BlockId,
    /// Its name.
    pub block: String,
    /// How long it takes to an ordinary hand.
    pub ticks: u16,
}

/// A server and its one player.
pub(super) struct Bench {
    app: App,
    now: Instant,
    /// Where the player stands.
    feet: SubBlockPos,
    /// What the floor is made of.
    floor: BlockId,
    /// The mode it is in: one where what it uses is paid for.
    mode: Option<PlayerMode>,
    link: Entity,
    player: Entity,
    /// The number of the last edit it asked for.
    asked: u32,
}

impl Bench {
    /// A server with the content of a world to be made of `blocks` and `content`, and its player. Why there is none, in
    /// words.
    pub(super) fn new(blocks: &BlockRegistry, content: &PackWorldgen) -> Result<Self, String> {
        // Without `..`, as `startup::insert_world`: what a pack brings more goes in here too, or is said to be of no use.
        let WorldContent {
            items,
            bodies,
            loot,
            recipes,
            realms,
            modes,
            screens,
            skies,
            gauges,
            // The player makes none.
            emotes: _,
            // None lives here.
            creatures: _,
            // None runs here.
            scripts: _,
            // No world was made before.
            renames: _,
        } = &content.content;
        let mode = paying_mode(modes)?;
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
        let sky = skies.world().map(|(_, rules)| rules);
        app.insert_main(WorldDay::first(sky, 0))
            .insert_main(WorldWeather::first(sky, [0; 32]));
        insert_world_registry(
            &mut app,
            blocks.clone(),
            items.clone(),
            bodies,
            screens.clone(),
            skies.clone(),
            gauges,
            recipes.clone(),
            modes.clone(),
            &content.packs.ids,
        )
        .map_err(|error| format!("the content: {error}"))?;
        // What they give whoever is in them, nothing else gives: so it is here, where nobody goes to them.
        if let Some(mut rules) = app.world_mut().get_resource_mut::<BodyRules>() {
            rules.give_realms(realms);
        }
        // Nothing here is old enough for time to have changed it.
        let world = TimedWorld::default();
        let rules = ContentRules::new(&content.rules, blocks, world);
        insert_content_rules(&mut app, Arc::new(rules));
        insert_loot(&mut app, loot, &content.biomes());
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
        let floor = whole_block(blocks, &content.rules)?;
        lay_floor(&mut app, feet, floor)?;
        let (link, player) = stand(&mut app, feet, mode)?;
        let mut bench = Self {
            app,
            now,
            feet,
            floor,
            mode,
            link,
            player,
            asked: 0,
        };
        let before = bench.now_tick();
        bench.tick(2);
        if bench.now_tick() == before {
            return Err("the server does not count its ticks".to_owned());
        }
        Ok(bench)
    }

    /// Another player in the place of the last one: it has nothing, and each gauge as one who enters. What the last one
    /// left is gone: the floor is laid again, and nothing lies on it.
    pub(super) fn someone_new(&mut self) -> Result<(), String> {
        let world = self.app.world_mut();
        world.despawn(self.player);
        world.despawn(self.link);
        self.sweep();
        lay_floor(&mut self.app, self.feet, self.floor)?;
        (self.link, self.player) = stand(&mut self.app, self.feet, self.mode)?;
        // What it holds is counted at the end of a tick.
        self.tick(1);
        Ok(())
    }

    /// Takes away the stacks that lie in the chunks of the floor.
    fn sweep(&mut self) {
        let feet = self.feet.block();
        let sides = [-HALF_FLOOR, HALF_FLOOR];
        let corners = sides.into_iter().flat_map(|x| {
            let of_side = sides.into_iter();
            of_side.flat_map(move |z| [-1, AIR].map(|y| (x, y, z)))
        });
        let chunks: BTreeSet<ChunkPos> = corners
            .map(|(x, y, z)| BlockPos::new(feet.x + x, feet.y + y, feet.z + z).chunk())
            .collect();
        let Some(mut lying) = self.app.world_mut().main_state_mut::<Lying>() else {
            return;
        };
        for chunk in chunks {
            let there: Vec<_> = lying.in_chunk(chunk).map(|(_, id)| id).collect();
            for id in there {
                lying.remove(id, LyingEnd::Destroyed);
            }
        }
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
            wear: held.wear,
        });
        lies.collect()
    }

    /// The stack in `slot`.
    pub(super) fn slot(&self, slot: u16) -> Option<Lies> {
        self.stacks().into_iter().find(|lies| lies.slot == slot)
    }

    /// Has the player hold one `item` with `wear` uses taken, and nothing else: as a player is loaded, and not by the item
    /// system, since nothing here is saved and no player ever gets a worn item in one go.
    pub(super) fn hold(&mut self, item: &str, wear: u16) -> Result<(), String> {
        let world = self.app.world_mut();
        let id = world.resource_mut::<ItemIds>().allocate();
        let stack = StoredStack {
            item: id.ok_or("no number is left for an item")?,
            name: item.to_owned(),
            quantity: NonZeroU16::MIN,
            slot: 0,
            wear,
            data: None,
            inside: Vec::new(),
        };
        let inventory = Inventory::from_stored(vec![stack]);
        world.entity_mut(self.player).insert(inventory);
        Ok(())
    }

    /// The type of what is in the player's hand, which is its first slot.
    fn in_hand(&self) -> Option<ItemTypeId> {
        let held = self.slot(0)?;
        self.app.world().resource::<Items>().id_of(&held.name)
    }

    /// The first block, by name, that asks for a tool of `class` and for which `tier` is enough.
    pub(super) fn target(
        &self,
        class: &str,
        tier: u8,
        rules: &ServerRules,
    ) -> Result<Target, String> {
        let blocks = &self.app.world().resource::<Blocks>().0;
        let (mut asked, mut targets) = (false, Vec::new());
        for block in (0..=u16::MAX).map(BlockType).take(blocks.type_count()) {
            let Some(mining) = blocks.type_mining(block) else {
                continue;
            };
            if mining.tool.as_deref() != Some(class) {
                continue;
            }
            asked = true;
            let Some((name, kind)) = blocks.type_name(block).zip(blocks.default_state(block))
            else {
                continue;
            };
            // What a container holds comes out with it: a plainer block is as good.
            let plain = blocks.type_multi_cell(block).is_none()
                && blocks.is(kind, BlockFlags::BREAKABLE)
                && !rules.containers.contains_key(name);
            if plain && mining.tier <= tier {
                targets.push(Target {
                    kind,
                    block: name.to_owned(),
                    ticks: mining.ticks,
                });
            }
        }
        let first = (targets.into_iter()).min_by(|a, b| a.block.cmp(&b.block));
        first.ok_or_else(|| {
            if asked {
                format!("no block that a tier of {tier} is enough for asks for the class `{class}`")
            } else {
                format!("no block asks for the class `{class}`")
            }
        })
    }

    /// The cell of the block that the player mines.
    fn work_cell(&self) -> BlockPos {
        let feet = self.feet.block();
        BlockPos::new(feet.x + WORK, feet.y, feet.z)
    }

    /// Puts `block` in the cell to be mined. Behind the edits' back: no block hears of it, nor what it would do as it is
    /// placed.
    fn put(&mut self, block: BlockId) {
        let cell = self.work_cell();
        if let Some(mut land) = self.app.world_mut().main_state_mut::<RealmBlocks>() {
            land.set_block(cell, block);
        }
    }

    /// Whether the cell holds such a block, whatever its state.
    fn is_there(&self, target: &Target) -> bool {
        let world = self.app.world();
        let blocks = &world.resource::<Blocks>().0;
        let there =
            (world.main_state::<RealmBlocks>()).and_then(|land| land.block(self.work_cell()));
        there.and_then(|there| blocks.block_type(there)) == blocks.block_type(target.kind)
    }

    /// The player mines `target`, put there anew, with what it has in hand, and breaks it `after` ticks after it began.
    /// Whether it went.
    pub(super) fn mine(&mut self, target: &Target, after: u32) -> bool {
        self.put(target.kind);
        // The edit before counts no more, and what is in hand is counted.
        self.tick(EDIT_COOLDOWN_TICKS);
        let (block, item) = (self.work_cell(), self.in_hand());
        self.ask(HeldRequest::Mine { block, item });
        // Applied once the first of them is over: the time runs from there.
        self.tick(after);
        self.asked = self.asked.wrapping_add(1);
        let (seq, edit) = (self.asked, Edit::Break { block });
        self.ask(HeldRequest::Edit { seq, edit });
        self.tick(1);
        let went = !self.is_there(target);
        // What it costs is taken.
        self.tick(1);
        went
    }

    /// Puts `request` where the server keeps what a client sent.
    fn ask(&mut self, request: HeldRequest) {
        let tick = self.now_tick();
        if let Some(mut held) = self.app.world_mut().get_mut::<HeldEdits>(self.link) {
            // Nothing else waits there: there is room.
            let _ = held.push(HeldEdit { tick, request });
        }
    }

    /// A tick goes by, in which the player begins to consume what it has in hand. Whether it did: the time it takes runs
    /// from this tick.
    pub(super) fn consume(&mut self) -> bool {
        let (tick, item) = (self.now_tick(), self.in_hand());
        if let Some(mut consuming) = self.app.world_mut().get_mut::<Consuming>(self.player) {
            consuming.ask(tick, item);
        }
        self.tick(1);
        let action = self.app.world().get::<PlayerAction>(self.player);
        action.is_some_and(|action| matches!(action.act, Act::Consuming { .. }))
    }

    /// The number of the gauge `name` and its bounds, in thousandths.
    fn gauge_kind(&self, name: &str) -> Option<(usize, GaugeBounds)> {
        let names = self.app.world().resource::<GaugeNames>();
        let number = names.number(name)?;
        Some((number, names.get(number)?.1))
    }

    /// The bounds of the gauge `name`, in thousandths.
    pub(super) fn bounds(&self, name: &str) -> Option<GaugeBounds> {
        Some(self.gauge_kind(name)?.1)
    }

    /// The most that the player may have of the gauge `name` now, in thousandths.
    pub(super) fn most(&self, name: &str) -> Option<i32> {
        let (number, _) = self.gauge_kind(name)?;
        (self.app.world().get::<PlayerGauges>(self.player)?).max(number)
    }

    /// What the player has of the gauge `name`, in thousandths.
    pub(super) fn gauge(&self, name: &str) -> Option<i32> {
        let (number, _) = self.gauge_kind(name)?;
        let world = self.app.world();
        let now = world.resource::<WorldClock>().ticks();
        let gauges = world.get::<PlayerGauges>(self.player)?;
        gauges.value(&world.resource::<GaugeRules>().0, number, now)
    }

    /// Has the player have `value` thousandths of the gauge `name`.
    pub(super) fn set_gauge(&mut self, name: &str, value: i32) {
        let Some((number, _)) = self.gauge_kind(name) else {
            return;
        };
        let player = self.player;
        let set = move |clock: Res<'_, WorldClock>,
                        rules: Res<'_, GaugeRules>,
                        mut gauges: Query<'_, '_, &mut PlayerGauges>| {
            if let Ok(mut gauges) = gauges.get_mut(player) {
                gauges.set(&rules, number, value, clock.ticks());
            }
        };
        // It asks for what every server has: it always runs.
        let _ = self.app.world_mut().run_system_once(set);
    }

    /// Gives the status `name` to the player, for as long as its file says; whether it has it.
    pub(super) fn give_status(&mut self, name: &str) -> bool {
        let (player, name) = (self.player, name.to_owned());
        let give =
            move |(tick, clock): (Res<'_, Tick>, Res<'_, WorldClock>),
                  (rules, bodies): (Res<'_, GaugeRules>, Res<'_, BodyRules>),
                  mut players: Query<'_, '_, (&mut PlayerGauges, &mut Statuses)>| {
                let Some(status) = bodies.statuses.number(&name) else {
                    return false;
                };
                let Ok((mut gauges, mut statuses)) = players.get_mut(player) else {
                    return false;
                };
                Lasting {
                    bodies: &bodies,
                    rules: &rules,
                    gauges: &mut gauges,
                    statuses: &mut statuses,
                    at: Moment::after(*tick, *clock),
                }
                .give(status, None)
            };
        (self.app.world_mut().run_system_once(give)).unwrap_or(false)
    }

    /// For how many ticks the player still has the status `name`, `Some(None)` for one that only something else ends;
    /// `None` when it has it not.
    pub(super) fn status(&self, name: &str) -> Option<Option<u32>> {
        let next = Tick(self.now_tick().0.wrapping_add(1));
        let statuses = self.app.world().get::<Statuses>(self.player)?;
        let held = (statuses.iter()).find(|held| held.name.as_str() == name)?;
        held.holds(next).then(|| held.left(next))
    }

    pub(super) fn is_dead(&self) -> bool {
        self.app.world().get::<Dead>(self.player).is_some()
    }
}

/// The first mode where what a player uses is paid for, a block takes its time and harm takes something; a world without
/// modes is such a one.
pub(super) fn paying_mode(modes: &ModeTable) -> Result<Option<PlayerMode>, String> {
    if modes.iter().len() == 0 {
        return Ok(None);
    }
    let pays = |(_, rules): (&str, &game_content::modes::ModeRules)| {
        !rules.free_items && !rules.breaks_at_once && rules.builds && rules.harmed
    };
    (modes.iter().position(pays))
        .and_then(|number| u8::try_from(number).ok())
        .map(|number| Some(PlayerMode(number)))
        .ok_or_else(|| "no mode of the packs has players pay for what they use".to_owned())
}

/// The first block that fills its cell, that a player may place, and that does nothing: it neither falls nor answers to
/// anything, and does nothing to who stands on it.
fn whole_block(blocks: &BlockRegistry, rules: &ServerRules) -> Result<BlockId, String> {
    let plain = BlockFlags::SOLID
        .union(BlockFlags::OPAQUE)
        .union(BlockFlags::PLACEABLE);
    (blocks.iter())
        .find(|(id, name, ..)| {
            blocks.is(*id, plain)
                && blocks.collision(*id).is_full()
                && !rules.falls.contains_key(*name)
                && !rules.collapse.contains_key(*name)
                && !rules.touch.contains_key(*name)
                && !rules.leads.contains_key(*name)
                && !rules.responds.types.contains_key(*name)
                && blocks.motion(*id) == Motion::default()
        })
        .map(|(id, ..)| id)
        .ok_or_else(|| "no pack has a whole block to stand on".to_owned())
}

/// A floor of `block` under `feet`, walls around it so that no fluid comes in, and air between, whatever the land was.
fn lay_floor(app: &mut App, feet: SubBlockPos, block: BlockId) -> Result<(), String> {
    let feet = feet.block();
    let mut land =
        (app.world_mut().main_state_mut::<RealmBlocks>()).ok_or("the server has no land")?;
    let side = -HALF_FLOOR..=HALF_FLOOR;
    for (x, z) in side.clone().flat_map(|x| side.clone().map(move |z| (x, z))) {
        for y in -1..AIR {
            let filled = y < 0 || x.abs() == HALF_FLOOR || z.abs() == HALF_FLOOR;
            let block = if filled { block } else { BlockId::AIR };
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
