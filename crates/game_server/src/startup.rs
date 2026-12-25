//! Startup steps shared by the dedicated binary (`main.rs`) and the integrated server of the
//! `game` binary (ADR 0018): content loading, the spawn area's generation, the app's plugins, and the
//! started netcode server entity. The world folder (`world.ron`, `world.lock`) and its
//! database (`world.sqlite`) are opened in between, by [`open_world`](crate::world::open_world)
//! then [`open_world_database`](crate::world::open_world_database). Logging is the caller's: the
//! dedicated binary adds `LogPlugin`, the integrated server relies on the client's.

use std::path::Path;
use std::time::Instant;

use anyhow::Context as _;
use bevy::app::ScheduleRunnerPlugin;
// Not the prelude glob: its `Context` extension trait clashes with `anyhow::Context`.
use bevy::log::{debug, error, info, warn};
use bevy::prelude::{App, Bundle, Entity, MinimalPlugins, PluginGroup as _};

use game_content::ConsentToken;
use game_voxel::BlockRegistry;
use game_worldgen::WorldGenerator;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};

use crate::cheats::CheatMark;
use crate::commands::ServerRights;
use crate::roles::{DefaultRoleFlight, FLY, Roles, builtin_roles};
use crate::world::{LoadedWorld, PackWorldgen, SpawnAreaError, WorldRules, log_database};
use crate::{ServerConfig, ServerPlugin, ServerWorld};
use game_protocol::PlayerId;
use std::collections::BTreeSet;

/// The server's plugins, one frame per tick when the app runs: an error handler that logs
/// (a failing system or observer is never a crash, AGENTS.md), `MinimalPlugins` and
/// [`ServerPlugin`], then the limits of `config` as resources
/// ([`EditLimits`](crate::edit::EditLimits),
/// [`InputLimits`](game_net::InputLimits),
/// [`StreamingLimits`](crate::streaming::StreamingLimits),
/// [`WorldLimits`](crate::WorldLimits),
/// [`SlowTickSettings`](crate::SlowTickSettings)), its default role's flight
/// ([`insert_default_role_flight`]) and whether its identities prove anything. No `LogPlugin`,
/// no transport.
pub fn add_server_plugins<'a>(app: &'a mut App, config: &ServerConfig) -> &'a mut App {
    // First: what a plugin's own set-up does wrong is reported too.
    crate::failures::install(app, config.failure_settings());
    app.add_plugins((
        // The tick loop is `shutdown::run` (one update per `TICK_DURATION`, then the final
        // save): without the stock runner, a stray `app.run()` returns after one frame
        // instead of looping with no final save.
        MinimalPlugins.build().disable::<ScheduleRunnerPlugin>(),
        ServerPlugin,
    ));
    // After the plugins: the commands plugin inserts the built-in rights.
    insert_default_role_flight(app, config.default_role_flight());
    if let Some(mut rights) = app.world_mut().get_resource_mut::<ServerRights>() {
        rights.forgeable_identities = config.identities_are_forgeable();
    }
    app
        // After the plugins, which initialize them to the defaults.
        .insert_resource(config.edit_limits())
        .insert_resource(config.command_limits())
        .insert_resource(config.input_limits())
        .insert_resource(config.streaming_limits())
        .insert_resource(config.far_limits())
        .insert_resource(config.interest_limits())
        .insert_resource(config.world_limits())
        .insert_resource(config.join_limits())
        .insert_resource(config.inventory_limits())
        .insert_resource(config.slow_tick_settings())
        .insert_resource(config.lan_limits())
        .insert_resource(config.appearance_limits())
}

/// `server.ron`'s `admins` (step D5-5c2, ADR 0031 "Owner and bootstrap"): the **dedicated**
/// server's initial admins, on the rights the commands plugin inserted. Only players this
/// world already gave a number to (below `rules.next_player`): a number belongs to a world,
/// and one not given yet would make admin whoever joins next (after a world was reset, or
/// with another `world_name`); those are ignored with a `warn`. Never called by the
/// integrated server (its host is the owner, and its `server.ron` serves every world).
pub fn insert_initial_admins(app: &mut App, config: &ServerConfig, rules: WorldRules) {
    let listed = config.initial_admins();
    let (known, unknown): (BTreeSet<PlayerId>, BTreeSet<PlayerId>) = listed
        .into_iter()
        .partition(|player| rules.next_player.is_none_or(|next| *player < next));
    if !unknown.is_empty() {
        let numbers: Vec<u32> = unknown.iter().map(|player| player.get()).collect();
        warn!(
            ?numbers,
            "admins lists players this world has not given a number to yet: ignored (restart \
             once they have joined)"
        );
    }
    match app.world_mut().get_resource_mut::<ServerRights>() {
        Some(mut rights) => rights.initial_admins = known,
        None => error!("no server rights to apply the configured admins to"),
    }
}

/// `server.ron`'s `allow_flight` and `max_fly_speed` (step D5-5d, ADR 0026 folded into ADR
/// 0031's roles): the default role holds `mossholm.fly` when `flight.fly`, and its fly speed quota
/// is `flight.max_fly_speed` (the roles above it inherit both unless they set their own). The
/// roles are built again from the built-in definitions, on the rights the commands plugin
/// inserted; [`add_server_plugins`] calls it. Flying stays a cheat: it counts only in a world
/// that allows cheats ([`insert_world_rules`]).
pub fn insert_default_role_flight(app: &mut App, flight: DefaultRoleFlight) {
    let Some(mut rights) = app.world_mut().get_resource_mut::<ServerRights>() else {
        // Never: `ServerPlugin` inserts them; a server without them grants nothing.
        error!("no server rights to apply the default role's flight to");
        return;
    };
    let mut defs = builtin_roles();
    let default_role = rights.default_role.clone();
    flight.apply(&mut defs, &default_role);
    match Roles::build(&rights.capabilities, &defs) {
        Ok((roles, _)) => rights.roles = roles,
        // Never: the built-in roles are tested, and the settings add a built-in capability
        // and a quota only (clamped).
        Err(error) => error!("the default role's flight could not be applied: {error}"),
    }
}

/// The opened world's own rules, from its `world.ron`: whether it allows cheats (ADR 0031,
/// step D5-5a). Call after [`add_server_plugins`], in both binaries, before the app runs:
/// without it the server grants no cheat command (fail closed). In a world without cheats
/// nobody flies (flying is a cheat, `mossholm.fly`), the owner included and whatever
/// `allow_flight` says (one `warn` when the default role holds `mossholm.fly`).
///
/// Also whether a cheat was ever used here (step D5-5a2, [`CheatMark`]): a world already
/// marked is not marked again.
pub fn insert_world_rules(app: &mut App, rules: WorldRules) {
    let world = app.world_mut();
    world.insert_resource(CheatMark::new(rules.cheats_used));
    match world.get_resource_mut::<ServerRights>() {
        Some(mut rights) => rights.cheats_allowed = rules.allow_cheats,
        // Never: `ServerPlugin` inserts them; a server without them runs no command.
        None => error!("no server rights to apply the world's rules to"),
    }
    if rules.allow_cheats {
        return;
    }
    let default_flies = world.get_resource::<ServerRights>().is_some_and(|rights| {
        let fly = rights.capabilities.id(FLY);
        rights
            .roles
            .get(&rights.default_role)
            .zip(fly)
            .is_some_and(|(role, fly)| role.capabilities.contains(fly))
    });
    if default_flies {
        warn!("allow_flight is ignored: this world does not allow cheats, and flying is one");
    }
}

/// The game pack to load for `config`'s world (ADR 0039 step E2c): `game_pack` when the
/// configuration sets one (a world of another game is then refused, naming both), else the
/// world's own when it exists, else none (the only game pack of the content folder). A
/// `world.ron` this build cannot read (made before the split, another format) is the error.
pub fn game_to_load(config: &ServerConfig) -> anyhow::Result<Option<String>> {
    if let Some(game) = config.requested_game_pack() {
        return Ok(Some(game.to_owned()));
    }
    let dir = config.worlds_dir.value.join(&config.world_name.value);
    crate::world::game_of_world(&dir).map_err(|reason| {
        anyhow::anyhow!("cannot open world `{}`: {reason}", config.world_name.value)
    })
}

/// Loads the content a world of `game` plays with (ADR 0039 and its amendment): the engine
/// pack, the game pack and every pack it depends on, from the content folder, through
/// [`game_content::load_packs`] (ADR 0011's order, each pack in the folder named after it),
/// and the game pack's world generator settings, with their text, which a new world
/// snapshots. `game` is a world's `game_pack` or the server's setting; `None` takes the only
/// game pack of the folder. `content_dir` is the server setting (`VOXEL_CONTENT_DIR`, default
/// the repo's `content/`). An existing world generates with its own snapshot, not with these
/// settings ([`open_world`](crate::world::open_world)).
pub fn load_content(
    content_dir: &Path,
    game: Option<&str>,
) -> anyhow::Result<(BlockRegistry, PackWorldgen)> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
    };
    let ids = game_content::pack_folders(folder_entries(content_dir)?).map_err(|errors| {
        let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
        anyhow::anyhow!("{}:{list}", content_dir.display())
    })?;
    let mut dirs = Vec::with_capacity(ids.len());
    let mut texts = Vec::with_capacity(ids.len());
    for id in &ids {
        let dir = content_dir.join(id);
        texts.push(read(&dir.join("pack.ron"))?);
        dirs.push(dir.display().to_string());
    }
    // Every pack of the folder, loaded or not.
    let packs = dirs.iter().zip(&texts);
    let manifests =
        game_content::parse_manifests(packs.map(|(dir, text)| (dir.as_str(), text.as_str())))
            .context("loading the content packs")?;
    let game = game_content::choose_game(&manifests, game)
        .with_context(|| format!("choosing the game pack of {}", content_dir.display()))?
        .id
        .clone();
    let wanted = game_content::pack_set(&manifests, &game);
    for (pack, why) in game_content::packs_left_out(&manifests, &game) {
        warn!("the pack `{pack}` of the content folder is not loaded: {why}");
    }
    let mut files = Vec::with_capacity(wanted.len());
    for (id, text) in ids.iter().zip(texts) {
        if !wanted.contains(id) {
            continue;
        }
        let dir = content_dir.join(id);
        let optional = |folder: &str| {
            let path = dir.join(folder);
            if path.is_dir() {
                read_block_files(&path)
            } else {
                Ok(Vec::new())
            }
        };
        // `block_tags/` (ADR 0040) and `items/` (ADR 0023) are listed and read like `blocks/`.
        let (block_files, tag_files) = (optional("blocks")?, optional("block_tags")?);
        // So are `bodies/` (ADR 0055).
        let (item_files, body_files) = (optional("items")?, optional("bodies")?);
        let dir = dir.display().to_string();
        files.push((dir, text, block_files, tag_files, item_files, body_files));
    }
    let sources: Vec<game_content::PackSource<'_, String>> = files
        .iter()
        .map(
            |(dir, manifest, block_files, tag_files, item_files, body_files)| {
                game_content::PackSource {
                    dir,
                    manifest,
                    block_files,
                    tag_files,
                    item_files,
                    body_files,
                }
            },
        )
        .collect();
    let loaded = game_content::load_packs(&sources).context("loading the content packs")?;
    // What only the simulation can tell of a body (ADR 0055), told here at its file and before a
    // world is made of this content.
    if let Err(game_sim::PackBodyErrors(errors)) = game_sim::Bodies::of_packs(&loaded.bodies) {
        let list: String = errors
            .iter()
            .map(|error| {
                let (pack, stem) = error.name.split_once(':').unwrap_or((&game, &error.name));
                let file = content_dir
                    .join(pack)
                    .join("bodies")
                    .join(format!("{stem}.ron"));
                format!("\n  - {}: {}", file.display(), error.problems())
            })
            .collect();
        anyhow::bail!("loading the content packs:{list}");
    }
    let path = content_dir.join(&game).join("worldgen.ron");
    let text = read(&path)?;
    let settings = game_content::load_worldgen(&text, &loaded.registry)
        .with_context(|| format!("loading {}", path.display()))?;
    // Forests stage F7: each loaded pack's `worldgen/` fragments, in load order, merged into
    // the game pack's settings (validated whole) for a new world.
    let mut fragments = Vec::new();
    for manifest in &loaded.manifests {
        let folder = content_dir.join(&manifest.id).join("worldgen");
        if !folder.is_dir() {
            continue;
        }
        for (name, text) in read_block_files(&folder)? {
            let file =
                game_content::fragment_file(&manifest.id, &name).map_err(anyhow::Error::msg)?;
            fragments.push(crate::world::WorldgenFragmentText {
                pack: manifest.id.clone(),
                file,
                text,
            });
        }
    }
    let merged = if fragments.is_empty() {
        Ok(settings.clone())
    } else {
        let sources: Vec<game_content::FragmentSource<'_>> = fragments
            .iter()
            .map(|f| game_content::FragmentSource {
                pack: &f.pack,
                file: &f.file,
                text: &f.text,
            })
            .collect();
        // Kept as the merge's error, never a start failure: an existing world never reads
        // the packs' fragments (review of F7b); only a new world is refused.
        game_content::merge_worldgen(&settings, &sources, &loaded.registry)
            .map_err(|e| format!("{e}"))
    };
    let worldgen = PackWorldgen {
        pack: game,
        path,
        text,
        settings,
        collapse: loaded.collapse,
        fluids: crate::world::FluidContent {
            fluids: loaded.fluids,
            floodable: loaded.floodable,
        },
        reverts: loaded.reverts,
        falls: loaded.falls,
        pushes: loaded.pushes,
        responds: loaded.responds,
        timed: loaded.timed,
        spreads: loaded.spreads,
        items: loaded.items,
        bodies: loaded.bodies,
        fragments,
        merged,
    };
    Ok((loaded.registry, worldgen))
}

/// The player character `game` names in its `pack.ron` (`player_character`, the blocky format
/// of ADR 0043), which players' looks are resolved against ([`crate::appearance`]); `None` for a
/// game without one (players then get no appearance). Read at start-up, before the app runs.
pub fn load_player_looks(
    content_dir: &Path,
    game: &str,
) -> anyhow::Result<Option<crate::appearance::PlayerLooks>> {
    let path = content_dir.join(game).join("pack.ron");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let manifest = game_content::parse_manifest(&text)
        .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
    // The rule `load_content` checked (the file is read again here), and `cargo xtask
    // content-report` too.
    let Some(file) = manifest
        .character_file()
        .with_context(|| format!("loading {}", path.display()))?
    else {
        return Ok(None);
    };
    let path = content_dir.join(game).join("characters").join(file);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let def = game_content::load_skins(&path.display().to_string(), &text)
        .with_context(|| format!("loading {}", path.display()))?;
    Ok(Some(crate::appearance::PlayerLooks(def)))
}

/// The `(file name, contents)` pairs of a pack's `blocks/` folder, for
/// [`game_content::load_packs`], which validates the names: every entry except dotfiles
/// (editor swap files), a subfolder as `name/` so that it is reported, **sorted by name**
/// (`read_dir` order is unspecified).
// The listing rule is `game_content::folder_listing` (no I/O there); only the reading is
// here, as in `game_client::content`/`game_server::startup` and the `worldmap` example.
fn read_block_files(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    game_content::folder_listing(folder_entries(dir)?)
        .into_iter()
        .map(|(name, is_dir)| {
            if is_dir {
                return Ok((name, String::new()));
            }
            let path = dir.join(&name);
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            Ok((name, contents))
        })
        .collect()
}

/// The `(file name, is a folder)` pairs of `dir`, unsorted and unfiltered (the rule is
/// `game_content::folder_listing`'s).
fn folder_entries(dir: &Path) -> anyhow::Result<Vec<(String, bool)>> {
    std::fs::read_dir(dir)
        .with_context(|| format!("listing {}", dir.display()))?
        .map(|entry| {
            let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.path().is_dir()))
        })
        .collect()
}

/// Builds the world generator of the opened world (the seed and settings of its `world.ron`,
/// never the configuration's, and the world's own block ids), places the spawn point and
/// makes the spawn area ready (see [`ServerWorld::open`]: each chunk loaded from the world
/// database, else generated), synchronously, and logs how long it took. The rest of the world
/// is acquired on demand once the app runs. The seed is logged
/// at `debug` only: it reveals the whole world. The caller then inserts the world's registry
/// and database into the app.
///
/// Saved chunks of the spawn area that cannot be read stop the start, unless `regenerate` is
/// the consent token of exactly those chunks: the world is then backed up and they are
/// generated again (`world/spawn_repair.rs`).
pub fn generate_world(
    config: &ServerConfig,
    world: &mut LoadedWorld,
    regenerate: Option<&ConsentToken>,
) -> anyhow::Result<ServerWorld> {
    let (seed, radius) = (world.meta.seed, config.spawn_pregen_radius.value);
    let started = Instant::now();
    let (mut generator, mut tiles) = generators(config, world)?;
    let saved = crate::world::SavedBlocks::of(std::sync::Arc::new(world.registry.clone()))
        .judging_generated(content_changed(&world.report))
        .flowing(world.flow.clone())
        .reverting(world.reverts.clone())
        .falling(world.falls.clone())
        .pushing(world.pushes.clone())
        .answering(world.responds.clone())
        .aging(world.timed.clone())
        .spreading(world.spreads.clone());
    let opened = match ServerWorld::open(generator, radius, &world.loads.0, &saved) {
        Err(SpawnAreaError::Unreadable { chunks }) => {
            crate::world::repair_spawn(world, chunks, regenerate)?;
            (generator, tiles) = generators(config, world)?;
            ServerWorld::open(generator, radius, &world.loads.0, &saved)
        }
        opened => {
            if opened.is_ok() {
                crate::world::spawn_is_readable(world, regenerate)?;
            }
            opened
        }
    };
    let mut spawn = opened.context("loading or generating the spawn area")?;
    spawn.generator = spawn
        .generator
        .with_tiles(crate::far::TileGenerator::new(std::sync::Arc::new(tiles)));
    debug!(seed, world = %world.dir.display(), "world seed");
    info!(
        worldgen_version = world.worldgen.version,
        spawn_pregen_radius = radius,
        worldgen_algorithm = world.meta.worldgen_algorithm,
        chunks = spawn.messages.0.len(),
        elapsed_ms = started.elapsed().as_millis(),
        loaded = spawn.on_disk.len(),
        "spawn area ready"
    );
    Ok(spawn)
}

/// The world's generator and the one of the far view's tiles (ADR 0046), which gets its own:
/// the exact path fills its column caches, which must never evict the ones chunk generation
/// reads. The courses are found once for both.
fn generators(
    config: &ServerConfig,
    world: &LoadedWorld,
) -> anyhow::Result<(WorldGenerator, WorldGenerator)> {
    let generator = world
        .generator()
        .context("world generator")?
        .with_column_cache(config.worldgen_column_cache.value);
    let tiles = world
        .generator()
        .context("far view tile generator")?
        .sharing_courses(&generator)
        .with_column_cache(config.worldgen_column_cache.value);
    Ok((generator, tiles))
}

/// Whether the world's content changed since the world was made (ADR 0038: generated chunks'
/// interiors are then judged too), at this opening or an earlier one: a chunk nobody visited
/// since the change is still to be judged.
fn content_changed(report: &crate::world::DatabaseReport) -> bool {
    !report.content_as_made
}

/// The content's rules on the world's ids that only the server reads: structures that fall when
/// they lose the ground (ADR 0045), how fluids flow (ADR 0047), the presses that go back by
/// themselves (ADR 0041), the blocks that come down (ADR 0045), those that push (ADR 0057),
/// what blocks answer to what happens to them (ADR 0058), those that change as time passes
/// (ADR 0053) and those that spread (ADR 0060). In both binaries, after
/// [`insert_world_registry`] and before the spawn area enters the app, whose chunks may owe their
/// fluids a turn.
pub fn insert_content_rules(
    app: &mut App,
    collapse: crate::edit::CollapseRules,
    flow: std::sync::Arc<crate::edit::FlowRules>,
    reverts: std::sync::Arc<crate::edit::RevertRules>,
    falls: std::sync::Arc<crate::edit::FallRules>,
    pushes: std::sync::Arc<crate::edit::PushRules>,
    responds: std::sync::Arc<crate::edit::ResponseRules>,
    timed: std::sync::Arc<crate::edit::TimedRules>,
    spreads: std::sync::Arc<crate::edit::SpreadRules>,
) {
    let world = app.world_mut();
    world.insert_resource(collapse);
    let mut distrusts = false;
    if let Some(mut blocks) = world.get_resource_mut::<crate::world::WorldBlocks>() {
        blocks.0 = blocks
            .0
            .clone()
            .flowing(flow.clone())
            .reverting(reverts.clone())
            .falling(falls.clone())
            .pushing(pushes.clone())
            .answering(responds.clone())
            .aging(timed.clone())
            .spreading(spreads.clone());
        distrusts = blocks.0.judges_generated();
    }
    let mut updates = world.get_resource_or_init::<crate::edit::BlockUpdates>();
    updates.flow.rules = flow;
    updates.flow.distrusts_generated = distrusts;
    updates.scheduled.reverts = reverts;
    updates.falls.rules = falls;
    updates.pushes.rules = pushes;
    updates.responses.rules = responds;
    updates.timed.rules = timed;
    updates.spreads.rules = spreads;
}

/// After [`insert_world_registry`], in both binaries: when the world's content changed since
/// it was made, the chunks generated this run have their interiors judged too (ADR 0038: a pack
/// may have narrowed a rule the generator's blocks follow).
pub fn follow_content_change(app: &mut App, report: &crate::world::DatabaseReport) {
    if let Some(mut blocks) = app
        .world_mut()
        .get_resource_mut::<crate::world::WorldBlocks>()
    {
        blocks.0 = blocks.0.clone().judging_generated(content_changed(report));
    }
}

/// Logs which world was opened or created, and where (never its seed), then what its database
/// found (new blocks, placeholders, a content change).
pub fn log_world(world: &LoadedWorld) {
    info!(
        world = %world.meta.name,
        dir = %world.dir.display(),
        created_utc = %world.meta.created_utc,
        allow_cheats = world.meta.allow_cheats,
        cheats_used = world.report.cheats_used.as_deref().unwrap_or("never"),
        "{}",
        if world.created {
            "world created"
        } else {
            "world opened"
        }
    );
    log_database(world);
}

/// Spawns the netcode server entity with `transport` (e.g. a UDP socket; nothing for an
/// in-memory server whose links are spawned by the caller) and starts it. Call after
/// `finish()`/`cleanup()`. Errors of the start observers (a failed bind) go to the app's
/// error handler: check the entity afterwards. It also calibrates the links' clock now
/// (`game_net::calibrate_transport_clock`), so the first client's connection never pays it
/// inside a tick.
pub fn start_netcode(app: &mut App, config: NetcodeConfig, transport: impl Bundle) -> Entity {
    game_net::calibrate_transport_clock();
    let world = app.world_mut();
    let server = world.spawn((NetcodeServer::new(config), transport)).id();
    world.trigger(Start { entity: server });
    world.flush();
    server
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repository_content_loads_from_disk() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (registry, _) = load_content(content, None).unwrap();
        let embedded = game_content::test_support::shipped_registry();
        assert_eq!(registry, embedded);
    }

    /// The engine pack and a game pack side by side, as ADR 0039's step E3 lays them out: the
    /// game's blocks under its own namespace, its `worldgen.ron` naming them, air from the
    /// engine pack; a stray file or a second game in the folder stops the start.
    #[test]
    fn a_game_pack_beside_the_engine_pack_loads_with_its_own_generator() {
        let shipped = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (shipped_engine, shipped_game) = (
            shipped.join(game_content::ENGINE_PACK_ID),
            shipped.join(game_content::test_support::GAME_PACK_ID),
        );
        let folder = crate::test_support::TempDir::new("content", "game_pack");
        let content = &folder.0;
        let engine = content.join("mossholm");
        let game = content.join("stone_age");
        std::fs::create_dir_all(engine.join("blocks")).unwrap();
        std::fs::create_dir_all(game.join("blocks")).unwrap();
        std::fs::write(
            engine.join("pack.ron"),
            r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#,
        )
        .unwrap();
        std::fs::copy(
            shipped_engine.join("blocks/air.ron"),
            engine.join("blocks/air.ron"),
        )
        .unwrap();
        std::fs::write(
            game.join("pack.ron"),
            r#"(id: "stone_age", version: "1.0.0", api_version: 1, game: true,
                depends: [(id: "mossholm", version: "^0.1")])"#,
        )
        .unwrap();
        let renamed = |text: String| text.replace("mossholm_survival:", "stone_age:");
        // Its blocks and its block tags (ADR 0040: the walls' and fences' groups).
        for folder in ["blocks", "block_tags"] {
            std::fs::create_dir_all(game.join(folder)).unwrap();
            for entry in std::fs::read_dir(shipped_game.join(folder)).unwrap() {
                let entry = entry.unwrap();
                let text = std::fs::read_to_string(entry.path()).unwrap();
                std::fs::write(game.join(folder).join(entry.file_name()), renamed(text)).unwrap();
            }
        }
        let worldgen = std::fs::read_to_string(shipped_game.join("worldgen.ron")).unwrap();
        std::fs::write(game.join("worldgen.ron"), renamed(worldgen)).unwrap();

        let (registry, worldgen) = load_content(content, None).unwrap();
        assert_eq!(
            registry.id_of(game_voxel::AIR_NAME),
            Some(game_voxel::BlockId::AIR)
        );
        assert!(registry.id_of("stone_age:stone").is_some());
        assert!(registry.id_of("mossholm_survival:stone").is_none());
        assert_eq!(worldgen.path, game.join("worldgen.ron"));
        assert_eq!(worldgen.settings.default_block, "stone_age:stone");

        // Every body no simulation can move is told at its file, before any world is made (ADR
        // 0055): each value alone is within its range.
        std::fs::create_dir_all(game.join("bodies")).unwrap();
        for stem in ["blind", "giant"] {
            let file = game.join("bodies").join(format!("{stem}.ron"));
            std::fs::write(file, "(height: 1, eyes: 2)").unwrap();
        }
        let error = format!("{:#}", load_content(content, None).unwrap_err());
        for stem in ["blind", "giant"] {
            let file = game.join("bodies").join(format!("{stem}.ron"));
            assert!(
                error.contains(&format!("{}: `eyes` (2.000)", file.display())),
                "{error}"
            );
            std::fs::remove_file(file).unwrap();
        }

        std::fs::write(content.join("notes.txt"), "").unwrap();
        let error = format!("{:#}", load_content(content, None).unwrap_err());
        assert!(
            error.contains("`notes.txt` in the content folder is not a pack"),
            "{error}"
        );
        std::fs::remove_file(content.join("notes.txt")).unwrap();

        std::fs::create_dir_all(content.join("creative")).unwrap();
        std::fs::write(
            content.join("creative/pack.ron"),
            r#"(id: "creative", version: "1.0.0", api_version: 1, game: true,
                depends: [(id: "mossholm", version: "^0.1")])"#,
        )
        .unwrap();
        let error = format!("{:#}", load_content(content, None).unwrap_err());
        assert!(
            error.contains("several loaded packs are games, choose one: creative, stone_age"),
            "{error}"
        );
        // A world names its game (step E2c): only that game and the engine pack load, the
        // other game is never read (its folder has no blocks/ nor worldgen.ron here).
        let (registry, worldgen) = load_content(content, Some("stone_age")).unwrap();
        assert_eq!(worldgen.pack, "stone_age");
        assert!(registry.id_of("stone_age:stone").is_some());
        let error = format!("{:#}", load_content(content, Some("creative")).unwrap_err());
        assert!(error.contains("creative"), "{error}");
        let error = format!("{:#}", load_content(content, Some("absent")).unwrap_err());
        assert!(
            error.contains("game pack `absent` is not installed"),
            "{error}"
        );
        // Audit A83: every bad manifest of the folder is named. Failed before: the first alone.
        std::fs::write(content.join("creative/pack.ron"), "(id: 3)").unwrap();
        std::fs::create_dir_all(content.join("other")).unwrap();
        std::fs::write(content.join("other/pack.ron"), "").unwrap();
        let error = format!("{:#}", load_content(content, None).unwrap_err());
        for pack in ["creative", "other"] {
            let dir = content.join(pack).display().to_string();
            assert!(error.contains(&format!("{dir}/pack.ron:")), "{error}");
        }
    }

    /// ADR 0039 step E2c: a configured `game_pack` wins over the world's own (the world is then
    /// refused, naming both: `world::folder`'s `a_world_of_another_game_is_refused`); unset,
    /// the world's game; no world, none (the only game pack); a world this build cannot read
    /// says why before any content is loaded.
    #[test]
    fn the_game_to_load_is_the_settings_else_the_worlds() {
        let folder = crate::test_support::TempDir::new("game", "to_load");
        let mut config = crate::test_support::worlds_config(&folder.0);
        assert_eq!(game_to_load(&config).unwrap(), None, "no world yet");
        let (registry, pack) = crate::test_support::shipped_content();
        drop(crate::world::open_world(&config, &registry, &pack).unwrap());
        assert_eq!(
            game_to_load(&config).unwrap().as_deref(),
            Some(game_content::test_support::GAME_PACK_ID)
        );
        config.game_pack = game_content::config::Sourced::new(
            "creative".to_owned(),
            game_content::config::ConfigOrigin::file("server.ron"),
        );
        assert_eq!(game_to_load(&config).unwrap().as_deref(), Some("creative"));
        config.choose_world(config.world_name.value.clone());
        let world_file = folder
            .0
            .join(&config.world_name.value)
            .join(crate::world::WORLD_FILE);
        let text = std::fs::read_to_string(&world_file).unwrap();
        std::fs::write(&world_file, text.replace("version: 3,", "version: 2,")).unwrap();
        let error = format!("{:#}", game_to_load(&config).unwrap_err());
        assert!(error.contains("engine and game split"), "{error}");
    }

    #[test]
    fn block_listing_is_sorted_skips_dotfiles_and_reports_subfolders() {
        let dir = std::env::temp_dir().join(format!("game_server_blocks_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("wood")).unwrap();
        for (name, contents) in [
            ("stone.ron", "s"),
            (".stone.ron.swp", "x"),
            ("air.ron", "a"),
        ] {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        let files = read_block_files(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            files.unwrap(),
            [
                ("air.ron".to_owned(), "a".to_owned()),
                ("stone.ron".to_owned(), "s".to_owned()),
                ("wood/".to_owned(), String::new()),
            ]
        );
    }
}
