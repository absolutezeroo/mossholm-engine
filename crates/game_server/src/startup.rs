//! Startup steps shared by the dedicated binary (`main.rs`) and the integrated server of the
//! `game` binary (ADR 0018): content loading, the spawn area's generation, the app's plugins, the opened
//! world put in the app ([`insert_world`]), and the started netcode server entity. The world folder (`world.ron`, `world.lock`) and its
//! database (`world.sqlite`) are opened in between, by [`open_world`](crate::world::open_world)
//! then [`open_world_database`](crate::opening::open_world_database). Logging is the caller's: the
//! dedicated binary adds `LogPlugin`, the integrated server relies on the client's.

use crate::realm::{MainState as _, begins_beside_main};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Context as _;
use bevy::app::ScheduleRunnerPlugin;
// Not the prelude glob: its `Context` extension trait clashes with `anyhow::Context`.
use bevy::log::{debug, error, info, warn};
use bevy::prelude::{App, Bundle, Entity, MinimalPlugins, PluginGroup as _};

use game_content::{
    blocks::{FormerIds, PackChoice, PackTexts},
    creatures::PackCreatures,
    loot::PackLoot,
    missing::ConsentToken,
    modes::{ModeRules, modes_of},
    pack::PackManifest,
    pack_rules::PackRules,
    realms::MAIN_REALM,
    skins::WardrobePack,
    worldgen::WorldBiomes,
};
use game_voxel::BlockRegistry;
use game_worldgen::WorldGenerator;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};

use crate::cheats::CheatMark;
use crate::creatures::{Creatures, HowLoud, Kinds, Perils, WorldDaylight, WorldSpawns, what_hurts};
use crate::emotes::EmoteRules;
use crate::far::TileGenerator;
use crate::inventory::DropsOnDeath;
use crate::joining::WorldMode;
use crate::loot::LootRules;
use crate::mechanisms::ContentRules;
use crate::opening::{LoadedWorld, WorldRules, log_database};
use crate::pack_files::{folder_entries, read_block_files};
use crate::realms::{LandColumns, LandMaker, RealmGuards, WorldRealms, biome_numbers};
use crate::rights::ServerRights;
use crate::roles::{DefaultRoleFlight, FLY, Roles, builtin_roles};
use crate::scripts::{insert_scripts, watch_scripts};
use crate::world::{BlockData, BlockFluids, BlockWork, WorldBlocks};
use crate::world::{PackWorldgen, SpawnAreaError, WorldContent, WorldPacks};
use crate::{PackScreens, ServerConfig, ServerPlugin, ServerWorld};
use game_protocol::PlayerId;
use std::collections::{BTreeMap, BTreeSet};

/// The server's plugins, one frame per tick when the app runs: an error handler that logs
/// (a failing system or observer is never a crash, AGENTS.md), `MinimalPlugins` and
/// [`ServerPlugin`], then the limits of `config` as resources
/// ([`EditLimits`](crate::edit::EditLimits),
/// [`InputLimits`](game_net::InputLimits),
/// [`StreamingLimits`](crate::streaming::StreamingLimits),
/// [`WorldLimits`](crate::WorldLimits),
/// [`MechanismLimits`](crate::mechanisms::MechanismLimits),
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
        .insert_resource(config.intent_limits())
        .insert_resource(config.streaming_limits())
        .insert_resource(config.far_limits())
        .insert_resource(config.interest_limits())
        .insert_resource(config.gaze_limits())
        .insert_resource(config.emote_limits())
        .insert_resource(config.safe_spawn())
        .insert_resource(config.script_settings())
        .insert_resource(config.world_limits())
        .insert_resource(config.mechanism_limits())
        .insert_resource(config.join_limits())
        .insert_resource(config.inventory_limits())
        .insert_resource(config.block_data_limits())
        .insert_resource(config.slot_action_limits())
        .insert_resource(config.list_limits())
        .insert_resource(config.lying_limits())
        .insert_resource(config.creature_limits())
        .insert_resource(config.realm_limits())
        .insert_resource(config.realm_guards())
        .insert_resource(config.strike_limits())
        .insert_resource(config.death_recap())
        .insert_resource(config.flight_limits())
        .insert_resource(config.works_limits())
        .insert_resource(config.movers_limits())
        .insert_resource(config.slow_tick_settings())
        .insert_resource(config.lan_limits())
        .insert_resource(config.appearance_limits())
}

/// `server.ron`'s `admins` (ADR 0031 "Owner and bootstrap"): the **dedicated**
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

/// `server.ron`'s `allow_flight` and `max_fly_speed` (ADR 0026 folded into ADR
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

/// The opened world's own rules, from its `world.ron`: whether it allows cheats (ADR 0031). Call
/// after [`add_server_plugins`], in both binaries, before the app runs:
/// without it the server grants no cheat command (fail closed). In a world without cheats
/// nobody has the right to fly (`mossholm.fly` is a cheat), the owner included and whatever
/// `allow_flight` says (one `warn` when the default role holds `mossholm.fly`): who flies there does by their
/// mode.
///
/// Also the mode players start in ([`WorldMode`]), and whether a cheat was ever used here ([`CheatMark`]): a world already
/// marked is not marked again. And whether who dies leaves what they held on the ground
/// (`DropsOnDeath`).
pub fn insert_world_rules(app: &mut App, rules: WorldRules) {
    let world = app.world_mut();
    world.insert_resource(CheatMark::new(rules.cheats_used));
    world.insert_resource(WorldMode(rules.mode));
    world.insert_main(DropsOnDeath::of(rules.on_death));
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

/// The packs to load for `config`'s world (ADR 0039, ADR 0072): `game_pack` and
/// `packs` when the configuration sets them (a world made with others is then refused, naming
/// both), else the world's own when it exists, else no add-on pack and the only game pack of the
/// content folder. A `world.ron` this build cannot read (made before the split, another format)
/// is the error.
pub fn packs_to_load(config: &ServerConfig) -> anyhow::Result<PackChoice> {
    let (game, add_ons) = (config.requested_game_pack(), config.requested_packs());
    let world = if game.is_some() && add_ons.is_some() {
        None
    } else {
        let dir = config.worlds_dir.value.join(&config.world_name.value);
        crate::world::packs_of_world(&dir).map_err(|reason| {
            anyhow::anyhow!("cannot open world `{}`: {reason}", config.world_name.value)
        })?
    };
    let mut world = world.unwrap_or_default();
    if let Some(game) = game {
        let same = match world.game.as_deref() {
            Some(own) => is_same_pack(&config.content_dir.value, own, game)?,
            None => false,
        };
        if !same {
            // The packs of a world of another game mean nothing to this one.
            world = PackChoice {
                game: Some(game.to_owned()),
                add_ons: BTreeSet::new(),
            };
        }
    }
    if let Some(add_ons) = add_ons {
        world.add_ons.clone_from(add_ons);
    }
    Ok(world)
}

/// Whether the ids `a` and `b` mean one pack of `content_dir`, renamed from one to the other.
fn is_same_pack(content_dir: &Path, a: &str, b: &str) -> anyhow::Result<bool> {
    if a == b {
        return Ok(true);
    }
    let former = FormerIds::of(&installed_packs(content_dir)?);
    Ok(former.today(a) == former.today(b))
}

/// The manifests of every pack of `content_dir`, in folder order: what there is to choose from.
pub fn installed_packs(content_dir: &Path) -> anyhow::Result<Vec<PackManifest>> {
    let texts = manifest_texts(content_dir)?;
    game_content::blocks::parse_manifests(
        texts
            .iter()
            .map(|(_, dir, text)| (dir.as_str(), text.as_str())),
    )
    .context("loading the content packs")
}

/// The modes each of `packs` has (ADR 0099), by pack, for who makes a world to choose from. What cannot be read is
/// left out: making a world with it says why.
pub fn installed_modes(
    content_dir: &Path,
    packs: &[PackManifest],
) -> BTreeMap<String, Vec<(String, ModeRules)>> {
    (packs.iter())
        .map(|pack| {
            let dir = content_dir.join(&pack.id).join("rules/modes");
            let files = dir.is_dir().then(|| read_block_files(&dir));
            let files = files.and_then(Result::ok).unwrap_or_default();
            (pack.id.clone(), modes_of(&pack.id, &files))
        })
        .collect()
}

/// `(pack id, folder as shown, text of its pack.ron)` for every pack of `content_dir`.
fn manifest_texts(content_dir: &Path) -> anyhow::Result<Vec<(String, String, String)>> {
    let ids =
        game_content::listing::pack_folders(folder_entries(content_dir)?).map_err(|errors| {
            let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
            anyhow::anyhow!("{}:{list}", content_dir.display())
        })?;
    ids.into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            let path = dir.join("pack.ron");
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            Ok((id, dir.display().to_string(), text))
        })
        .collect()
}

/// Loads the content a world of `choice` plays with (ADR 0039 and its amendment, ADR 0072): the
/// engine pack, the game pack, the add-on packs and every pack they depend on, from the content
/// folder, through [`game_content::blocks::load_packs`] (ADR 0011's order, each pack in the folder named
/// after it), and the game pack's world generator settings, with their text, which a new world
/// snapshots. `choice` is a world's or the server's settings' ([`packs_to_load`]). An add-on pack
/// that is not installed is no error here ([`WorldPacks::absent`]): a new world is refused, one
/// made with it opens with its blocks missing (ADR 0037). `content_dir` is the server setting
/// (`VOXEL_CONTENT_DIR`, default the repo's `content/`). An existing world generates with its own
/// snapshot, not with these settings ([`open_world`](crate::world::open_world)).
pub fn load_content(
    content_dir: &Path,
    choice: &PackChoice,
) -> anyhow::Result<(BlockRegistry, PackWorldgen)> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
    };
    let texts = manifest_texts(content_dir)?;
    // Every pack of the folder, loaded or not.
    let manifests = game_content::blocks::parse_manifests(
        texts
            .iter()
            .map(|(_, dir, text)| (dir.as_str(), text.as_str())),
    )
    .context("loading the content packs")?;
    let chosen = game_content::blocks::choose_packs(&manifests, choice)
        .with_context(|| format!("choosing the packs of {}", content_dir.display()))?;
    let left_out = game_content::blocks::packs_left_out(&manifests, &chosen.game, &chosen.load);
    let (game, wanted) = (chosen.game, chosen.load);
    let mut files = Vec::with_capacity(wanted.len());
    let mut rule_files = Vec::with_capacity(wanted.len());
    let mut moved = Vec::new();
    for (id, shown, text) in texts {
        if !wanted.contains(&id) {
            continue;
        }
        let dir = content_dir.join(&id);
        let entries = folder_entries(&dir)?.into_iter().map(|(name, _)| name);
        moved.extend(game_content::listing::moved_entries(&shown, entries));
        let optional = |folder: &str| {
            let path = dir.join(folder);
            if path.is_dir() {
                read_block_files(&path)
            } else {
                Ok(Vec::new())
            }
        };
        let file = |name: &str| {
            let path = dir.join(name);
            path.is_file().then(|| read(&path)).transpose()
        };
        rule_files.push(PackRules::read(&id, &shown, optional)?);
        files.push(PackTexts::read(shown, text, optional, file)?);
    }
    if !moved.is_empty() {
        return Err(game_content::LoadError::Invalid(moved)).context("loading the content packs");
    }
    let sources: Vec<_> = files.iter().map(PackTexts::source).collect();
    let mut loaded =
        game_content::blocks::load_packs(&sources).context("loading the content packs")?;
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
                // What is wrong of it may be of any of them.
                let changed = (loaded.body_changes.get(&error.name))
                    .map(|files| format!(", changed by {}", files.join(", ")))
                    .unwrap_or_default();
                format!("\n  - {}{changed}: {}", file.display(), error.problems())
            })
            .collect();
        anyhow::bail!("loading the content packs:{list}");
    }
    let settled = game_content::pack_rules::settle(&mut loaded, &rule_files)?;
    let nowhere = settled.recipes.made_nowhere(&loaded.screens);
    if !nowhere.is_empty() {
        warn!(recipes = ?nowhere, "no screen has a grid, nor a block that works, that makes these recipes");
    }
    let path = content_dir.join(&game).join("world/worldgen.ron");
    let text = read(&path)?;
    let settings = game_content::worldgen::load_worldgen(&text, &loaded.registry)
        .with_context(|| format!("loading {}", path.display()))?;
    // Each loaded pack's `world/worldgen/` fragments, in load order, merged into
    // the game pack's settings (validated whole) for a new world.
    let mut fragments = Vec::new();
    for manifest in &loaded.manifests {
        let folder = content_dir.join(&manifest.id).join("world/worldgen");
        if !folder.is_dir() {
            continue;
        }
        for (name, text) in read_block_files(&folder)? {
            let file = game_content::worldgen::fragment_file(&manifest.id, &name)
                .map_err(anyhow::Error::msg)?;
            let source = game_content::worldgen::FragmentSource {
                pack: &manifest.id,
                file: &file,
                text: &text,
            };
            // Those of the realms are in their lands by now (`game_content::realms`).
            if source.changes(MAIN_REALM) {
                fragments.push(crate::world::WorldgenFragmentText {
                    pack: manifest.id.clone(),
                    file,
                    text,
                });
            }
        }
    }
    let merged = if fragments.is_empty() {
        Ok(settings.clone())
    } else {
        let sources: Vec<game_content::worldgen::FragmentSource<'_>> = fragments
            .iter()
            .map(|f| game_content::worldgen::FragmentSource {
                pack: &f.pack,
                file: &f.file,
                text: &f.text,
            })
            .collect();
        // Kept as the merge's error, never a start failure: an existing world never reads
        // the packs' fragments (review of F7b); only a new world is refused.
        game_content::worldgen::merge_worldgen(&settings, &sources, &loaded.registry)
            .map_err(|e| format!("{e}"))
    };
    // Where the packs' lands do not merge, only a new world is refused, and for that: no biome is asked for.
    let lands: Vec<_> = merged.iter().chain([&settings]).collect();
    if merged.is_ok() {
        (settled.unknown_biomes(&loaded.skies, &lands)).context("loading the content packs")?;
    }
    // The game pack's inventory screen, by its number (`load_packs` checked it is there).
    let inventory_screen = loaded
        .manifests
        .iter()
        .find(|manifest| manifest.id == game)
        .and_then(|manifest| manifest.inventory_screen.as_ref())
        .and_then(|stem| loaded.screens.number_of(&format!("{game}:{stem}")));
    let on_death = (loaded.manifests.iter())
        .find(|manifest| manifest.id == game)
        .and_then(|manifest| manifest.on_death)
        .unwrap_or_default();
    let worldgen = PackWorldgen {
        pack: game,
        on_death,
        packs: WorldPacks {
            add_ons: chosen.add_ons,
            absent: chosen.absent,
            former: FormerIds::of(&manifests),
            loaded: loaded
                .manifests
                .iter()
                .map(|manifest| format!("{} {}", manifest.id, manifest.version))
                .collect(),
            ids: loaded
                .manifests
                .iter()
                .map(|manifest| manifest.id.clone())
                .collect(),
            left_out,
        },
        path,
        text,
        settings,
        rules: loaded.rules,
        content: WorldContent {
            items: loaded.items,
            bodies: loaded.bodies,
            emotes: settled.emotes,
            creatures: settled.creatures,
            loot: settled.loot,
            recipes: settled.recipes,
            realms: settled.realms,
            modes: loaded.modes,
            scripts: settled.scripts,
            screens: PackScreens {
                defs: loaded.screens,
                inventory: inventory_screen,
            },
            skies: loaded.skies,
            gauges: loaded.gauges,
            renames: settled.renames,
        },
        fragments,
        merged,
    };
    Ok((loaded.registry, worldgen))
}

/// The player character `game` names in its `pack.ron` (`player_character`, the blocky format
/// of ADR 0043), which players' looks are resolved against ([`crate::appearance`]), with the layers
/// that `packs`, those of the world, add to it (`player/wardrobes/`); `None` for a game without one (players
/// then get no appearance). Read at start-up, before the app runs.
pub fn load_player_looks(
    content_dir: &Path,
    game: &str,
    packs: &[String],
) -> anyhow::Result<Option<crate::appearance::PlayerLooks>> {
    let mut files = Vec::with_capacity(packs.len());
    // Those of the games it is built on too: their packs' files are about them.
    let mut characters = BTreeSet::new();
    let mut own = None;
    for id in packs {
        let dir = content_dir.join(id);
        let path = dir.join("pack.ron");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let manifest = game_content::pack::parse_manifest(&text)
            .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
        // The rule `load_content` checked (the file is read again here), and `cargo xtask
        // content-report` too.
        let file = manifest
            .character_file()
            .with_context(|| format!("loading {}", path.display()))?;
        if let (Some(file), Some(name)) = (file, &manifest.player_character) {
            let name = format!("{id}:{name}");
            if id == game {
                own = Some((dir.join("player/characters").join(file), name.clone()));
            }
            characters.insert(name);
        }
        let folder = dir.join("player/wardrobes");
        let wardrobes = if folder.is_dir() {
            read_block_files(&folder)?
        } else {
            Vec::new()
        };
        files.push((dir.display().to_string(), manifest, wardrobes));
    }
    let Some((path, name)) = own else {
        return Ok(None);
    };
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut def = game_content::skins::load_skins(&path.display().to_string(), &text)
        .with_context(|| format!("loading {}", path.display()))?;
    let packs: Vec<_> = files
        .iter()
        .map(|(dir, manifest, files)| WardrobePack {
            dir,
            manifest,
            files,
        })
        .collect();
    game_content::skins::add_wardrobes(&mut def, &name, &characters, &packs)
        .context("loading the packs' wardrobes")?;
    Ok(Some(crate::appearance::PlayerLooks(def)))
}

/// What [`generate_world`] makes of an opened world, for [`insert_world`].
pub struct GeneratedWorld {
    pub spawn: ServerWorld,
    /// The far view's tile builds (ADR 0046): a generator of its own, whose caches never evict those of the chunks'.
    pub tiles: TileGenerator,
    /// What those two remember, to be shared with the generators of the other realms.
    pub columns: LandColumns,
}

/// The tokens a person gave for what a world does not do unasked as it starts.
#[derive(Clone, Copy, Default, Debug)]
pub struct StartConsents<'a> {
    /// To generating again its unreadable chunks around the spawn point (`opening/spawn_repair.rs`).
    pub regenerate: Option<&'a ConsentToken>,
    /// To going on with the land of this build's generator (`opening/new_land.rs`).
    pub new_land: Option<&'a ConsentToken>,
}

/// Builds the world generator of the opened world (the seed and settings of its `world.ron`,
/// never the configuration's, and the world's own block ids), places the spawn point and
/// makes the spawn area ready (see [`ServerWorld::open`]: each chunk loaded from the world
/// database, else generated), synchronously, and logs how long it took. The rest of the world
/// is acquired on demand once the app runs. The seed is logged
/// at `debug` only: it reveals the whole world. Then [`insert_world`].
///
/// Saved chunks of the spawn area that cannot be read stop the start, unless `regenerate` is
/// the consent token of exactly those chunks: the world is then backed up and they are
/// generated again (`opening/spawn_repair.rs`). So does a land another version of the generator made,
/// unless `new_land` is its token (`opening/new_land.rs`).
pub fn generate_world(
    config: &ServerConfig,
    world: &mut LoadedWorld,
    consents: StartConsents<'_>,
) -> anyhow::Result<GeneratedWorld> {
    let StartConsents {
        regenerate,
        new_land,
    } = consents;
    crate::opening::accept_new_land(world, new_land)?;
    let (seed, radius) = (world.meta.seed, config.spawn_pregen_radius.value);
    let started = Instant::now();
    let columns = LandColumns::new(config.worldgen_column_cache.value);
    let (mut generator, mut tiles) = generators(world, &columns)?;
    let saved = crate::world::SavedBlocks::of(Arc::new(world.registry.clone()))
        .judging_generated(content_changed(&world.report))
        .distrusting_fluid(fluid_may_flow(&world.report))
        .with_rules(world.content_rules.clone());
    let opened = match ServerWorld::open(generator, radius, &world.loads.0, &saved) {
        Err(SpawnAreaError::Unreadable { chunks }) => {
            crate::opening::repair_spawn(world, chunks, regenerate)?;
            (generator, tiles) = generators(world, &columns)?;
            ServerWorld::open(generator, radius, &world.loads.0, &saved)
        }
        opened => {
            if opened.is_ok() {
                crate::opening::spawn_is_readable(world, regenerate)?;
            }
            opened
        }
    };
    let sky = world.content.skies.world().map(|(_, rules)| rules);
    let spawn = opened
        .context("loading or generating the spawn area")?
        .with_biome_numbers(biome_numbers(sky, &world.worldgen));
    debug!(seed, world = %world.dir.display(), "world seed");
    info!(
        worldgen_version = world.worldgen.version,
        spawn_pregen_radius = radius,
        worldgen_algorithm = world.report.land_version,
        chunks = spawn.messages.0.len(),
        elapsed_ms = started.elapsed().as_millis(),
        loaded = spawn.on_disk.len(),
        "spawn area ready"
    );
    Ok(GeneratedWorld {
        spawn,
        tiles: TileGenerator::new(Arc::new(tiles)),
        columns,
    })
}

/// The world's generator and the one of the far view's tiles (ADR 0046), which gets its own:
/// the exact path fills its column caches, which must never evict the ones chunk generation
/// reads. The courses are found once for both.
fn generators(
    world: &LoadedWorld,
    columns: &LandColumns,
) -> anyhow::Result<(WorldGenerator, WorldGenerator)> {
    let generator = world
        .generator()
        .context("world generator")?
        .sharing_columns(&columns.chunks);
    let tiles = world
        .generator()
        .context("far view tile generator")?
        .sharing_courses(&generator)
        .sharing_columns(&columns.tiles);
    Ok((generator, tiles))
}

/// Whether the world's content changed since the world was made (ADR 0038: generated chunks'
/// interiors are then judged too), at this opening or an earlier one: a chunk nobody visited
/// since the change is still to be judged.
fn content_changed(report: &crate::opening::DatabaseReport) -> bool {
    !report.content_as_made
}

/// Whether the fluid the generator lays may have something to do (ADR 0047, amendment of
/// 2026-12-25): it was laid by other rules, or two versions of the generator made the land, and
/// where they meet neither knew the other.
fn fluid_may_flow(report: &crate::opening::DatabaseReport) -> bool {
    !report.fluid_as_made || report.land_version != report.made_by
}

/// Puts the opened world `world` in the app, with its spawn area `spawn` ([`generate_world`]): what it
/// keeps, its content and the rules of both. In both binaries, after [`add_server_plugins`] and before
/// `finish()`; what is the caller's own (its links, its console, its metrics) stays with it.
///
/// Most of what a world keeps has an empty form in an app that nobody gave a world: a server that
/// started without one of them would lose it, and say nothing. So `world` is taken apart here without
/// `..`: a field more does not compile until it goes in, or is said to be of no use to the app.
pub fn insert_world(
    app: &mut App,
    config: &ServerConfig,
    world: LoadedWorld,
    GeneratedWorld {
        spawn,
        tiles,
        columns,
    }: GeneratedWorld,
) -> anyhow::Result<()> {
    insert_world_rules(app, world.rules());
    let biomes = world.biomes();
    let LoadedWorld {
        meta,
        // In `biomes`.
        biomes_today: _,
        registry,
        database,
        clock,
        day,
        weather,
        players_harm,
        danger,
        loads,
        player_loads,
        player_ids,
        item_ids,
        lying,
        owed,
        creatures_there,
        report,
        content_rules,
        content,
        mod_data,
        packs,
        // Said in the log (`log_world`).
        dir: _,
        created: _,
        // In the generator, which `spawn` has.
        worldgen: _,
        fluids,
    } = world;
    let WorldContent {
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
        realms,
        // The world has the names of today by now (`open_world_database`).
        renames: _,
    } = content;
    let content_dir = &config.content_dir.value;
    let of_realms = (skies.clone(), items.clone());
    crate::insert_world_registry(
        app, registry, items, &bodies, screens, skies, &gauges, recipes, modes, &packs,
    )
    .context("building the registry snapshot clients receive")?;
    app.insert_resource(
        crate::ServedAssets::read(content_dir, &packs)
            .context("reading the packs' files clients receive")?,
    );
    follow_content_change(app, &report);
    insert_content_rules(app, content_rules);
    app.insert_resource(EmoteRules(emotes));
    insert_creatures(app, &creatures);
    insert_spawns(app, &creatures, &biomes, meta.seed);
    insert_loot(app, &loot, &biomes);
    insert_scripts(app, &scripts, &mod_data);
    watch_scripts(app, content_dir, &packs);
    Creatures::begin(app.world_mut(), creatures_there);
    app.insert_resource(database)
        .insert_resource(clock)
        .insert_main(day)
        .insert_main(weather)
        .insert_main(players_harm)
        .insert_main(danger)
        .insert_resource(loads)
        .insert_resource(player_loads)
        .insert_resource(player_ids)
        .insert_resource(item_ids)
        .insert_main(lying)
        .insert_main(owed);
    // The blocks as the tasks that make chunks have them.
    let blocks = app.world().get_resource::<WorldBlocks>();
    if let Some(registry) = blocks.and_then(|blocks| blocks.0.registry()) {
        let maker = LandMaker {
            registry: Arc::clone(registry),
            fluids,
            items: of_realms.1,
            skies: of_realms.0,
            biomes,
            columns,
        };
        if let Some(mut bodies) = app
            .world_mut()
            .get_resource_mut::<crate::gauges::BodyRules>()
        {
            bodies.give_realms(&realms);
        }
        let realms = WorldRealms::new(&realms, meta.seed, maker)
            .context("describing the realms of the packs")?;
        let guards = app.world().get_resource::<RealmGuards>();
        let realms = realms.guarded_by(&guards.cloned().unwrap_or_default());
        app.insert_resource(realms);
    }
    // Last: its chunks owe something by the rules, and bring what lies and lives in them.
    app.insert_main(tiles);
    spawn.insert_into(app);
    Ok(())
}

/// The creatures of the world's packs (ADR 0096), which only the server knows the deeds of. Call it after
/// [`insert_world_registry`](crate::insert_world_registry), whose bodies they move with, and after
/// [`insert_content_rules`]: they go round the blocks that harm, and hear bodies as far as the packs say.
pub fn insert_creatures(app: &mut App, creatures: &PackCreatures) {
    let bodies = app.world().get_resource::<game_sim::Bodies>();
    let blocks = app.world().get_resource::<game_sim::Blocks>();
    let rules = app.world().get_resource::<crate::gauges::BodyRules>();
    let perils = (blocks.zip(rules)).map_or_else(Perils::default, |(blocks, rules)| {
        what_hurts(&blocks.0, (&rules.flow, &rules.touch))
    });
    let items = app.world().get_resource::<game_sim::Items>();
    let types = (blocks.map(|blocks| &blocks.0), items.map(|items| &items.0));
    let nothing_said = HowLoud::default();
    let loud = (app.world().get_resource::<HowLoud>()).unwrap_or(&nothing_said);
    let kinds = Kinds::new(creatures, (bodies, loud), types, &perils);
    app.insert_resource(kinds);
}

/// Where the creatures of the packs come from (ADR 0096), in a world whose lands have these `biomes` and
/// whose seed is `seed`. Call it after [`insert_creatures`].
fn insert_spawns(app: &mut App, creatures: &PackCreatures, biomes: &WorldBiomes, seed: u64) {
    let world = app.world();
    let spawns = match (
        world.get_resource::<Kinds>(),
        world.get_resource::<game_sim::Blocks>(),
    ) {
        (Some(kinds), Some(blocks)) => WorldSpawns::new(creatures, kinds, &blocks.0, biomes, seed),
        _ => return,
    };
    app.insert_resource(spawns);
}

/// What the blocks give when they go (ADR 0092), in a world whose lands have these `biomes`. Call it
/// after [`insert_world_registry`](crate::insert_world_registry).
pub fn insert_loot(app: &mut App, loot: &PackLoot, biomes: &WorldBiomes) {
    let world = app.world_mut();
    let rules = match (
        world.get_resource::<game_sim::Blocks>(),
        world.get_resource::<game_sim::Items>(),
    ) {
        (Some(blocks), Some(items)) => LootRules::new(loot, blocks, items, biomes),
        _ => return,
    };
    let tables = crate::scripts::known::LootTables::new(loot, rules.clone());
    world.insert_resource(crate::scripts::known::WorldTables(Arc::new(tables)));
    world.insert_resource(rules);
}

/// The content's rules on the world's ids, which only the server reads: what each chunk that arrives
/// is judged with, and what the changes of the frames follow. After
/// [`insert_world_registry`](crate::insert_world_registry) and [`follow_content_change`] (what that says of the generated chunks is
/// handed on here) and before the spawn area enters the app, whose chunks may owe
/// something by them.
pub fn insert_content_rules(app: &mut App, rules: Arc<ContentRules>) {
    let world = app.world_mut();
    world.insert_resource(rules.collapse.clone());
    world.insert_resource(rules.scripted.clone());
    world.insert_resource(rules.containers.clone());
    world.insert_resource(rules.opens.clone());
    world.insert_resource(rules.works.clone());
    world.insert_resource(rules.keeping.clone());
    world.insert_resource(rules.leads.clone());
    world.init_main::<BlockData>();
    world.init_main::<BlockWork>();
    world.init_main::<BlockFluids>();
    let names = world.get_resource_or_init::<game_sim::GaugeNames>();
    let bodies =
        crate::gauges::BodyRules::new(Arc::clone(&rules.flow), Arc::clone(&rules.touch), &names)
            .with_statuses(&rules.statuses, &names)
            .with_consumed(&rules.consumed, &names)
            .with_held(&rules.held)
            .with_improvements(&rules.improvements);
    world.insert_resource(crate::inventory::Improves::new(
        &rules.improvements,
        &bodies,
    ));
    let flights = crate::flights::FlightRules::new(&rules.projectiles, &rules.thrown, &bodies);
    world.insert_resource(flights);
    world.insert_resource(bodies);
    world.insert_resource(crate::inventory::WornItems(Arc::clone(&rules.held)));
    world.insert_resource(crate::inventory::Holders(Arc::clone(&rules.holders)));
    let loud = (world.get_resource::<game_sim::Bodies>()).map_or_else(HowLoud::default, |bodies| {
        HowLoud::new(&rules.noises, bodies)
    });
    world.insert_resource(loud);
    world.insert_resource(WorldDaylight(rules.daylight));
    let lying = crate::lying::LyingRules::new(Arc::clone(&rules.touch), &rules.lying);
    world.insert_resource(lying);
    let weapons = crate::striking::Weapons::new(&rules.striking, &rules.touch);
    world.insert_resource(weapons);
    let mut distrusts = false;
    if let Some(mut blocks) = world.get_resource_mut::<crate::world::WorldBlocks>() {
        blocks.0 = blocks.0.clone().with_rules(Arc::clone(&rules));
        distrusts = blocks.0.distrusts_fluid();
    }
    let mut updates = world.take_main::<crate::mechanisms::BlockUpdates>();
    updates.follow(&rules, distrusts);
    world.insert_main(updates);
    // And those of each realm that opens later.
    begins_beside_main::<crate::mechanisms::BlockUpdates>(world, move |_, main| {
        let mut updates = main.beside();
        updates.follow(&rules, distrusts);
        updates
    });
}

/// After [`insert_world_registry`](crate::insert_world_registry): when the world's content changed since
/// it was made, the chunks generated this run have their interiors judged too (ADR 0038: a pack
/// may have narrowed a rule the generator's blocks follow), and their fluid looked at when what it
/// rests on changed (ADR 0047).
pub fn follow_content_change(app: &mut App, report: &crate::opening::DatabaseReport) {
    if let Some(mut blocks) = app
        .world_mut()
        .get_resource_mut::<crate::world::WorldBlocks>()
    {
        blocks.0 = blocks
            .0
            .clone()
            .judging_generated(content_changed(report))
            .distrusting_fluid(fluid_may_flow(report));
    }
}

/// Logs the packs loaded for the world, with their versions (ADR 0011), and those it plays with
/// that are not installed.
pub fn log_packs(packs: &WorldPacks) {
    info!("packs loaded: {}", packs.loaded.join(", "));
    for pack in &packs.absent {
        warn!(
            "the pack `{pack}` this world plays with is not installed: the world has none of its \
             blocks (install it again, or take it out of `packs` in its world.ron)"
        );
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
        mode = world.meta.mode.as_deref().unwrap_or("none written"),
        cheats_used = world.report.cheats_used.as_deref().unwrap_or("never"),
        "{}",
        if world.created {
            "world created"
        } else {
            "world opened"
        }
    );
    if let Some(mode) = &world.meta.mode
        && world.content.modes.number(mode).is_none()
    {
        let instead = world
            .rules()
            .mode
            .and_then(|mode| world.content.modes.get(mode));
        warn!(
            mode,
            instead = instead.map_or("none", |(name, _)| name),
            "no pack has the mode this world's players start in"
        );
    }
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
    use game_content::config::{ConfigOrigin, Sourced};
    use game_content::renamed::NameKind;

    const GAME: &str = game_content::test_support::GAME_PACK_ID;
    const ON_ENGINE: &str = r#"(id: "mossholm", version: "*")"#;
    const LAMP: (&str, &str) = ("lamp.ron", "(color: (250, 240, 200))");

    /// The choice of the game pack `id`, without add-on packs.
    fn game(id: &str) -> PackChoice {
        choice(id, &[])
    }

    fn choice(game: &str, add_ons: &[&str]) -> PackChoice {
        PackChoice {
            game: Some(game.to_owned()),
            add_ons: add_ons.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    /// Writes the pack `id` in `content`: its `pack.ron`, built on `depends`, and its blocks.
    fn write_pack(content: &Path, id: &str, depends: &str, blocks: &[(&str, &str)]) {
        let dir = content.join(id);
        std::fs::create_dir_all(dir.join("blocks")).unwrap();
        std::fs::write(
            dir.join("pack.ron"),
            format!(r#"(id: "{id}", version: "1.2.0", api_version: 1, depends: [{depends}])"#),
        )
        .unwrap();
        for (file, text) in blocks {
            std::fs::write(dir.join("blocks").join(file), text).unwrap();
        }
    }

    #[test]
    fn the_repository_content_loads_from_disk() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (registry, _) = load_content(content, &PackChoice::default()).unwrap();
        let embedded = game_content::test_support::shipped_registry();
        assert_eq!(registry, embedded);
    }

    /// The repository's own pack of creatures changes one of the game's, and where it comes from, and what its own is based on
    /// it leaves out what it does not want of it.
    #[test]
    fn the_example_pack_changes_a_creature_of_the_game() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let load = |add_ons: &[&str]| {
            let (_, worldgen) = load_content(content, &choice(GAME, add_ons)).unwrap();
            worldgen.content.creatures
        };
        let (plain, changed) = (load(&[]), load(&["examples_creatures"]));
        let does = |creatures: &PackCreatures, name: &str| {
            let creature = creatures.get(name).unwrap();
            let mut deeds = creature.does.iter();
            deeds.any(|deed| deed.name == "see_the_load")
        };
        let donkey = "mossholm_survival:donkey";
        assert!(!does(&plain, donkey));
        assert!(does(&changed, donkey));
        assert!(!does(&changed, "examples_creatures:pack_donkey"));
        // A saddle makes a porter of the donkey, neither of its foal nor of a porter.
        let porter = "examples_creatures:pack_donkey";
        let saddled = |name: &str| {
            let takes = &changed.get(name).unwrap().takes;
            let rule = takes.iter().find(|rule| rule.name == "saddled");
            rule.and_then(|rule| rule.becomes.as_deref())
        };
        assert_eq!(saddled(donkey), Some(porter));
        assert_eq!(
            [saddled("mossholm_survival:donkey_foal"), saddled(porter)],
            [None, None]
        );
        // One that lives on less than others is so whatever it is based on the donkey for: a foal hands it on.
        let thrifty = |creatures: &PackCreatures, name: &str| {
            let traits = &creatures.get(name).unwrap().traits;
            traits.contains_key("thrifty")
        };
        assert!(!thrifty(&plain, donkey));
        for name in [donkey, "mossholm_survival:donkey_foal", porter] {
            assert!(thrifty(&changed, name), "{name}");
        }
        // It throws what is this pack's own; neither what bears a load nor what has no strike does.
        let kicks = |name: &str| {
            let mut deeds = changed.get(name).unwrap().does.iter();
            deeds.any(|deed| deed.name == "kick_clod")
        };
        assert!(kicks(donkey) && !kicks(porter) && !kicks("mossholm_survival:donkey_foal"));
        let clod = changed.get(donkey).unwrap().strikes["clod"].throws.as_ref();
        assert_eq!(clod.unwrap().projectile, "examples_creatures:clod");
        for (name, deed) in [
            ("boar", "dig_up"),
            ("raccoon", "let_itself_in"),
            ("wolf", "call_the_pack"),
        ] {
            let named = |creatures: &PackCreatures| {
                let creature = creatures.get(&format!("mossholm_survival:{name}"));
                let mut deeds = creature.unwrap().does.iter();
                deeds.any(|one| one.name == deed)
            };
            assert!(!named(&plain) && named(&changed), "{name}");
        }
        // What one of the game has by itself, of this pack.
        let hound = "mossholm_survival:bramblehound";
        assert!(plain.get(hound).unwrap().statuses.is_empty());
        let [dazzled] = &changed.get(hound).unwrap().statuses[..] else {
            panic!("one status");
        };
        assert_eq!(dazzled.status, "examples_creatures:dazzled");
        // They eat one thing more of what lies; and its own lands better.
        let gleans = |name: &str| {
            let mut deeds = changed.get(name).unwrap().does.iter();
            deeds.any(|deed| deed.name == "glean")
        };
        assert!(gleans(donkey) && gleans(porter));
        // What its own says of its senses, and what it leaves out of them.
        let own = changed.get("examples_creatures:pack_donkey").unwrap();
        assert_eq!(own.resists.get("mossholm_survival:fall"), Some(&50));
        let senses = own.senses.unwrap();
        assert_eq!((senses.remembers_s, senses.blames_s), (4.0, 30.0));
        assert_eq!(senses.sees.unwrap().sneaking, 1.0);
        let comes = |creatures: &PackCreatures, name: &str| {
            let mut spawns = creatures.spawns();
            spawns.any(|(spawn, _)| spawn == name)
        };
        assert!(comes(&plain, donkey) && !comes(&changed, donkey));
        assert!(comes(&changed, "examples_creatures:more_donkeys"));
        let live = |creatures: &PackCreatures| -> Vec<u16> {
            let spawns = creatures
                .spawns()
                .filter(|(_, says)| says.creature == donkey);
            spawns
                .filter_map(|(_, says)| Some(says.population?.most))
                .collect()
        };
        assert_eq!((live(&plain), live(&changed)), (vec![3], vec![6]));
    }

    /// The repository's own coin says when and from how far it is picked up.
    #[test]
    fn the_example_coin_is_picked_up_in_its_own_way() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (_, worldgen) = load_content(content, &choice(GAME, &["examples"])).unwrap();
        let mut lying = worldgen.rules.lying.iter();
        let (_, coin) = lying.find(|&(item, _)| item == "examples:coin").unwrap();
        let times = (coin.taken_after_s, coin.thrower_waits_s);
        assert_eq!(times, (Some(200), Some(1800)));
        assert_eq!(coin.taken_within, Some(2 * game_voxel::SUB_BLOCK_UNITS));
    }

    /// The repository's own pack of what a hand does: a tool of two classes, and an item that says how it is placed, whose
    /// tag of blocks is the game's.
    #[test]
    fn the_example_items_of_the_hand_say_what_they_do() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (_, worldgen) = load_content(content, &choice(GAME, &["examples_hands"])).unwrap();
        let items = &worldgen.content.items;
        let get = |name: &str| items.get(items.id_of(name).unwrap()).unwrap();
        let auger = get("examples_hands:auger");
        assert!(auger.is_tool("mossholm_survival:pickaxe", 2));
        assert!(auger.is_tool("mossholm_survival:shovel", 2));
        let stake = get("examples_hands:stake");
        assert_eq!(stake.placing.consumes, 2);
        let on = |block: &str| stake.placing.on.iter().any(|on| on == block);
        assert!(on("mossholm_survival:dirt") && !on("mossholm_survival:stone"));
        assert_eq!(stake.lies.floats, Some(50));

        let flights = items.flights();
        let flies = |name: &str| flights.get(get(name).projectile.unwrap()).unwrap();
        let javelin = get("examples_hands:javelin");
        assert!(javelin.drawn.is_some() && javelin.throws.as_ref().unwrap().itself());
        assert_eq!(flies("examples_hands:javelin").0, "examples_hands:javelin");
        let (_, bouncer) = flies("examples_hands:bouncer");
        assert!(bouncer.bounces.is_some() && get("examples_hands:bouncer").drawn.is_none());
        for released in ["examples_hands:buckler", "examples_hands:snare_wand"] {
            let item = get(released);
            assert!(item.drawn.is_some() && item.throws.is_none(), "{released}");
        }
        assert!(flights.number("examples_hands:snare").is_some());
    }

    /// Two edges are never on one blade, a pack's recipe improves the game's sword, and what an ore gives may be more.
    #[test]
    fn the_example_improvements_go_on_what_they_say() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (_, worldgen) = load_content(content, &choice(GAME, &["examples_hands"])).unwrap();
        let items = &worldgen.content.items;
        let (table, id) = (items.improvements(), |name: &str| {
            items.id_of(name).unwrap()
        });
        let number = |name: &str| table.number(&format!("examples_hands:{name}")).unwrap();
        let (sword, auger) = (
            id("mossholm_survival:iron_sword"),
            id("examples_hands:auger"),
        );
        let raised = |item, has: &[(u16, u8)], name: &str| {
            table.raised(item, (has, 0), (number(name), None)).ok()
        };
        assert_eq!(raised(sword, &[], "honed"), Some(1));
        assert_eq!(raised(sword, &[(number("honed"), 2)], "honed"), Some(3));
        assert_eq!(raised(sword, &[(number("honed"), 2)], "searing"), None);
        assert_eq!(raised(sword, &[(number("honed"), 2)], "lasting"), Some(1));
        assert_eq!(raised(auger, &[(number("brisk"), 1)], "bountiful"), None);
        assert_eq!(raised(auger, &[], "honed"), None);
        let shears = id("mossholm_survival:shears");
        assert_eq!(raised(shears, &[], "bountiful"), Some(1));

        let recipes = &worldgen.content.recipes;
        let honing = recipes.named("examples_hands:honed_sword").unwrap();
        let improves = honing.ingredients.iter().find_map(|one| one.improves);
        assert_eq!(improves, Some((number("honed"), None)));
    }

    /// The example of realms says its two lands, changes the one it has made, and has creatures come there alone. Its quarry is a
    /// land to walk on, and nothing of it is in the land of the world.
    #[test]
    fn the_example_pack_has_two_realms() {
        use game_content::realms::{ComesBack, Generation};
        use game_voxel::ChunkPos;

        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let load = |add_ons: &[&str]| load_content(content, &choice(GAME, add_ons)).unwrap();
        let (_, plain) = load(&[]);
        let (registry, worldgen) = load(&["examples_realms"]);
        assert!(plain.content.realms.is_empty());
        assert_eq!(worldgen.merged, plain.merged, "the world's own land");

        let realms = &worldgen.content.realms;
        let names: Vec<&str> = realms.iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                "examples_realms:arena",
                "examples_realms:quarry",
                "examples_realms:trial"
            ]
        );
        let arena = realms.get("examples_realms:arena").unwrap();
        assert!(matches!(arena.generation, Generation::Flat { top: 0, .. }));
        assert_eq!(arena.edge.chunks(), Some(2));
        assert_eq!(arena.inventory.as_deref(), Some("examples_realms:arena"));
        assert_eq!(arena.comes_back, ComesBack::Arrival);
        assert_eq!(arena.statuses.len(), 1);
        let quarry = realms.get("examples_realms:quarry").unwrap();
        let Generation::Land(land) = &quarry.generation else {
            panic!("{:?}", quarry.generation);
        };
        assert_eq!(land.changes.len(), 1);
        assert_eq!(land.settings.features.scatters.len(), 1);

        let goats = "examples_realms:quarry_goats";
        let mut spawns = worldgen.content.creatures.spawns();
        let (_, goats) = spawns.find(|(name, _)| *name == goats).unwrap();
        assert!(goats.comes_in("examples_realms:quarry"));
        assert!(!goats.comes_in(MAIN_REALM));
        let biomes = worldgen.biomes();
        assert!(
            biomes
                .surface_names()
                .any(|name| name == "examples_realms:quarry")
        );

        let generator = WorldGenerator::new(7, &land.settings, &registry).unwrap();
        let ground = generator.estimate(0, 0).surface;
        assert!((0..96).contains(&ground), "{ground}");
        let under = generator.generate_chunk(ChunkPos::new(0, -1, 0));
        let stone = registry.id_of("mossholm_survival:stone");
        assert_eq!(Some(under.get(game_voxel::LocalPos::default())), stone);
    }

    /// What the game's bow throws is what is tagged, and the example quiver supplies it.
    #[test]
    fn the_bow_takes_arrows_and_the_example_quiver_supplies_them() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (_, worldgen) = load_content(content, &choice(GAME, &["examples_worn"])).unwrap();
        let items = &worldgen.content.items;
        let id = |name: &str| items.id_of(name).unwrap();
        let bow = items.get(id("mossholm_survival:bow")).unwrap();
        let throws = bow.throws.as_ref().unwrap();
        assert!(throws.takes(id("mossholm_survival:arrow")));
        assert!(!throws.takes(id("mossholm_survival:stick")));
        assert!(worldgen.rules.holders.supplies("examples_worn:quiver"));
        assert!(!worldgen.rules.holders.supplies("examples_worn:satchel"));
    }

    /// The pack of creatures changes how the game's donkeys move, and those whose body is based on it; the player and every other
    /// body stay as they are, and each keeps its place.
    #[test]
    fn the_example_pack_changes_a_body_of_the_game() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let load = |add_ons: &[&str]| {
            let (_, worldgen) = load_content(content, &choice(GAME, add_ons)).unwrap();
            worldgen.content.bodies
        };
        let (plain, changed) = (load(&[]), load(&["examples_creatures"]));
        assert_eq!(plain.players(), changed.players());
        assert_eq!(plain.iter().len(), changed.iter().len());
        let mut others = Vec::new();
        for ((name, was), (same, is)) in plain.iter().zip(changed.iter()) {
            assert_eq!(name, same);
            if was != is {
                assert_eq!((was.feels.slip, is.feels.slip), (None, Some(0)), "{name}");
                others.push(name);
            }
        }
        assert_eq!(
            others,
            ["mossholm_survival:donkey", "mossholm_survival:donkey_foal"]
        );
    }

    /// An add-on changes the body that the game gives its players, and one that no simulation can move once it is changed
    /// is told with its own file and the one that changed it: each value alone is within its range.
    #[test]
    fn an_add_on_changes_the_players_body_and_is_named_when_it_cannot_be() {
        let folder = crate::test_support::TempDir::new("content", "body_changes");
        let content = crate::test_support::copied_content(&folder.0);
        let on_game = format!(r#"{ON_ENGINE}, (id: "{GAME}", version: "*")"#);
        write_pack(&content, "light", &on_game, &[]);
        let changes = content.join("light").join("body_changes");
        std::fs::create_dir(&changes).unwrap();
        let file = changes.join("player.ron");
        let load = |changes: &str| {
            let text = format!(r#"(bodies: ["{GAME}:player"], changes: ({changes}))"#);
            std::fs::write(&file, text).unwrap();
            load_content(&content, &choice(GAME, &["light"]))
        };

        let (_, worldgen) = load("jump: (height: 2.5)").unwrap();
        let bodies = &worldgen.content.bodies;
        let players = usize::from(bodies.players().unwrap());
        let (name, body) = bodies.iter().nth(players).unwrap();
        assert_eq!(name, format!("{GAME}:player"));
        assert_eq!(body.jump.height, Some(10_240));

        let error = format!("{:#}", load("height: 1, eyes: 2").unwrap_err());
        let own = content.join(GAME).join("bodies").join("player.ron");
        let own = format!("{}, changed by ", own.display());
        assert!(
            error.contains(&own) && error.contains("body_changes/player.ron: `eyes`"),
            "{error}"
        );
        // The worlds without it play on.
        load_content(&content, &game(GAME)).unwrap();
    }

    /// It changes a gauge of the game too: one change by its name, and nothing else, so that the clients are told the same.
    #[test]
    fn the_example_pack_changes_a_gauge_of_the_game() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let load = |add_ons: &[&str]| {
            let (_, worldgen) = load_content(content, &choice(GAME, add_ons)).unwrap();
            worldgen.content.gauges
        };
        let (plain, changed) = (load(&[]), load(&["examples_creatures"]));
        assert_eq!(plain.table(), changed.table());
        let mut back = Vec::new();
        for ((name, was), (same, is)) in plain.iter().zip(changed.iter()) {
            assert_eq!(name, same);
            assert_eq!(was.changes.len(), is.changes.len(), "{name}");
            for (was, is) in was.changes.iter().zip(&is.changes) {
                if was != is {
                    back.push((name, is.name.as_deref(), was.each_s, is.each_s));
                }
            }
        }
        let breath = "mossholm_survival:breath";
        assert_eq!(back, [(breath, Some("back"), 4_000, 8_000)]);
    }

    /// Another example changes items, a status and a mode of the game, a field at a time: all the rest stays as it was.
    #[test]
    fn the_example_pack_changes_items_a_status_and_a_mode_of_the_game() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let load = |add_ons: &[&str]| load_content(content, &choice(GAME, add_ons)).unwrap().1;
        let (plain, changed) = (load(&[]), load(&["examples_hands"]));
        let item = |from: &PackWorldgen, name: &str| {
            let items = &from.content.items;
            let id = items.id_of(&format!("{GAME}:{name}")).unwrap();
            items.get(id).unwrap().clone()
        };
        for tool in ["wooden_axe", "wooden_pickaxe", "wooden_shovel"] {
            let (was, mut is) = (item(&plain, tool), item(&changed, tool));
            let wears = is.durability.as_mut().unwrap();
            assert_eq!((was.uses(), wears.max), (Some(60), 90), "{tool}");
            wears.max = 60;
            assert_eq!(was, is, "{tool}");
        }
        assert_eq!(item(&plain, "iron_pickaxe"), item(&changed, "iron_pickaxe"));

        let poison = |from: &PackWorldgen| {
            let name = format!("{GAME}:poison");
            let mut all = from.rules.statuses.iter();
            all.find(|(status, _)| *status == name).unwrap().1.clone()
        };
        let (was, is) = (poison(&plain), poison(&changed));
        assert_eq!((was.body.walk, is.body.walk), (-15, -30));
        assert_eq!((was.cannot.len(), is.cannot.len()), (0, 1));
        assert_eq!((was.gauges, was.again), (is.gauges, is.again));

        let modes = |from: &PackWorldgen| {
            let modes = from.content.modes.iter();
            let modes = modes.map(|(name, rules)| (name.to_owned(), rules.clone()));
            modes.collect::<BTreeMap<_, _>>()
        };
        let (was, mut is) = (modes(&plain), modes(&changed));
        let creative = is.get_mut(&format!("{GAME}:creative")).unwrap();
        assert_eq!(creative.more_reach, Some(2 * game_voxel::SUB_BLOCK_UNITS));
        creative.more_reach = Some(game_voxel::SUB_BLOCK_UNITS / 2);
        assert_eq!(was, is);
    }

    /// The same example says what one of its items and one of its improvements were called; the engine, that its blocks were of
    /// another pack.
    #[test]
    fn what_the_packs_gave_up_is_known_under_its_name_of_today() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (_, pack) = load_content(content, &choice(GAME, &["examples_hands"])).unwrap();
        let renames = &pack.content.renames;
        for (kind, was, is) in [
            (
                NameKind::Item,
                "examples_hands:spear",
                "examples_hands:javelin",
            ),
            (
                NameKind::Improvement,
                "examples_hands:sharpened",
                "examples_hands:honed",
            ),
            (NameKind::Block, "core:air", "mossholm:air"),
        ] {
            assert_eq!(renames.today(kind, was), is);
        }
    }

    /// What is only wrong beside the packs' other files is told with the files that changed the gauge: its own is not at
    /// fault.
    #[test]
    fn a_harm_that_a_changed_gauge_cannot_have_is_told_with_the_change() {
        let folder = crate::test_support::TempDir::new("content", "gauge_changes");
        let content = crate::test_support::copied_content(&folder.0);
        let on_game = format!(r#"{ON_ENGINE}, (id: "{GAME}", version: "*")"#);
        write_pack(&content, "cold", &on_game, &[]);
        let changes = content.join("cold").join("rules/gauge_changes");
        std::fs::create_dir_all(&changes).unwrap();
        // It takes from another gauge.
        let text = format!(
            r#"(gauges: ["{GAME}:breath"], changes: (changes: [(each_s: -1, harm: "{GAME}:drowning")]))"#
        );
        std::fs::write(changes.join("breath.ron"), text).unwrap();
        let error = load_content(&content, &choice(GAME, &["cold"])).unwrap_err();
        let error = format!("{error:#}");
        assert!(
            error.contains("rules/gauge_changes/breath.ron: harm") && error.contains("takes from"),
            "{error}"
        );
        // The worlds without it play on.
        load_content(&content, &game(GAME)).unwrap();
    }

    /// It changes a table of the game too: one entry said again, one more, and which file did it.
    #[test]
    fn the_example_pack_changes_what_a_creature_of_the_game_leaves() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let load = |add_ons: &[&str]| {
            let (_, worldgen) = load_content(content, &choice(GAME, add_ons)).unwrap();
            worldgen.content.loot
        };
        let (plain, changed) = (load(&[]), load(&["examples_creatures"]));
        let table = "mossholm_survival:horse";
        let gives = |loot: &PackLoot| -> Vec<(Option<String>, u16)> {
            let entries = loot.tables[table].entries.iter();
            entries
                .map(|entry| (entry.item.clone(), entry.count.most))
                .collect()
        };
        let leather = || Some("mossholm_survival:leather".to_owned());
        let bell = Some("examples_creatures:porter_bell".to_owned());
        assert_eq!(gives(&plain), [(leather(), 2)]);
        assert_eq!(gives(&changed), [(bell, 1), (leather(), 3)]);
        assert!(plain.changed.is_empty());
        let files = &changed.changed[table];
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("crafting/loot/lost_bells.ron"));
        // Those of a group at once, and a table of its own in one of the game's.
        for table in &changed.groups["mossholm_survival:fish"] {
            let files = &changed.changed[table];
            assert!(
                files[0].ends_with("crafting/loot/swallowed_bells.ron"),
                "{table}"
            );
        }
        assert_eq!(changed.groups["mossholm_survival:fish"].len(), 3);
        assert!(
            changed.groups["mossholm_survival:animals"].contains("examples_creatures:pack_donkey")
        );
    }

    /// Looks are resolved with what the world's packs add to the game's character, and with nothing of
    /// a pack that is only installed; one that does not hold stops the start, naming its file.
    #[test]
    fn a_worlds_packs_dress_its_players() {
        let shipped = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")).join(GAME);
        let folder = crate::test_support::TempDir::new("content", "wardrobes");
        let content = &folder.0;
        let character = Path::new("player/characters").join("player.ron");
        std::fs::create_dir_all(content.join(GAME).join("player/characters")).unwrap();
        for file in [Path::new("pack.ron"), &character] {
            std::fs::copy(shipped.join(file), content.join(GAME).join(file)).unwrap();
        }
        write_pack(content, "mossholm", "", &[]);
        let wardrobe = |id: &str, category: &str| {
            let on_game = format!(r#"(id: "{GAME}", version: "*")"#);
            write_pack(content, id, &on_game, &[]);
            let dir = content.join(id).join("player/wardrobes");
            std::fs::create_dir_all(&dir).unwrap();
            let text = format!(
                r#"(character: "{GAME}:player", layers: {{
                    "hair/tail": (category: "{category}", shape: "slim", image: "tail.png"),
                }}, parts: {{
                    "wings": (slot: "back", model: "wings.glb", attach: "back_slot"),
                }})"#
            );
            std::fs::write(dir.join("player.ron"), text).unwrap();
        };
        wardrobe("barber", "hair");
        wardrobe("faulty", "tail");
        let looks = |more: &[&str]| {
            let packs: Vec<_> = ["mossholm", GAME]
                .iter()
                .chain(more)
                .map(|id| (*id).to_owned())
                .collect();
            load_player_looks(content, GAME, &packs)
        };

        let own = looks(&[]).unwrap().unwrap().0;
        assert!(own.layers.keys().all(|id| !id.contains(':')));
        let dressed = looks(&["barber"]).unwrap().unwrap().0;
        assert_eq!(dressed.layers["barber:hair/tail"].category, "hair");
        assert_eq!(dressed.layers.len(), own.layers.len() + 1);
        assert_eq!(dressed.parts["barber:wings"].slot, "back");
        let error = format!("{:#}", looks(&["barber", "faulty"]).unwrap_err());
        assert!(
            error.contains("player.ron") && error.contains("no category `tail`"),
            "{error}"
        );
    }

    /// The engine pack and a game pack side by side, as ADR 0039 lays them out: the
    /// game's blocks under its own namespace, its `worldgen.ron` naming them, air from the
    /// engine pack; a stray file or a second game in the folder stops the start.
    #[test]
    fn a_game_pack_beside_the_engine_pack_loads_with_its_own_generator() {
        let shipped = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (shipped_engine, shipped_game) = (
            shipped.join(game_content::pack::ENGINE_PACK_ID),
            shipped.join(game_content::test_support::GAME_PACK_ID),
        );
        let folder = crate::test_support::TempDir::new("content", "game_pack");
        let content = &folder.0;
        let engine = content.join("mossholm");
        let game_dir = content.join("stone_age");
        std::fs::create_dir_all(engine.join("blocks")).unwrap();
        std::fs::create_dir_all(game_dir.join("blocks")).unwrap();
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
            game_dir.join("pack.ron"),
            r#"(id: "stone_age", version: "1.0.0", api_version: 1, game: true,
                depends: [(id: "mossholm", version: "^0.1")])"#,
        )
        .unwrap();
        let renamed = |text: String| text.replace("mossholm_survival:", "stone_age:");
        crate::test_support::copy_definitions(&shipped_game, &game_dir, renamed);

        let (registry, worldgen) = load_content(content, &PackChoice::default()).unwrap();
        assert_eq!(
            registry.id_of(game_voxel::AIR_NAME),
            Some(game_voxel::BlockId::AIR)
        );
        assert!(registry.id_of("stone_age:stone").is_some());
        assert!(registry.id_of("mossholm_survival:stone").is_none());
        assert_eq!(worldgen.path, game_dir.join("world/worldgen.ron"));
        assert_eq!(worldgen.settings.default_block, "stone_age:stone");

        // Every body no simulation can move is told at its file, before any world is made (ADR
        // 0055): each value alone is within its range.
        std::fs::create_dir_all(game_dir.join("bodies")).unwrap();
        for stem in ["blind", "giant"] {
            let file = game_dir.join("bodies").join(format!("{stem}.ron"));
            std::fs::write(file, "(height: 1, eyes: 2)").unwrap();
        }
        let error = format!(
            "{:#}",
            load_content(content, &PackChoice::default()).unwrap_err()
        );
        for stem in ["blind", "giant"] {
            let file = game_dir.join("bodies").join(format!("{stem}.ron"));
            assert!(
                error.contains(&format!("{}: `eyes` (2.000)", file.display())),
                "{error}"
            );
            std::fs::remove_file(file).unwrap();
        }

        std::fs::write(content.join("notes.txt"), "").unwrap();
        let error = format!(
            "{:#}",
            load_content(content, &PackChoice::default()).unwrap_err()
        );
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
        let error = format!(
            "{:#}",
            load_content(content, &PackChoice::default()).unwrap_err()
        );
        assert!(
            error.contains("several loaded packs are games, choose one: creative, stone_age"),
            "{error}"
        );
        // A world names its game: only that game and the engine pack load, the
        // other game is never read (its folder has no blocks/ nor worldgen.ron here).
        let (registry, worldgen) = load_content(content, &game("stone_age")).unwrap();
        assert_eq!(worldgen.pack, "stone_age");
        assert!(registry.id_of("stone_age:stone").is_some());
        let error = format!(
            "{:#}",
            load_content(content, &game("creative")).unwrap_err()
        );
        assert!(error.contains("creative"), "{error}");
        let error = format!("{:#}", load_content(content, &game("absent")).unwrap_err());
        assert!(
            error.contains("game pack `absent` is not installed"),
            "{error}"
        );
        // Every bad manifest of the folder is named. Failed before: the first alone.
        std::fs::write(content.join("creative/pack.ron"), "(id: 3)").unwrap();
        std::fs::create_dir_all(content.join("other")).unwrap();
        std::fs::write(content.join("other/pack.ron"), "").unwrap();
        let error = format!(
            "{:#}",
            load_content(content, &PackChoice::default()).unwrap_err()
        );
        for pack in ["creative", "other"] {
            let dir = content.join(pack).display().to_string();
            assert!(error.contains(&format!("{dir}/pack.ron:")), "{error}");
        }
    }

    /// ADR 0039 and ADR 0072: a configured `game_pack` wins over the world's own (the
    /// world is then refused, naming both: `world::folder`'s `a_world_of_another_game_is_refused`),
    /// as configured `packs` do; unset, the world's game and add-on packs; no world, none (the
    /// only game pack); a world this build cannot read says why before any content is loaded.
    #[test]
    fn the_packs_to_load_are_the_settings_else_the_worlds() {
        let from_file = || ConfigOrigin::file("server.ron");
        let folder = crate::test_support::TempDir::new("game", "to_load");
        let mut config = crate::test_support::worlds_config(&folder.0);
        assert_eq!(
            packs_to_load(&config).unwrap(),
            PackChoice::default(),
            "no world yet"
        );
        let (registry, mut pack) = crate::test_support::shipped_content();
        pack.packs.add_ons = BTreeSet::from(["lamps".to_owned()]);
        drop(crate::world::open_world(&config.world_to_open(), &registry, &pack).unwrap());
        assert_eq!(packs_to_load(&config).unwrap(), choice(GAME, &["lamps"]));
        config.packs = Sourced::new(BTreeSet::from(["wires".to_owned()]), from_file());
        assert_eq!(packs_to_load(&config).unwrap(), choice(GAME, &["wires"]));
        config.packs = Sourced::new(BTreeSet::new(), from_file());
        assert_eq!(
            packs_to_load(&config).unwrap(),
            game(GAME),
            "none asked for"
        );
        config.choose_world(config.world_name.value.clone());
        // The world's own game asked for by name keeps the world's packs; another drops them.
        config.game_pack = Sourced::new(GAME.to_owned(), from_file());
        assert_eq!(packs_to_load(&config).unwrap(), choice(GAME, &["lamps"]));
        config.game_pack = Sourced::new("creative".to_owned(), from_file());
        assert_eq!(packs_to_load(&config).unwrap(), game("creative"));
        config.choose_world(config.world_name.value.clone());
        let world_file = folder
            .0
            .join(&config.world_name.value)
            .join(crate::world::WORLD_FILE);
        let text = std::fs::read_to_string(&world_file).unwrap();
        std::fs::write(&world_file, text.replace("version: 3,", "version: 2,")).unwrap();
        let error = format!("{:#}", packs_to_load(&config).unwrap_err());
        assert!(error.contains("engine and game split"), "{error}");
    }

    /// Audit 2, MODULARITE-01: a pack made for the shipped game is loaded in the worlds that
    /// chose it, with its blocks and its own dependency, and in no other; the order the choice
    /// names packs in changes nothing. Failed before: no world ever loaded it.
    #[test]
    fn an_add_on_pack_is_loaded_for_a_world_that_chose_it() {
        let folder = crate::test_support::TempDir::new("content", "add_on");
        let content = crate::test_support::copied_content(&folder.0);
        let on_game =
            format!(r#"{ON_ENGINE}, (id: "{GAME}", version: "*"), (id: "wires", version: "*")"#);
        write_pack(&content, "lamps", &on_game, &[LAMP]);
        write_pack(&content, "wires", ON_ENGINE, &[("wire.ron", LAMP.1)]);
        let items = content.join("lamps").join("items");
        std::fs::create_dir(&items).unwrap();
        std::fs::write(items.join("wick.ron"), "(stack: (max: 16))").unwrap();

        let (plain, worldgen) = load_content(&content, &game(GAME)).unwrap();
        assert!(plain.id_of("lamps:lamp").is_none());
        assert!(worldgen.content.items.id_of("lamps:wick").is_none());
        // The repository's own add-on packs are in the folder too, and no world here chose them.
        let left = |worldgen: &PackWorldgen| -> Vec<String> {
            let ids = worldgen.packs.left_out.iter();
            ids.map(|(id, _)| id.clone()).collect()
        };
        assert_eq!(
            left(&worldgen),
            [
                "examples",
                "examples_bank",
                "examples_creatures",
                "examples_hands",
                "examples_land",
                "examples_realms",
                "examples_worn",
                "lamps",
                "wires"
            ]
        );

        let (with, worldgen) = load_content(&content, &choice(GAME, &["lamps"])).unwrap();
        assert!(with.id_of("lamps:lamp").is_some());
        assert!(with.id_of("wires:wire").is_some());
        // Its items too: its own, and the one that places its block.
        assert!(worldgen.content.items.id_of("lamps:wick").is_some());
        assert!(worldgen.content.items.id_of("lamps:lamp").is_some());
        assert_eq!(
            left(&worldgen),
            [
                "examples",
                "examples_bank",
                "examples_creatures",
                "examples_hands",
                "examples_land",
                "examples_realms",
                "examples_worn"
            ]
        );
        assert!(worldgen.packs.absent.is_empty());
        let loaded = worldgen.packs.loaded.join(", ");
        assert!(loaded.starts_with("mossholm "), "{loaded}");
        assert!(loaded.ends_with("wires 1.2.0, lamps 1.2.0"), "{loaded}");
        // The game's own blocks are the same with it and without it.
        for (_, name, _, _) in plain.iter() {
            assert!(with.id_of(name).is_some(), "{name}");
        }

        // Not installed: said, for the world's opening to judge.
        let (_, worldgen) = load_content(&content, &choice(GAME, &["gone"])).unwrap();
        assert_eq!(worldgen.packs.absent, BTreeSet::from(["gone".to_owned()]));
        // Installed without what it needs: refused, naming both.
        std::fs::rename(content.join("wires"), folder.0.join("wires")).unwrap();
        let error = load_content(&content, &choice(GAME, &["lamps"])).unwrap_err();
        let error = format!("{error:#}");
        assert!(
            error.contains("lamps") && error.contains("wires"),
            "{error}"
        );
        // A world that did not choose it is not touched by it.
        load_content(&content, &game(GAME)).unwrap();
    }

    /// A pack with one mistake in each of its folders is refused for the first in the order the content is put
    /// together in, each said with what was being loaded; without its mistakes it loads.
    #[test]
    fn what_a_pack_says_wrong_is_refused_in_the_order_it_is_read() {
        const NOT_RON: &str = "(";
        // The file at fault, what it holds, and what is said of it.
        let wrong = [
            (
                "player/worn_slots/x.ron",
                NOT_RON,
                "loading the packs' slots to wear in",
            ),
            ("rules/harms/x.ron", NOT_RON, "loading the packs' harms"),
            ("rules/dangers/x.ron", NOT_RON, "loading the packs' dangers"),
            (
                "rules/statuses/x.ron",
                NOT_RON,
                "loading the packs' statuses",
            ),
            (
                "world/structures/x.ron",
                NOT_RON,
                "loading the packs' structures",
            ),
            ("world/realms/x.ron", NOT_RON, "loading the packs' realms"),
            ("player/emotes/x.ron", NOT_RON, "loading the packs' emotes"),
            (
                "tags/items/x.ron",
                NOT_RON,
                "loading the packs' tags of items",
            ),
            ("creatures/x.ron", NOT_RON, "loading the packs' creatures"),
            (
                "items/pouch.ron",
                r#"(holds: (slots: 2, per_slot: 9, accepts: ["odd:gone"]))"#,
                "loading what goes into the packs' items that hold stacks",
            ),
            (
                "blocks/eye.ron",
                r#"(color: (1, 1, 1), properties: { "on": bool }, components: [
                    senses(counts: stacks, only: ["odd:gone"], box: (0, 1, 0, 0, 1, 0), shows: "on")])"#,
                "loading what the packs' blocks count",
            ),
            (
                "blocks/vat.ron",
                r#"(color: (1, 1, 1), components: [
                    push(reaction: stays), reservoir(holds: 1, accepts: ["odd:gone"])])"#,
                "loading the fluids that the packs' blocks keep",
            ),
            (
                "crafting/recipes/x.ron",
                NOT_RON,
                "loading the packs' recipes",
            ),
            (
                "screens/oven.ron",
                r#"(slots: [(name: "in", count: 1, from: Block, accepts: Items(["odd:gone"]))])"#,
                "loading what the slots of the containers accept",
            ),
            (
                "crafting/loot/x.ron",
                NOT_RON,
                "loading what the packs' blocks give",
            ),
            ("scripts/X.luau", "", "loading the packs' scripts"),
            (
                "crafting/loot/y.ron",
                r#"(entries: [(item: "odd:lamp", when: (biomes: ["odd:nowhere"]))])"#,
                "loading the content packs",
            ),
        ];
        let folder = crate::test_support::TempDir::new("content", "odd");
        let content = crate::test_support::copied_content(&folder.0);
        let on_game = format!(r#"{ON_ENGINE}, (id: "{GAME}", version: "*")"#);
        write_pack(&content, "odd", &on_game, &[LAMP]);
        for (file, text, _) in wrong {
            let path = content.join("odd").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let load = || load_content(&content, &choice(GAME, &["odd"]));
        for (file, _, said) in wrong {
            let error = format!("{:#}", load().unwrap_err());
            assert!(error.starts_with(&format!("{said}: ")), "{file}: {error}");
            std::fs::remove_file(content.join("odd").join(file)).unwrap();
        }
        // A folder where it was before packs were grouped by role is told, not passed over.
        let old = content.join("odd/recipes");
        std::fs::create_dir_all(&old).unwrap();
        let error = format!("{:#}", load().unwrap_err());
        assert!(error.contains("`crafting/recipes`"), "{error}");
        std::fs::remove_dir(old).unwrap();
        load().unwrap();
    }

    /// ADR 0072, from the disk to the world's database and back: a world made with an add-on pack
    /// is opened again with it, whatever the settings leave unsaid; the pack's folder gone, the
    /// world still opens and its blocks are the missing content ADR 0037 asks about; the pack
    /// back, nothing is missing.
    #[test]
    fn a_world_whose_pack_is_gone_goes_through_the_missing_content() {
        let folder = crate::test_support::TempDir::new("content", "pack_gone");
        let content = crate::test_support::copied_content(&folder.0);
        write_pack(&content, "lamps", ON_ENGINE, &[LAMP]);
        let mut config = crate::test_support::worlds_config(&folder.0.join("worlds"));
        config.packs = Sourced::new(
            BTreeSet::from(["lamps".to_owned()]),
            ConfigOrigin::file("server.ron"),
        );
        let (registry, pack) = load_content(&content, &packs_to_load(&config).unwrap()).unwrap();
        let opened = crate::world::open_world(&config.world_to_open(), &registry, &pack).unwrap();
        let dir = opened.dir.clone();
        let store =
            crate::opening::open_world_database(&config.world_store_settings(), opened, &registry)
                .unwrap();
        drop(store.world);
        store.closer.close().unwrap();

        // The settings say nothing any more: the world's own packs.
        config.packs = Sourced::new(BTreeSet::new(), ConfigOrigin::Default);
        let status = |config: &ServerConfig| {
            let (registry, pack) = load_content(&content, &packs_to_load(config).unwrap()).unwrap();
            drop(
                crate::world::open_existing_world(&config.world_to_open(), &registry, &pack)
                    .unwrap(),
            );
            crate::opening::content_status(&dir, &registry).unwrap()
        };
        assert_eq!(status(&config), crate::opening::ContentStatus::Complete);
        std::fs::rename(content.join("lamps"), folder.0.join("lamps")).unwrap();
        let crate::opening::ContentStatus::Missing { missing, .. } = status(&config) else {
            panic!("the pack's block is not missing");
        };
        assert_eq!(missing.block_names(), ["lamps:lamp"]);
        std::fs::rename(folder.0.join("lamps"), content.join("lamps")).unwrap();
        assert_eq!(status(&config), crate::opening::ContentStatus::Complete);
    }

    /// Review of ADR 0072, from the disk to the world's database: a world that names its game and
    /// its pack by the ids they had before they were renamed opens with them, nothing missing,
    /// whether the settings say nothing or name them by today's ids.
    #[test]
    fn a_world_finds_its_packs_after_they_are_renamed() {
        let folder = crate::test_support::TempDir::new("content", "pack_renamed");
        let content = crate::test_support::copied_content(&folder.0);
        write_pack(&content, "lamps", ON_ENGINE, &[LAMP]);
        let from_file = || ConfigOrigin::file("server.ron");
        let mut config = crate::test_support::worlds_config(&folder.0.join("worlds"));
        config.content_dir = Sourced::new(content.clone(), ConfigOrigin::Default);
        config.packs = Sourced::new(BTreeSet::from(["lamps".to_owned()]), from_file());
        let (registry, pack) = load_content(&content, &packs_to_load(&config).unwrap()).unwrap();
        let opened = crate::world::open_world(&config.world_to_open(), &registry, &pack).unwrap();
        let dir = opened.dir.clone();
        let store =
            crate::opening::open_world_database(&config.world_store_settings(), opened, &registry)
                .unwrap();
        drop(store.world);
        store.closer.close().unwrap();

        // The pack renamed; the game, as if the world had been made under its former id.
        std::fs::remove_dir_all(content.join("lamps")).unwrap();
        write_pack(&content, "lights", ON_ENGINE, &[LAMP]);
        for (id, former) in [("lights", "lamps"), (GAME, "homestead")] {
            let path = content.join(id).join("pack.ron");
            let text = std::fs::read_to_string(&path).unwrap();
            let line = format!(r#"id: "{id}","#);
            assert!(text.contains(&line), "{text}");
            let renamed = format!(r#"{line} former_ids: ["{former}"],"#);
            std::fs::write(&path, text.replacen(&line, &renamed, 1)).unwrap();
        }
        let world_file = dir.join(crate::world::WORLD_FILE);
        let text = std::fs::read_to_string(&world_file).unwrap();
        let line = format!(r#"game_pack: "{GAME}""#);
        assert!(text.contains(&line), "{text}");
        std::fs::write(
            &world_file,
            text.replace(&line, r#"game_pack: "homestead""#),
        )
        .unwrap();

        let unset = Sourced::new(BTreeSet::new(), ConfigOrigin::Default);
        let today = Sourced::new(BTreeSet::from(["lights".to_owned()]), from_file());
        for (game, packs) in [("", unset.clone()), (GAME, unset), (GAME, today)] {
            config.game_pack = Sourced::new(game.to_owned(), from_file());
            config.packs = packs;
            let choice = packs_to_load(&config).unwrap();
            let (registry, pack) = load_content(&content, &choice).unwrap();
            let world =
                crate::world::open_existing_world(&config.world_to_open(), &registry, &pack)
                    .unwrap();
            assert_eq!(world.meta.game_pack, GAME);
            assert_eq!(world.meta.packs, BTreeSet::from(["lights".to_owned()]));
            drop(world);
            let status = crate::opening::content_status(&dir, &registry).unwrap();
            assert_eq!(status, crate::opening::ContentStatus::Complete);
        }
    }
}
