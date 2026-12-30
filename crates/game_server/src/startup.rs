//! Startup steps shared by the dedicated binary (`main.rs`) and the integrated server of the
//! `game` binary (ADR 0018): content loading, the spawn area's generation, the app's plugins, the opened
//! world put in the app ([`insert_world`]), and the started netcode server entity. The world folder (`world.ron`, `world.lock`) and its
//! database (`world.sqlite`) are opened in between, by [`open_world`](crate::world::open_world)
//! then [`open_world_database`](crate::world::open_world_database). Logging is the caller's: the
//! dedicated binary adds `LogPlugin`, the integrated server relies on the client's.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Context as _;
use bevy::app::ScheduleRunnerPlugin;
// Not the prelude glob: its `Context` extension trait clashes with `anyhow::Context`.
use bevy::log::{debug, error, info, warn};
use bevy::prelude::{App, Bundle, Entity, MinimalPlugins, PluginGroup as _};

use game_content::{
    blocks::{FormerIds, PackChoice},
    creatures::{CreatureSource, PackCreatures},
    emotes::{EmoteSource, PackEmotes},
    loot::PackLoot,
    missing::ConsentToken,
    modes::{ModeRules, modes_of},
    pack::{OnDeath, PackManifest},
    recipes::RecipeTable,
    scripts::{PackScript, ScriptSource},
    skins::WardrobePack,
};
use game_voxel::BlockRegistry;
use game_worldgen::WorldGenerator;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};

use crate::cheats::CheatMark;
use crate::commands::ServerRights;
use crate::creatures::{Kinds, Spawns, what_hurts};
use crate::emotes::EmoteRules;
use crate::loot::LootRules;
use crate::mechanisms::ContentRules;
use crate::roles::{DefaultRoleFlight, FLY, Roles, builtin_roles};
use crate::scripts::{insert_scripts, watch_scripts};
use crate::session::WorldMode;
use crate::world::{BlockData, BlockFluids, BlockWork};
use crate::world::{
    LoadedWorld, PackWorldgen, SpawnAreaError, WorldPacks, WorldRules, log_database,
};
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
        .insert_resource(config.strike_limits())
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
    if rules.on_death == OnDeath::Drop {
        world.init_resource::<crate::inventory::DropsOnDeath>();
    }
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
            let dir = content_dir.join(&pack.id).join("modes");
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
    let mut emote_files = Vec::with_capacity(wanted.len());
    let mut creature_files = Vec::with_capacity(wanted.len());
    let mut harm_files = Vec::with_capacity(wanted.len());
    let mut status_files = Vec::with_capacity(wanted.len());
    let mut worn_slot_files = Vec::with_capacity(wanted.len());
    let mut structure_files = Vec::with_capacity(wanted.len());
    let mut item_tag_files = Vec::with_capacity(wanted.len());
    let mut loot_files = Vec::with_capacity(wanted.len());
    let mut recipe_files = Vec::with_capacity(wanted.len());
    let mut script_files = Vec::with_capacity(wanted.len());
    for (id, shown, text) in texts {
        if !wanted.contains(&id) {
            continue;
        }
        let dir = content_dir.join(&id);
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
        // And `screens/` (ADR 0071): what a screen exchanges, never how it looks.
        let screen_files = optional("screens")?;
        // And `skies/` (ADR 0080): the rules of the day, never its colours.
        let sky_files = optional("skies")?;
        // And `gauges/` (ADR 0086).
        let gauge_files = optional("gauges")?;
        // And `modes/` (ADR 0099).
        let mode_files = optional("modes")?;
        // And `hand.ron` (ADR 0101), one file.
        let hand = dir.join("hand.ron");
        let mut hand_files = Vec::new();
        if hand.is_file() {
            let text = std::fs::read_to_string(&hand)
                .with_context(|| format!("reading {}", hand.display()))?;
            hand_files.push(("hand.ron".to_owned(), text));
        }
        files.push((
            shown,
            text,
            block_files,
            tag_files,
            item_files,
            body_files,
            screen_files,
            sky_files,
            gauge_files,
            mode_files,
            hand_files,
        ));
        // Read here alone (ADR 0074, ADR 0050): the rest of the content does not know them.
        script_files.push((id.clone(), optional("scripts")?));
        harm_files.push((id.clone(), optional("harms")?));
        status_files.push((id.clone(), optional("statuses")?));
        worn_slot_files.push((id.clone(), optional("worn_slots")?));
        structure_files.push((id.clone(), optional("structures")?));
        item_tag_files.push((id.clone(), optional("item_tags")?));
        loot_files.push((id.clone(), optional("loot")?));
        let recipes = (optional("recipes")?, optional("recipe_kinds")?);
        recipe_files.push((id.clone(), recipes));
        let creatures = ["creatures", "creature_tags", "spawns"];
        let [creatures, tags, spawns] = creatures.map(optional);
        creature_files.push((id.clone(), [creatures?, tags?, spawns?]));
        emote_files.push((id, optional("emotes")?));
    }
    let sources: Vec<game_content::blocks::PackSource<'_, String>> = files
        .iter()
        .map(
            |(
                dir,
                manifest,
                block_files,
                tag_files,
                item_files,
                body_files,
                screen_files,
                sky_files,
                gauge_files,
                mode_files,
                hand_files,
            )| {
                game_content::blocks::PackSource {
                    dir,
                    manifest,
                    block_files,
                    tag_files,
                    item_files,
                    body_files,
                    screen_files,
                    sky_files,
                    gauge_files,
                    mode_files,
                    hand_files,
                }
            },
        )
        .collect();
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
                format!("\n  - {}: {}", file.display(), error.problems())
            })
            .collect();
        anyhow::bail!("loading the content packs:{list}");
    }
    let worn_slots = load_worn_slots(content_dir, &worn_slot_files, &loaded)?;
    game_content::worn::settle(&mut loaded, &worn_slots)
        .context("loading where the packs' items are worn")?;
    loaded.rules.harms = load_harms(content_dir, &harm_files, &loaded)?;
    loaded.rules.statuses = load_statuses(content_dir, &status_files, &loaded)?;
    loaded.rules.structures = load_structures(content_dir, &structure_files, &loaded)?;
    let emotes = load_emotes(content_dir, &emote_files, &loaded)?;
    let tags = load_item_tags(content_dir, &item_tag_files, &loaded)?;
    let creatures = load_creatures(content_dir, &creature_files, &loaded, &tags)?;
    let unknown = game_content::creatures::unknown_harms(&creatures, &loaded.rules.harms);
    if !unknown.is_empty() {
        return Err(game_content::LoadError::Invalid(unknown))
            .context("loading how the packs' creatures strike");
    }
    loaded.rules.holders = game_content::items::load_holders(&loaded, &tags)
        .context("loading what goes into the packs' items that hold stacks")?;
    loaded.rules.senses = game_content::blocks::load_sensed(&loaded, &tags)
        .context("loading what the packs' blocks count")?;
    loaded.rules.movers = game_content::blocks::load_moved(&loaded, &tags)
        .context("loading what the packs' blocks gather and throw")?;
    loaded.rules.reservoirs = game_content::blocks::load_reservoirs(&loaded)
        .context("loading the fluids that the packs' blocks keep")?;
    let recipes = load_recipes(content_dir, &recipe_files, &loaded, &tags)?;
    loaded.rules.slots = game_content::slot_rules::load_slot_rules(&loaded, &tags, &recipes)
        .context("loading what the slots of the containers accept")?;
    let loot = load_loot(content_dir, &loot_files, &loaded, tags)?;
    let unknown = game_content::creatures::unknown_tables(&creatures, &loot);
    if !unknown.is_empty() {
        return Err(game_content::LoadError::Invalid(unknown))
            .context("loading what the packs' creatures give");
    }
    let scripts = load_scripts(content_dir, &script_files, &loaded)?;
    let path = content_dir.join(&game).join("worldgen.ron");
    let text = read(&path)?;
    let settings = game_content::worldgen::load_worldgen(&text, &loaded.registry)
        .with_context(|| format!("loading {}", path.display()))?;
    // Each loaded pack's `worldgen/` fragments, in load order, merged into
    // the game pack's settings (validated whole) for a new world.
    let mut fragments = Vec::new();
    for manifest in &loaded.manifests {
        let folder = content_dir.join(&manifest.id).join("worldgen");
        if !folder.is_dir() {
            continue;
        }
        for (name, text) in read_block_files(&folder)? {
            let file = game_content::worldgen::fragment_file(&manifest.id, &name)
                .map_err(anyhow::Error::msg)?;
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
    // A biome that a sky, a list of what is given or where creatures come from names is one of the game's own land, or of what the packs
    // make of it. Where they do not merge, only a new world is refused, and for that.
    let lands: Vec<_> = merged.iter().chain([&settings]).collect();
    if merged.is_ok() {
        let mut errors = game_content::skies::unknown_biomes(&loaded.skies, &lands);
        errors.extend(game_content::loot::unknown_biomes(&loot, &lands));
        errors.extend(game_content::creatures::unknown_biomes(&creatures, &lands));
        if !errors.is_empty() {
            return Err(game_content::LoadError::Invalid(errors))
                .context("loading the content packs");
        }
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
        modes: loaded.modes,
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
        items: loaded.items,
        bodies: loaded.bodies,
        emotes,
        creatures,
        loot,
        recipes,
        scripts,
        screens: PackScreens {
            defs: loaded.screens,
            inventory: inventory_screen,
        },
        skies: loaded.skies,
        gauges: loaded.gauges,
        fragments,
        merged,
    };
    Ok((loaded.registry, worldgen))
}

/// The emotes of `loaded`, from each pack's `emotes/` files, by its id.
fn load_emotes(
    content_dir: &Path,
    files: &[(String, Vec<(String, String)>)],
    loaded: &game_content::blocks::LoadedPacks,
) -> anyhow::Result<PackEmotes> {
    let packs: Vec<_> = files
        .iter()
        .filter_map(|(id, files)| {
            let dir = content_dir.join(id).display().to_string();
            Some((dir, loaded.manifest(id)?, files))
        })
        .collect();
    let sources: Vec<_> = packs
        .iter()
        .map(|(dir, manifest, files)| EmoteSource {
            dir,
            manifest,
            files,
        })
        .collect();
    game_content::emotes::load_emotes(&sources).context("loading the packs' emotes")
}

/// The creatures of `loaded`, from each pack's `creatures/`, `creature_tags/` and `spawns/` files, by its id
/// (ADR 0096).
fn load_creatures(
    content_dir: &Path,
    files: &[(String, [Vec<(String, String)>; 3])],
    loaded: &game_content::blocks::LoadedPacks,
    tags: &game_content::items::ItemTags,
) -> anyhow::Result<PackCreatures> {
    let packs: Vec<_> = files
        .iter()
        .filter_map(|(id, files)| {
            let dir = content_dir.join(id).display().to_string();
            Some((dir, loaded.manifest(id)?, files))
        })
        .collect();
    let sources: Vec<_> = packs
        .iter()
        .map(|(dir, manifest, [files, groups, spawns])| CreatureSource {
            dir,
            manifest,
            files,
            tags: groups,
            spawns,
        })
        .collect();
    game_content::creatures::load_creatures(&sources, loaded, tags)
        .context("loading the packs' creatures")
}

/// The kinds of harm of `loaded`, from each pack's `harms/` files, by its id (ADR 0086).
fn load_harms(
    content_dir: &Path,
    files: &[(String, Vec<(String, String)>)],
    loaded: &game_content::blocks::LoadedPacks,
) -> anyhow::Result<game_content::harms::PackHarms> {
    let packs: Vec<_> = files
        .iter()
        .filter_map(|(id, files)| {
            let dir = content_dir.join(id).display().to_string();
            Some((dir, loaded.manifest(id)?, files))
        })
        .collect();
    let sources: Vec<_> = packs
        .iter()
        .map(|(dir, manifest, files)| game_content::harms::HarmSource {
            dir,
            manifest,
            files,
        })
        .collect();
    game_content::harms::load_harms(&sources, loaded).context("loading the packs' harms")
}

/// The structures of `loaded` that players build, from each pack's `structures/` files, by its id (ADR
/// 0094).
fn load_structures(
    content_dir: &Path,
    files: &[(String, Vec<(String, String)>)],
    loaded: &game_content::blocks::LoadedPacks,
) -> anyhow::Result<game_content::structures::PackStructures> {
    let packs: Vec<_> = files
        .iter()
        .filter_map(|(id, files)| {
            let dir = content_dir.join(id).display().to_string();
            Some((dir, loaded.manifest(id)?, files))
        })
        .collect();
    let sources: Vec<_> = packs
        .iter()
        .map(
            |(dir, manifest, files)| game_content::structures::StructureSource {
                dir,
                manifest,
                files,
            },
        )
        .collect();
    game_content::structures::load_structures(&sources, loaded)
        .context("loading the packs' structures")
}

/// The statuses of `loaded`, whose harms are read, from each pack's `statuses/` files, by its id
/// (ADR 0086).
fn load_statuses(
    content_dir: &Path,
    files: &[(String, Vec<(String, String)>)],
    loaded: &game_content::blocks::LoadedPacks,
) -> anyhow::Result<game_content::statuses::PackStatuses> {
    let packs: Vec<_> = files
        .iter()
        .filter_map(|(id, files)| {
            let dir = content_dir.join(id).display().to_string();
            Some((dir, loaded.manifest(id)?, files))
        })
        .collect();
    let sources: Vec<_> = packs
        .iter()
        .map(
            |(dir, manifest, files)| game_content::statuses::StatusSource {
                dir,
                manifest,
                files,
            },
        )
        .collect();
    game_content::statuses::load_statuses(&sources, loaded, &loaded.rules.harms)
        .context("loading the packs' statuses")
}

/// The slots where things are worn of `loaded`, from each pack's `worn_slots/` files, by its id.
fn load_worn_slots(
    content_dir: &Path,
    files: &[(String, Vec<(String, String)>)],
    loaded: &game_content::blocks::LoadedPacks,
) -> anyhow::Result<game_content::worn::WornSlots> {
    let packs = of_packs(content_dir, files, loaded);
    let sources: Vec<_> = (packs.iter())
        .map(
            |(dir, manifest, files)| game_content::worn::WornSlotSource {
                dir,
                manifest,
                files,
            },
        )
        .collect();
    game_content::worn::load_worn_slots(&sources).context("loading the packs' slots to wear in")
}

/// The packs of `files`, those of each by its id, with their folders as messages show them.
fn of_packs<'a, T>(
    content_dir: &Path,
    files: &'a [(String, T)],
    loaded: &'a game_content::blocks::LoadedPacks,
) -> Vec<(String, &'a PackManifest, &'a T)> {
    let found = files.iter().filter_map(|(id, files)| {
        let dir = content_dir.join(id).display().to_string();
        Some((dir, loaded.manifest(id)?, files))
    });
    found.collect()
}

/// The tags of items of `loaded`, from each pack's `item_tags/` files, by its id (ADR 0092).
fn load_item_tags(
    content_dir: &Path,
    files: &[(String, Vec<(String, String)>)],
    loaded: &game_content::blocks::LoadedPacks,
) -> anyhow::Result<game_content::items::ItemTags> {
    let packs = of_packs(content_dir, files, loaded);
    let sources: Vec<_> = packs
        .iter()
        .map(
            |(dir, manifest, files)| game_content::items::ItemTagSource {
                dir,
                manifest,
                files,
            },
        )
        .collect();
    game_content::items::load_item_tags(&sources, loaded)
        .context("loading the packs' tags of items")
}

/// The recipes of `loaded`, from each pack's `recipes/` and `recipe_kinds/` files, by its id (ADR 0092).
fn load_recipes(
    content_dir: &Path,
    files: &[(String, (Vec<(String, String)>, Vec<(String, String)>))],
    loaded: &game_content::blocks::LoadedPacks,
    tags: &game_content::items::ItemTags,
) -> anyhow::Result<RecipeTable> {
    let packs = of_packs(content_dir, files, loaded);
    let sources: Vec<_> = packs
        .iter()
        .map(
            |(dir, manifest, (recipes, kinds))| game_content::recipes::RecipeSource {
                dir,
                manifest,
                recipes,
                kinds,
            },
        )
        .collect();
    let recipes = game_content::recipes::load_recipes(&sources, loaded, tags)
        .context("loading the packs' recipes")?;
    let nowhere = recipes.made_nowhere(&loaded.screens);
    if !nowhere.is_empty() {
        warn!(recipes = ?nowhere, "no screen has a grid, nor a block that works, that makes these recipes");
    }
    Ok(recipes)
}

/// What the blocks of `loaded` give when they go, with the tables of each pack's `loot/` files, by its id
/// (ADR 0092).
fn load_loot(
    content_dir: &Path,
    files: &[(String, Vec<(String, String)>)],
    loaded: &game_content::blocks::LoadedPacks,
    tags: game_content::items::ItemTags,
) -> anyhow::Result<PackLoot> {
    let packs = of_packs(content_dir, files, loaded);
    let sources: Vec<_> = packs
        .iter()
        .map(|(dir, manifest, files)| game_content::loot::LootSource {
            dir,
            manifest,
            files,
        })
        .collect();
    game_content::loot::load_loot(&sources, loaded, tags)
        .context("loading what the packs' blocks give")
}

/// The scripts of `loaded`, from each pack's `scripts/` files, by its id, in load order.
fn load_scripts(
    content_dir: &Path,
    files: &[(String, Vec<(String, String)>)],
    loaded: &game_content::blocks::LoadedPacks,
) -> anyhow::Result<Vec<PackScript>> {
    let packs: Vec<_> = loaded
        .manifests
        .iter()
        .filter_map(|manifest| {
            let (id, files) = files.iter().find(|(id, _)| *id == manifest.id)?;
            let dir = content_dir.join(id).display().to_string();
            Some((dir, manifest, files))
        })
        .collect();
    let sources: Vec<_> = packs
        .iter()
        .map(|(dir, manifest, files)| ScriptSource {
            dir,
            manifest,
            files,
        })
        .collect();
    game_content::scripts::load_scripts(&sources).context("loading the packs' scripts")
}

/// The player character `game` names in its `pack.ron` (`player_character`, the blocky format
/// of ADR 0043), which players' looks are resolved against ([`crate::appearance`]), with the layers
/// that `packs`, those of the world, add to it (`wardrobes/`); `None` for a game without one (players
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
                own = Some((dir.join("characters").join(file), name.clone()));
            }
            characters.insert(name);
        }
        let folder = dir.join("wardrobes");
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

/// The `(file name, contents)` pairs of a pack's `blocks/` folder, for
/// [`game_content::blocks::load_packs`], which validates the names: every entry except dotfiles
/// (editor swap files), a subfolder as `name/` so that it is reported, **sorted by name**
/// (`read_dir` order is unspecified).
// The listing rule is `game_content::listing::folder_listing` (no I/O there); only the reading is
// here, as in `game_client::content`/`game_server::startup` and the `worldmap` example.
pub(crate) fn read_block_files(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    game_content::listing::folder_listing(folder_entries(dir)?)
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
/// `game_content::listing::folder_listing`'s).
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

/// The tokens a person gave for what a world does not do unasked as it starts.
#[derive(Clone, Copy, Default, Debug)]
pub struct StartConsents<'a> {
    /// To generating again its unreadable chunks around the spawn point (`world/spawn_repair.rs`).
    pub regenerate: Option<&'a ConsentToken>,
    /// To going on with the land of this build's generator (`world/new_land.rs`).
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
/// generated again (`world/spawn_repair.rs`). So does a land another version of the generator made,
/// unless `new_land` is its token (`world/new_land.rs`).
pub fn generate_world(
    config: &ServerConfig,
    world: &mut LoadedWorld,
    consents: StartConsents<'_>,
) -> anyhow::Result<ServerWorld> {
    let StartConsents {
        regenerate,
        new_land,
    } = consents;
    crate::world::accept_new_land(world, new_land)?;
    let (seed, radius) = (world.meta.seed, config.spawn_pregen_radius.value);
    let started = Instant::now();
    let (mut generator, mut tiles) = generators(config, world)?;
    let saved = crate::world::SavedBlocks::of(Arc::new(world.registry.clone()))
        .judging_generated(content_changed(&world.report))
        .distrusting_fluid(fluid_may_flow(&world.report))
        .with_rules(world.content_rules.clone());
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
    let mut spawn = opened
        .context("loading or generating the spawn area")?
        .with_biome_numbers(biome_numbers(world));
    spawn.generator = spawn
        .generator
        .with_tiles(crate::far::TileGenerator::new(Arc::new(tiles)));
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
    Ok(spawn)
}

/// The number on the wire of each biome of the world's land (ADR 0019), by its index in the
/// settings the world keeps, which may not have those the packs name today.
fn biome_numbers(world: &LoadedWorld) -> Vec<u8> {
    let sky = world.skies.world().map(|(_, rules)| rules);
    let biomes = world.worldgen.biomes.iter();
    biomes
        .map(|biome| sky.map_or(0, |sky| sky.biome_number(&biome.name)))
        .collect()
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

/// Whether the fluid the generator lays may have something to do (ADR 0047, amendment of
/// 2026-12-25): it was laid by other rules, or two versions of the generator made the land, and
/// where they meet neither knew the other.
fn fluid_may_flow(report: &crate::world::DatabaseReport) -> bool {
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
    spawn: ServerWorld,
) -> anyhow::Result<()> {
    insert_world_rules(app, world.rules());
    let LoadedWorld {
        meta,
        worldgen,
        registry,
        database,
        clock,
        day,
        weather,
        players_harm,
        loads,
        player_loads,
        player_ids,
        item_ids,
        lying,
        owed,
        creatures_there,
        report,
        content_rules,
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
        // Said in the log (`log_world`).
        dir: _,
        created: _,
        // In the generator, which `spawn` has.
        fluids: _,
    } = world;
    let content_dir = &config.content_dir.value;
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
    insert_spawns(app, &creatures, &worldgen, meta.seed);
    insert_loot(app, &loot, &worldgen);
    insert_scripts(app, &scripts, &mod_data);
    watch_scripts(app, content_dir, &packs);
    app.insert_resource(database)
        .insert_resource(clock)
        .insert_resource(day)
        .insert_resource(weather)
        .insert_resource(players_harm)
        .insert_resource(loads)
        .insert_resource(player_loads)
        .insert_resource(player_ids)
        .insert_resource(item_ids)
        .insert_resource(lying)
        .insert_resource(owed)
        .insert_resource(creatures_there);
    // Last: its chunks owe something by the rules, and bring what lies and lives in them.
    spawn.insert_into(app);
    Ok(())
}

/// The creatures of the world's packs (ADR 0096), which only the server knows the deeds of. Call it after
/// [`insert_world_registry`](crate::insert_world_registry), whose bodies they move with, and after
/// [`insert_content_rules`]: they go round the blocks that harm.
pub fn insert_creatures(app: &mut App, creatures: &PackCreatures) {
    let bodies = app.world().get_resource::<game_sim::Bodies>();
    let blocks = app.world().get_resource::<game_sim::Blocks>();
    let rules = app.world().get_resource::<crate::gauges::BodyRules>();
    let hurts = (blocks.zip(rules)).map_or_else(BTreeSet::new, |(blocks, rules)| {
        what_hurts(&blocks.0, (&rules.flow, &rules.touch))
    });
    let items = app.world().get_resource::<game_sim::Items>();
    let types = (blocks.map(|blocks| &blocks.0), items.map(|items| &items.0));
    let kinds = Kinds::new(creatures, bodies, types, &hurts);
    app.insert_resource(kinds);
}

/// Where the creatures of the packs come from (ADR 0096), in a world whose biomes are those of `worldgen` and
/// whose seed is `seed`. Call it after [`insert_creatures`].
fn insert_spawns(
    app: &mut App,
    creatures: &PackCreatures,
    worldgen: &game_content::worldgen::WorldgenSettings,
    seed: u64,
) {
    let world = app.world();
    let spawns = match (
        world.get_resource::<Kinds>(),
        world.get_resource::<game_sim::Blocks>(),
    ) {
        (Some(kinds), Some(blocks)) => Spawns::new(creatures, kinds, &blocks.0, worldgen, seed),
        _ => return,
    };
    app.insert_resource(spawns);
}

/// What the blocks give when they go (ADR 0092), in a world whose biomes are those of `worldgen`. Call it
/// after [`insert_world_registry`](crate::insert_world_registry).
pub fn insert_loot(
    app: &mut App,
    loot: &PackLoot,
    worldgen: &game_content::worldgen::WorldgenSettings,
) {
    let world = app.world_mut();
    let rules = match (
        world.get_resource::<game_sim::Blocks>(),
        world.get_resource::<game_sim::Items>(),
    ) {
        (Some(blocks), Some(items)) => LootRules::new(loot, blocks, items, worldgen),
        _ => return,
    };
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
    world.init_resource::<BlockData>();
    world.init_resource::<BlockWork>();
    world.init_resource::<BlockFluids>();
    let names = world.get_resource_or_init::<game_sim::GaugeNames>();
    let bodies =
        crate::gauges::BodyRules::new(Arc::clone(&rules.flow), Arc::clone(&rules.touch), &names)
            .with_statuses(&rules.statuses, &names)
            .with_consumed(&rules.consumed, &names)
            .with_held(&rules.held);
    world.insert_resource(bodies);
    world.insert_resource(crate::inventory::WornItems(Arc::clone(&rules.held)));
    world.insert_resource(crate::inventory::Holders(Arc::clone(&rules.holders)));
    let lying = crate::lying::LyingRules::new(Arc::clone(&rules.touch), &rules.lying);
    world.insert_resource(lying);
    let weapons = crate::striking::Weapons::new(&rules.striking, &rules.touch);
    world.insert_resource(weapons);
    let mut distrusts = false;
    if let Some(mut blocks) = world.get_resource_mut::<crate::world::WorldBlocks>() {
        blocks.0 = blocks.0.clone().with_rules(Arc::clone(&rules));
        distrusts = blocks.0.distrusts_fluid();
    }
    world
        .get_resource_or_init::<crate::mechanisms::BlockUpdates>()
        .follow(&rules, distrusts);
}

/// After [`insert_world_registry`](crate::insert_world_registry): when the world's content changed since
/// it was made, the chunks generated this run have their interiors judged too (ADR 0038: a pack
/// may have narrowed a rule the generator's blocks follow), and their fluid looked at when what it
/// rests on changed (ADR 0047).
pub fn follow_content_change(app: &mut App, report: &crate::world::DatabaseReport) {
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
        && world.modes.number(mode).is_none()
    {
        let instead = world.rules().mode.and_then(|mode| world.modes.get(mode));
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

    /// Looks are resolved with what the world's packs add to the game's character, and with nothing of
    /// a pack that is only installed; one that does not hold stops the start, naming its file.
    #[test]
    fn a_worlds_packs_dress_its_players() {
        let shipped = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")).join(GAME);
        let folder = crate::test_support::TempDir::new("content", "wardrobes");
        let content = &folder.0;
        let character = Path::new("characters").join("player.ron");
        std::fs::create_dir_all(content.join(GAME).join("characters")).unwrap();
        for file in [Path::new("pack.ron"), &character] {
            std::fs::copy(shipped.join(file), content.join(GAME).join(file)).unwrap();
        }
        write_pack(content, "mossholm", "", &[]);
        let wardrobe = |id: &str, category: &str| {
            let on_game = format!(r#"(id: "{GAME}", version: "*")"#);
            write_pack(content, id, &on_game, &[]);
            let dir = content.join(id).join("wardrobes");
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
        let worldgen = std::fs::read_to_string(shipped_game.join("worldgen.ron")).unwrap();
        std::fs::write(game_dir.join("worldgen.ron"), renamed(worldgen)).unwrap();

        let (registry, worldgen) = load_content(content, &PackChoice::default()).unwrap();
        assert_eq!(
            registry.id_of(game_voxel::AIR_NAME),
            Some(game_voxel::BlockId::AIR)
        );
        assert!(registry.id_of("stone_age:stone").is_some());
        assert!(registry.id_of("mossholm_survival:stone").is_none());
        assert_eq!(worldgen.path, game_dir.join("worldgen.ron"));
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
        drop(crate::world::open_world(&config, &registry, &pack).unwrap());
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
        assert!(worldgen.items.id_of("lamps:wick").is_none());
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
                "examples_worn",
                "lamps",
                "wires"
            ]
        );

        let (with, worldgen) = load_content(&content, &choice(GAME, &["lamps"])).unwrap();
        assert!(with.id_of("lamps:lamp").is_some());
        assert!(with.id_of("wires:wire").is_some());
        // Its items too: its own, and the one that places its block.
        assert!(worldgen.items.id_of("lamps:wick").is_some());
        assert!(worldgen.items.id_of("lamps:lamp").is_some());
        assert_eq!(
            left(&worldgen),
            ["examples", "examples_bank", "examples_worn"]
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
                "worn_slots/x.ron",
                NOT_RON,
                "loading the packs' slots to wear in",
            ),
            ("harms/x.ron", NOT_RON, "loading the packs' harms"),
            ("statuses/x.ron", NOT_RON, "loading the packs' statuses"),
            ("structures/x.ron", NOT_RON, "loading the packs' structures"),
            ("emotes/x.ron", NOT_RON, "loading the packs' emotes"),
            (
                "item_tags/x.ron",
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
                r#"(color: (1, 1, 1), components: [reservoir(holds: 1, accepts: ["odd:gone"])])"#,
                "loading the fluids that the packs' blocks keep",
            ),
            ("recipes/x.ron", NOT_RON, "loading the packs' recipes"),
            (
                "screens/oven.ron",
                r#"(slots: [(name: "in", count: 1, from: Block, accepts: Items(["odd:gone"]))])"#,
                "loading what the slots of the containers accept",
            ),
            ("loot/x.ron", NOT_RON, "loading what the packs' blocks give"),
            ("scripts/X.luau", "", "loading the packs' scripts"),
            (
                "loot/y.ron",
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
        let opened = crate::world::open_world(&config, &registry, &pack).unwrap();
        let dir = opened.dir.clone();
        let store = crate::world::open_world_database(&config, opened, &registry).unwrap();
        drop(store.world);
        store.closer.close().unwrap();

        // The settings say nothing any more: the world's own packs.
        config.packs = Sourced::new(BTreeSet::new(), ConfigOrigin::Default);
        let status = |config: &ServerConfig| {
            let (registry, pack) = load_content(&content, &packs_to_load(config).unwrap()).unwrap();
            drop(crate::world::open_existing_world(config, &registry, &pack).unwrap());
            crate::world::content_status(&dir, &registry).unwrap()
        };
        assert_eq!(status(&config), crate::world::ContentStatus::Complete);
        std::fs::rename(content.join("lamps"), folder.0.join("lamps")).unwrap();
        let crate::world::ContentStatus::Missing { missing, .. } = status(&config) else {
            panic!("the pack's block is not missing");
        };
        assert_eq!(missing.block_names(), ["lamps:lamp"]);
        std::fs::rename(folder.0.join("lamps"), content.join("lamps")).unwrap();
        assert_eq!(status(&config), crate::world::ContentStatus::Complete);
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
        let opened = crate::world::open_world(&config, &registry, &pack).unwrap();
        let dir = opened.dir.clone();
        let store = crate::world::open_world_database(&config, opened, &registry).unwrap();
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
            let world = crate::world::open_existing_world(&config, &registry, &pack).unwrap();
            assert_eq!(world.meta.game_pack, GAME);
            assert_eq!(world.meta.packs, BTreeSet::from(["lights".to_owned()]));
            drop(world);
            let status = crate::world::content_status(&dir, &registry).unwrap();
            assert_eq!(status, crate::world::ContentStatus::Complete);
        }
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
