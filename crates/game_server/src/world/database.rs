//! The world's database (`<world folder>/world.sqlite`, `reports/Persistence.md` step S4a-2,
//! ADR 0006 amendment of 2026-12-10), opened right after the world folder, before the
//! registry exists: [`open_world_database`] starts its writer thread (`game_persistence`),
//! resolves the world's block ids from its name table (ADR 0009), records the content hash
//! (ADR 0012) in `world_meta` and reads the world's clock there (ADR 0052). Start-up only: the
//! blocking calls happen before the app runs (INV-09).
//!
//! What it gives:
//!
//! - [`LoadedWorld`]: what generation and the app need (the `world.ron` settings, the world's
//!   [`BlockRegistry`], the [`WorldDatabase`] resource: the tick's side of the database).
//! - [`WorldCloser`]: the writer thread and the world's lock, kept by whoever runs the app and
//!   closed after it returns, writer first: the world stays locked until its database is
//!   flushed and closed.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bevy::ecs::message::MessageUpdateSystems;
use bevy::prelude::*;
use game_content::{
    ContentHash,
    blocks::{BlockTableError, FluidRule, HowResolved, Resolution},
    bodies::PackBodies,
    gauges::{GaugeTable, PackGauges},
    items::ItemRegistry,
    modes::ModeTable,
    pack::OnDeath,
    recipes::RecipeTable,
    screens::ScreenDefs,
    skies::PackSkies,
    worldgen::WorldgenSettings,
};
use game_persistence::{
    ChunkLoads, DbClient, DbError, MetaKey, OpenError, PlayerLoads, Reply, WorldDb, WriterThread,
};
use game_protocol::PlayerId;
use game_voxel::BlockRegistry;
use game_worldgen::{WorldGenError, WorldGenerator};

use super::started::{LostDatabase, mark_started, refuse_lost_database};
use super::{OpenedWorld, WorldClock, WorldLock, WorldMeta};
use crate::{
    ItemIds, PackScreens, PlayerIds, PlayersHarmPlayers, ServerConfig, WorldDay, WorldWeather,
};

/// The world's database file, next to `world.ron`.
pub const DATABASE_FILE: &str = "world.sqlite";

/// The tick's side of the world database: requests queued with `try_send`, replies drained
/// once per tick (by [`drain_replies`] until a system of its own reads them). Never a blocking
/// call in a system.
#[derive(Resource, Debug)]
pub struct WorldDatabase(pub DbClient);

/// The world database's chunk loads, cloned into each acquire task (`world/acquire.rs`):
/// a load is awaited on the generation pool, never in a system. Absent (tests), chunks are
/// only generated.
#[derive(Resource, Clone, Debug)]
pub struct WorldLoads(pub ChunkLoads);

/// The world database's player loads, started by the joins without waiting and
/// polled once per tick. Absent (tests), players are never loaded: each identity
/// is a new player for the run.
#[derive(Resource, Clone, Debug)]
pub struct WorldPlayerLoads(pub PlayerLoads);

/// An opened world, ready to generate and run.
#[derive(Debug)]
pub struct LoadedWorld {
    /// `worlds_dir/world_name`.
    pub dir: PathBuf,
    /// Its `world.ron`.
    pub meta: WorldMeta,
    /// The settings it generates with (its snapshot).
    pub worldgen: WorldgenSettings,
    /// `world.ron` was written by this start.
    pub created: bool,
    /// The world's blocks, by the ids of its name table: the registry of the server **and**
    /// of the single player's client (ADR 0009).
    pub registry: BlockRegistry,
    /// Insert it in the server app.
    pub database: WorldDatabase,
    /// The world's clock where it was left: insert it with the database. Without it the
    /// clock would start again at 0, and the first tick saved would stop the saves
    /// (`DbError::ClockBack`).
    pub clock: WorldClock,
    /// What the hour is computed from (ADR 0080): insert it with the clock.
    pub day: WorldDay,
    /// What the weather is computed from (ADR 0081): insert it with the clock.
    pub weather: WorldWeather,
    /// Whether players may harm one another (ADR 0101): insert it with the clock.
    pub players_harm: PlayersHarmPlayers,
    /// The chunk load queue: insert it in the server app too.
    pub loads: WorldLoads,
    /// The player loads and the `PlayerId` allocator, from the database's floor: insert both in the
    /// server app too.
    pub player_loads: WorldPlayerLoads,
    pub player_ids: PlayerIds,
    /// The ids of new item stacks, from a block the database reserved: insert it too.
    pub item_ids: ItemIds,
    /// The chunks with stacks lying in them (ADR 0091): insert it before the spawn area goes in.
    pub lying: crate::lying::Lying,
    /// What the blocks that went are to leave still (ADR 0092): insert it with [`Self::lying`].
    pub owed: crate::inventory::OwedGives,
    /// The chunks with creatures in them (ADR 0096), and the land that was given its own: likewise.
    pub creatures_there: crate::creatures::Creatures,
    /// What opening found, for [`crate::log_world`].
    pub report: DatabaseReport,
    /// What the content's blocks do on their own, on the world's ids: [`crate::insert_content_rules`].
    pub content_rules: Arc<crate::mechanisms::ContentRules>,
    /// The content's item types (ADR 0023): sent to clients with the registry.
    pub items: ItemRegistry,
    /// The content's bodies (ADR 0055), as `items`.
    pub bodies: PackBodies,
    /// The content's emotes (ADR 0074): [`crate::insert_emotes`].
    pub emotes: game_content::emotes::PackEmotes,
    /// The content's creatures (ADR 0096): [`crate::insert_creatures`].
    pub creatures: game_content::creatures::PackCreatures,
    /// What the content's blocks give when they go (ADR 0092): [`crate::insert_loot`].
    pub loot: game_content::loot::PackLoot,
    /// The content's recipes (ADR 0092), as `items`.
    pub recipes: RecipeTable,
    /// The content's modes (ADR 0099), as `items`.
    pub modes: ModeTable,
    /// The content's scripts (ADR 0050): [`crate::insert_scripts`].
    pub scripts: Vec<game_content::scripts::PackScript>,
    /// What the scripts' packs keep in this world, for [`crate::insert_scripts`].
    pub mod_data: Vec<game_persistence::ModEntry>,
    /// The content's screens (ADR 0071), as `items`.
    pub screens: PackScreens,
    /// The content's skies (ADR 0080), as `items`.
    pub skies: PackSkies,
    /// The content's gauges (ADR 0086), as `items`.
    pub gauges: PackGauges,
    /// The ids of the packs it was loaded from ([`crate::WorldPacks::ids`]), as `items`.
    pub packs: Vec<String>,
    /// The content's fluids by block type name, spreading as when the world was made:
    /// [`Self::generator`].
    pub fluids: std::collections::BTreeMap<String, game_content::blocks::FluidRule>,
}

impl LoadedWorld {
    /// The world's generator: its own seed, settings and block ids, never the configuration's.
    pub fn generator(&self) -> Result<WorldGenerator, WorldGenError> {
        WorldGenerator::with_fluids(self.meta.seed, &self.worldgen, &self.registry, &self.fluids)
    }
}

/// What opening the database found, logged once logging is up.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DatabaseReport {
    /// `world.sqlite` was created by this start.
    pub created: bool,
    /// The version of the SQLite library the database runs on.
    pub sqlite_version: String,
    /// Names given a new id by this start (none on a reopened world with the same content).
    pub new_blocks: Vec<String>,
    /// Names of the world no pack defines anymore, kept as placeholders.
    pub placeholders: Vec<String>,
    /// Rows of the world's block table that resolve to another key than their own (ADR 0033: a
    /// renamed block, a property added, removed or changed, a row sharing a
    /// state), in id order.
    pub resolutions: Vec<Resolution>,
    /// The content hash of the world's registry, stored in `world_meta`.
    pub content_hash: ContentHash,
    /// That hash against the one stored when the world was last opened.
    pub content: ContentChange,
    /// That hash is the one the world was made with: what the generator writes follows the
    /// blocks' rules. `false` for good once the content changed (a chunk nobody visited since is
    /// still to be generated and judged), and for a world too old to tell.
    pub content_as_made: bool,
    /// What a flow reads of the blocks the land is made of is what it read when the world was made
    /// (`game_content::worldgen::fluid_rest_hash`): the fluid the generator lays has nothing to do. For a world
    /// too old to tell, as [`Self::content_as_made`].
    pub fluid_as_made: bool,
    /// The version of the generator that made the world (its `world.ron`).
    pub made_by: u32,
    /// The one that makes the land nobody went to: another once a person agreed to it
    /// ([`super::accept_new_land`]).
    pub land_version: u32,
    /// Why the day the world kept could not be read: it begins one again.
    pub day_unread: Option<String>,
    /// Why the weather the world kept could not be read: it has another one.
    pub weather_unread: Option<String>,
    /// Why what the world says of players harming one another could not be read.
    pub players_harm_unread: Option<String>,
    /// The weathers asked for in this world that no pack gives any more.
    pub weathers_gone: Vec<String>,
    /// When a cheat was first used in this world (`world_meta` `cheats_used`, UTC), if ever
    /// (ADR 0031).
    pub cheats_used: Option<String>,
}

/// The opened world's own rules, for [`crate::insert_world_rules`] (ADR 0031).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WorldRules {
    /// Its `world.ron`'s `allow_cheats`.
    pub allow_cheats: bool,
    /// Its `world.ron`'s `on_death`.
    pub on_death: OnDeath,
    /// The mode its players start in (ADR 0099): the one its `world.ron` names, or for one that names none,
    /// or one no pack has any more, what [`ModeTable::of_unnamed_world`] says.
    pub mode: Option<u8>,
    /// Its database records a cheat used.
    pub cheats_used: bool,
    /// The next player id this world gives (every smaller one is one of its players); `None`
    /// once all are given. `server.ron`'s `admins` only names players below it.
    pub next_player: Option<PlayerId>,
}

impl LoadedWorld {
    /// This world's rules: take them before moving its resources into the app.
    pub fn rules(&self) -> WorldRules {
        WorldRules {
            allow_cheats: self.meta.allow_cheats,
            on_death: self.meta.on_death,
            mode: self.meta.mode_among(&self.modes),
            cheats_used: self.report.cheats_used.is_some(),
            next_player: self.player_ids.next(),
        }
    }
}

/// The content hash against the one stored when the world was last opened.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ContentChange {
    /// No hash stored yet: a new world (or one made before its database existed).
    First,
    Same,
    /// Blocks were added, removed or changed since.
    Changed {
        previous: String,
    },
}

/// Closes the world after the app has returned: flushes and joins the database writer, then
/// releases the lock. Dropping it does the same (logging an error instead of returning it).
#[derive(Debug)]
#[must_use = "close the world after the app has returned"]
pub struct WorldCloser {
    // Field order is drop order: the writer is joined before the lock is released.
    writer: WriterThread,
    lock: WorldLock,
}

impl WorldCloser {
    /// The writer's last checkpoint and join, then the lock released.
    pub fn close(self) -> Result<(), DbError> {
        self.close_with(|| None)
    }

    /// As [`Self::close`], and between the two, once everything is saved, gives the world the picture
    /// `picture` returns (`super::preview`), a PNG file, if any. One that cannot be written is logged: the
    /// world is closed as well as without it.
    pub fn close_with(self, picture: impl FnOnce() -> Option<Vec<u8>>) -> Result<(), DbError> {
        let Self { writer, lock } = self;
        let closed = writer.shutdown();
        if closed.is_ok()
            && let Some(dir) = lock.path().parent()
            && let Some(bytes) = picture()
            && let Err(error) = super::preview::write(dir, &bytes)
        {
            warn!("the world is saved, but not its new picture: {error}");
        }
        drop(lock);
        closed
    }

    /// The locked `world.lock`.
    pub fn lock_path(&self) -> &std::path::Path {
        self.lock.path()
    }
}

/// An opened world and its closer.
#[derive(Debug)]
pub struct OpenedStore {
    pub world: LoadedWorld,
    pub closer: WorldCloser,
}

/// Why the world database could not be opened or its block table resolved. Each names the
/// file.
#[derive(Debug, thiserror::Error)]
pub enum WorldDatabaseError {
    #[error(transparent)]
    Lost(#[from] LostDatabase),
    #[error(transparent)]
    Open(#[from] OpenError),
    #[error("{}: {source}", .path.display())]
    Request { path: PathBuf, source: DbError },
    #[error(
        "{}: {source}\nThe world's block table is damaged: restore a backup of the world",
        .path.display()
    )]
    Table {
        path: PathBuf,
        source: BlockTableError,
    },
    #[error("the operating system gives no random number for the world's weather: {0}")]
    Random(String),
}

/// Opens (or creates) the database of the world `world` (opened and locked by
/// [`super::open_world`]), with the blocks of `content` (the content packs' registry):
///
/// 1. the writer thread, PRAGMAs, integrity check and migrations ([`WorldDb::open`]), then the
///    world's clock: one that cannot be read refuses the world before anything but the migrations is written;
/// 2. the world's ids: its name table read, resolved against `content`
///    ([`game_content::blocks::assign_block_ids`]: known names keep their id, new ones are appended,
///    missing ones become placeholders), the new rows committed before anything uses them;
/// 3. the content hash of the resulting registry compared with the stored one and stored, and
///    with the one the world was made with, stored once; the same for what keeps its generated
///    fluid at rest;
/// 4. the world marked as started ([`super::STARTED_FILE`]).
///
/// A world started before whose database is gone is refused before anything is made
/// ([`LostDatabase`]). Blocking, start-up only. On an error the writer is joined and the lock
/// released.
pub fn open_world_database(
    config: &ServerConfig,
    world: OpenedWorld,
    content: &BlockRegistry,
) -> Result<OpenedStore, WorldDatabaseError> {
    let OpenedWorld {
        dir,
        meta,
        worldgen,
        created,
        lock,
        rules,
        items,
        bodies,
        emotes,
        creatures,
        loot,
        recipes,
        modes,
        scripts,
        screens,
        skies,
        gauges,
        packs,
    } = world;
    refuse_lost_database(&dir)?;
    let path = dir.join(DATABASE_FILE);
    let WorldDb {
        mut client,
        writer,
        info,
        loads,
        player_loads,
    } = WorldDb::open(&path, config.database_settings())?;
    // From here an error drops the closer: writer joined, then lock released.
    let closer = WorldCloser { writer, lock };
    let request = |source| WorldDatabaseError::Request {
        path: path.clone(),
        source,
    };
    let clock = WorldClock::saved(&mut client).map_err(request)?;
    client
        .release_timed_blocking(clock.ticks())
        .map_err(request)?;
    let table = client.block_names_blocking().map_err(request)?;
    let blocks = game_content::blocks::assign_block_ids(content, &table).map_err(|source| {
        WorldDatabaseError::Table {
            path: path.clone(),
            source,
        }
    })?;
    let new_blocks = blocks.new_rows.iter().map(|row| row.name.clone()).collect();
    if !blocks.new_rows.is_empty() {
        client
            .record_block_names_blocking(blocks.new_rows)
            .map_err(request)?;
    }
    let content_hash = game_content::content_hash(
        &blocks.registry,
        &items,
        &bodies,
        &screens.defs,
        &skies,
        &gauges.table(),
        &recipes,
        &modes,
    );
    let hash_text = content_hash.to_string();
    let content_change = match client
        .meta_blocking(MetaKey::ContentHash)
        .map_err(request)?
    {
        None => ContentChange::First,
        Some(previous) if previous == hash_text => ContentChange::Same,
        Some(previous) => ContentChange::Changed { previous },
    };
    // The blocks alone: what the generator writes follows no rule of the items, the bodies, the
    // screens, the skies, the gauges, the recipes or the modes.
    let blocks_hash = game_content::content_hash(
        &blocks.registry,
        &ItemRegistry::default(),
        &PackBodies::default(),
        &ScreenDefs::default(),
        &PackSkies::default(),
        &GaugeTable::default(),
        &RecipeTable::default(),
        &ModeTable::default(),
    );
    let blocks_hash = blocks_hash.to_string();
    let rest_by = |fluids: &BTreeMap<String, FluidRule>| {
        let texts = meta.worldgen_fragments.iter().map(|part| &*part.text);
        game_content::worldgen::fluid_rest_hash(
            texts.chain([&*meta.worldgen]),
            &blocks.registry,
            fluids,
            &rules.floodable,
        )
    };
    let fluid_rest = rest_by(&rules.fluids);
    // What a world learns is what its generator lays fluid by: spreading as when it was made, which
    // may no longer be the packs' way.
    let made_rest = || rest_by(&meta.fluids_as_made(rules.fluids.clone()));
    let content_as_made = if content_change == ContentChange::First {
        // Before the other hash: stopped in between, the world is still a new one.
        client
            .set_meta_blocking(MetaKey::CreationContentHash, blocks_hash)
            .map_err(request)?;
        client
            .set_meta_blocking(MetaKey::FluidRestHash, made_rest())
            .map_err(request)?;
        true
    } else {
        let made_with = client
            .meta_blocking(MetaKey::CreationContentHash)
            .map_err(request)?;
        made_with.as_deref() == Some(blocks_hash.as_str())
    };
    let rested = client
        .meta_blocking(MetaKey::FluidRestHash)
        .map_err(request)?;
    let fluid_as_made = match rested {
        Some(rested) => rested == fluid_rest,
        // Made before the fingerprint was kept: known from now on if its blocks are still the first.
        None if content_as_made => {
            let made = made_rest();
            let as_made = made == fluid_rest;
            client
                .set_meta_blocking(MetaKey::FluidRestHash, made)
                .map_err(request)?;
            as_made
        }
        None => false,
    };
    let made_by = meta.worldgen_algorithm;
    let land_version = client
        .meta_blocking(MetaKey::LandVersion)
        .and_then(|text| super::new_land::land_version(text.as_deref(), made_by))
        .map_err(request)?;
    if content_change != ContentChange::Same {
        client
            .set_meta_blocking(MetaKey::ContentHash, hash_text)
            .map_err(request)?;
    }
    let cheats_used = client.meta_blocking(MetaKey::CheatsUsed).map_err(request)?;
    let kept = client.meta_blocking(MetaKey::DayAnchor).map_err(request)?;
    let sky = skies.world().map(|(_, rules)| rules);
    let (day, day_unread) = WorldDay::opened(kept.as_deref(), sky, clock.ticks());
    // Kept from the first opening: a pack that changes its day later moves no hour.
    if let Ok(record) = day.record()
        && kept.as_deref() != Some(record.as_str())
    {
        client
            .set_meta_blocking(MetaKey::DayAnchor, record)
            .map_err(request)?;
    }
    let kept = client.meta_blocking(MetaKey::Weather).map_err(request)?;
    let secret = lightyear::netcode::try_generate_key()
        .map_err(|error| WorldDatabaseError::Random(format!("{error:?}")))?;
    let remembered = config.timed_max_unloaded_ticks.value.into();
    let (weather, weather_unread) = WorldWeather::opened(kept.as_deref(), sky, secret, remembered);
    if let Ok(Some(record)) = weather.record()
        && kept.as_deref() != Some(record.as_str())
    {
        client
            .set_meta_blocking(MetaKey::Weather, record)
            .map_err(request)?;
    }
    let kept = (client.meta_blocking(MetaKey::PlayersHarmPlayers)).map_err(request)?;
    let (players_harm, players_harm_unread) = PlayersHarmPlayers::opened(kept.as_deref());
    let mut weathers_gone: Vec<String> = (sky.iter())
        .flat_map(|rules| weather.gone(rules))
        .map(str::to_owned)
        .collect();
    weathers_gone.sort_unstable();
    weathers_gone.dedup();
    let item_ids = ItemIds::reserve(&mut client).map_err(request)?;
    let lying = crate::lying::Lying::saved(&mut client).map_err(request)?;
    let owed = crate::inventory::OwedGives::saved(&mut client, &items).map_err(request)?;
    let creatures_there =
        crate::creatures::Creatures::saved(&mut client, clock).map_err(request)?;
    let mod_data = client.mod_data_blocking().map_err(request)?;
    mark_started(&dir, &mut client);
    let content_rules = crate::mechanisms::ContentRules::new(
        &rules,
        &blocks.registry,
        crate::mechanisms::TimedWorld {
            seed: meta.seed,
            opened: clock.ticks(),
            max_unloaded_ticks: config.timed_max_unloaded_ticks.value.into(),
            max_per_chunk: config.timed_records_per_chunk.value,
        },
    );
    Ok(OpenedStore {
        world: LoadedWorld {
            fluids: meta.fluids_as_made(rules.fluids),
            dir,
            meta,
            worldgen,
            created,
            content_rules: Arc::new(content_rules),
            items,
            bodies,
            emotes,
            creatures,
            loot,
            recipes,
            modes,
            scripts,
            mod_data,
            screens,
            skies,
            gauges,
            packs,
            registry: blocks.registry,
            database: WorldDatabase(client),
            clock,
            day,
            weather,
            players_harm,
            loads: WorldLoads(loads),
            player_loads: WorldPlayerLoads(player_loads),
            player_ids: PlayerIds::starting_at(info.next_player),
            item_ids,
            lying,
            owed,
            creatures_there,
            report: DatabaseReport {
                created: info.created,
                sqlite_version: info.sqlite_version,
                new_blocks,
                placeholders: blocks.placeholders,
                resolutions: blocks.resolutions,
                content_hash,
                content: content_change,
                content_as_made,
                fluid_as_made,
                made_by,
                land_version,
                day_unread,
                weather_unread,
                players_harm_unread,
                weathers_gone,
                cheats_used,
            },
        },
        closer,
    })
}

/// Logs what opening the database found (after logging is up).
pub(crate) fn log_database(world: &LoadedWorld) {
    let report = &world.report;
    info!(
        sqlite = %report.sqlite_version,
        blocks = world.registry.len(),
        clock_ticks = world.clock.ticks(),
        content_hash = %report.content_hash,
        content_as_made = report.content_as_made,
        fluid_as_made = report.fluid_as_made,
        "world database {}",
        if report.created { "created" } else { "opened" }
    );
    if !report.new_blocks.is_empty() && !report.created {
        info!(blocks = ?report.new_blocks, "new blocks added to the world's block table");
    }
    if let Some(why) = &report.day_unread {
        warn!("the world's `day_anchor` cannot be read ({why}): it begins a new day");
    }
    if let Some(why) = &report.weather_unread {
        warn!("the world's `weather` cannot be read ({why}): another is drawn");
    }
    if let Some(why) = &report.players_harm_unread {
        warn!(
            "the world's `players_harm_players` cannot be read ({why}): they do not harm each other"
        );
    }
    if !report.weathers_gone.is_empty() {
        warn!(
            weathers = ?report.weathers_gone,
            "weathers asked for in this world that no pack gives any more: it was the drawn one then"
        );
    }
    if !report.placeholders.is_empty() {
        warn!(
            blocks = ?report.placeholders,
            "blocks of this world that no content pack defines anymore: kept as placeholders \
             (solid, unbreakable), their ids reserved; they come back with their pack"
        );
    }
    let (resolved, omitted) = resolution_lines(&report.resolutions, MAX_LOGGED_RESOLUTIONS);
    if !resolved.is_empty() {
        info!(
            rows = report.resolutions.len(),
            omitted,
            resolutions = ?resolved,
            "rows of the world's block table resolved to another key by the current content \
             (renamed blocks, properties added, removed or changed); the rows are never rewritten"
        );
    }
    let fallbacks: Vec<&Resolution> = report
        .resolutions
        .iter()
        .filter(|resolution| {
            resolution.how.iter().any(|how| {
                matches!(
                    how,
                    HowResolved::ValueFallback { .. } | HowResolved::DroppedProperty(_)
                )
            })
        })
        .collect();
    if !fallbacks.is_empty() {
        let (lines, omitted) = resolution_lines(fallbacks, MAX_LOGGED_RESOLUTIONS);
        warn!(
            rows = lines.len() + omitted,
            omitted,
            resolutions = ?lines,
            "property values of this world that the content removed (without a value alias, \
             or the whole property): their blocks took another state; declare `value_aliases`, or \
             `property_aliases` for a property that changed name, in the block's file to keep them"
        );
    }
    if let ContentChange::Changed { previous } = &report.content {
        warn!(
            previous = %previous,
            current = %report.content_hash,
            "the world's content changed since it was last opened (blocks, items or \
             bodies added, removed or redefined)"
        );
    }
}

/// Most resolutions one start-up log line lists; the rest are counted.
const MAX_LOGGED_RESOLUTIONS: usize = 32;

/// One line per resolution, at most `max` (`id key -> state (how, ...)`), and how many were
/// left out.
fn resolution_lines<'a>(
    resolutions: impl IntoIterator<Item = &'a Resolution>,
    max: usize,
) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut omitted = 0;
    for resolution in resolutions {
        if lines.len() == max {
            omitted += 1;
            continue;
        }
        let how: Vec<String> = resolution.how.iter().map(describe).collect();
        lines.push(format!(
            "{} {} -> {} ({})",
            resolution.id.0,
            resolution.key,
            resolution.state,
            how.join(", ")
        ));
    }
    (lines, omitted)
}

/// One step of a resolution, in words.
fn describe(how: &HowResolved) -> String {
    match how {
        HowResolved::BlockAlias => "block alias".to_owned(),
        HowResolved::DefaultFilled(property) => format!("{property} added: default"),
        HowResolved::PropertyAlias { from, to } => format!("{from} is {to} now"),
        HowResolved::ValueAlias { property, from, to } => {
            format!("{property}={from} aliased to {to}")
        }
        HowResolved::ValueFallback { property, value } => {
            format!("{property}={value} removed: default")
        }
        HowResolved::DroppedProperty(property) => format!("{property} dropped"),
        HowResolved::SharedState => "shares the state of a smaller id".to_owned(),
    }
}

pub(crate) fn plugin(app: &mut App) {
    // After Bevy's message swap: it does not touch the replies, but an exclusive system with
    // no order against ours would leave which runs first to the executor.
    app.add_systems(First, drain_replies.after(MessageUpdateSystems));
}

/// Drains the world database's replies, once per tick, never waiting: the chunk saves'
/// commits go to [`super::ChunkSaves`] (unconfirmed chunks cleared, a failure halts them); any
/// other failed reply is logged here.
fn drain_replies(
    database: Option<ResMut<'_, WorldDatabase>>,
    mut saves: Option<ResMut<'_, super::ChunkSaves>>,
    mut ids: Option<ResMut<'_, ItemIds>>,
    mut gone: Local<'_, bool>,
) {
    let Some(mut database) = database else {
        return;
    };
    loop {
        match database.0.try_recv() {
            Ok(Some(reply)) => {
                // The chunk saves' commits are theirs, the blocks of item ids theirs; any
                // other failure is logged here.
                let handled = saves.as_mut().is_some_and(|saves| saves.on_reply(&reply))
                    || ids.as_mut().is_some_and(|ids| ids.on_reply(&reply));
                if !handled && let Reply { id, result: Err(e) } = reply {
                    error!(request = id.0, error = %e, "world database request failed");
                }
            }
            Ok(None) => break,
            Err(e) => {
                if !*gone {
                    error!(error = %e, "world database unreachable: nothing is saved anymore");
                    *gone = true;
                }
                // Before the next edit is accepted, not at the next `try_send`.
                if let Some(saves) = saves.as_mut() {
                    saves.halt("the world database is unreachable");
                }
                break;
            }
        }
    }
}
