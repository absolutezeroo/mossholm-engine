//! The world folder (ADR 0020, `reports/Persistence.md` step S4a-1):
//! `<worlds_dir>/<world_name>/` holds
//!
//! - `world.ron` ([`WorldMeta`]): written **once**, when the world is created (temporary file,
//!   then rename), never rewritten on open. It records the seed, a verbatim snapshot of the
//!   content pack's `worldgen.ron` and its hash, and the generator algorithm version. Every
//!   later start generates from the snapshot, not from the pack, and refuses to start when the
//!   configuration asks for something else ([`Mismatch`]): never a silent new world.
//! - `world.lock`: an exclusive OS lock ([`File::try_lock`], stable since Rust 1.89) held for
//!   as long as the world is open ([`WorldLock`], kept by the `opening::WorldCloser` until the
//!   world's database is closed, after the app), so two processes (a dedicated server and a
//!   single player game) never open the same world. The OS releases it when the process dies:
//!   no stale lock after a crash. The file stays empty.
//!
//! The world's database sits next to them (`world.sqlite`, `super::database`), with
//! the mark that it was made (`world.started`, `super::started`).
//! Start-up only: blocking file I/O, never in the tick (INV-09).

mod meta;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fmt::Display;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use bevy::log::{info, warn};
use game_content::config::{ConfigError, ConfigErrors, ConfigOrigin, Sourced};
use game_content::pack::OnDeath;
use game_content::renamed::NameKind;
use game_content::{
    blocks::{FormerIds, PackChoice, ServerRules},
    worldgen::{WorldBiomes, WorldgenSettings},
};
use game_persistence::{failpoints, retry_refused};
use game_voxel::BlockRegistry;
use game_worldgen::WorldGenerator;

use crate::PackScreens;

use meta::ReadError;
pub(crate) use meta::utc_now;
pub use meta::{Mismatch, WorldMeta};
#[cfg(test)]
pub(crate) use meta::{WORLD_FORMAT_VERSION, snapshot_hash};

/// The world's settings, written once at creation.
pub const WORLD_FILE: &str = "world.ron";
/// The file locked for as long as a server has the world open.
pub const LOCK_FILE: &str = "world.lock";
/// `world.ron` is written here first, then renamed: a crash mid-write leaves this file,
/// never a partial `world.ron`. A leftover one is overwritten by the next creation.
pub(crate) const TEMP_FILE: &str = "world.ron.tmp";
/// Kill points (`game_persistence::failpoints`): a new world's settings whole in [`TEMP_FILE`],
/// then under their final name.
pub(super) const SETTINGS_WRITTEN: &str = "world.settings_written";
pub(super) const SETTINGS_RENAMED: &str = "world.settings_renamed";
/// Default `worlds_dir`, relative to the working directory (the dedicated server's).
pub const DEFAULT_WORLDS_DIR: &str = "worlds";
/// Default `world_name`.
pub const DEFAULT_WORLD_NAME: &str = "default";
/// Longest world name, in bytes (ASCII only).
pub const MAX_WORLD_NAME_LEN: usize = 32;
/// Windows device names: a folder named like one cannot be created there, whatever follows.
const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
    "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// A world name is a folder name on every OS: 1 to [`MAX_WORLD_NAME_LEN`] of `a-z`, `0-9`, `_`
/// and `-`, starting with a letter or a digit, not a Windows device name. Lower case only, so
/// two names never collide on a case-insensitive file system. The error says what is wrong.
pub fn validate_world_name(name: &str) -> Result<(), String> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-';
    if name.is_empty() || name.len() > MAX_WORLD_NAME_LEN {
        Err(format!(
            "`{name}`: a world name has 1 to {MAX_WORLD_NAME_LEN} characters"
        ))
    } else if !name.chars().all(allowed) {
        Err(format!(
            "`{name}`: a world name uses only a-z, 0-9, `_` and `-`"
        ))
    } else if !name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        Err(format!(
            "`{name}`: a world name starts with a letter or a digit"
        ))
    } else if RESERVED_NAMES.contains(&name) {
        Err(format!(
            "`{name}`: a Windows device name cannot be a world name"
        ))
    } else {
        Ok(())
    }
}

/// The packs loaded for a world (ADR 0072), for its `world.ron` and the log.
#[derive(Clone, Debug, Default)]
pub struct WorldPacks {
    /// The add-on packs asked for, by the ids they have today: a new world records them.
    pub add_ons: BTreeSet<String>,
    /// Those of them that are not installed: a new world is refused, a world made with them
    /// opens and its blocks of theirs are missing content (ADR 0037).
    pub absent: BTreeSet<String>,
    /// The ids the installed packs had before: a world made then names them so.
    pub former: FormerIds,
    /// What was loaded, `id version`, in load order (ADR 0011).
    pub loaded: Vec<String>,
    /// The ids of what was loaded, in that order: its clients are told.
    pub ids: Vec<String>,
    /// The content folder's other packs, each with why it was not loaded.
    pub left_out: Vec<(String, String)>,
}

/// What the loaded packs bring a world beside its land and the rules of its blocks. None of it goes by the ids
/// of blocks, so opening a world changes nothing of it: one value from [`crate::load_content`] to
/// [`crate::insert_world`], which alone takes it apart.
#[derive(Clone, Default, Debug)]
pub struct WorldContent {
    /// The item types (ADR 0023): they name blocks, so no id of the world's moves them.
    pub items: game_content::items::ItemRegistry,
    /// ADR 0055.
    pub bodies: game_content::bodies::PackBodies,
    /// ADR 0074.
    pub emotes: game_content::emotes::PackEmotes,
    /// ADR 0096.
    pub creatures: game_content::creatures::PackCreatures,
    /// What the blocks give when they go (ADR 0092).
    pub loot: game_content::loot::PackLoot,
    /// ADR 0092.
    pub recipes: game_content::recipes::RecipeTable,
    /// The lands beside the main one (ADR 0109).
    pub realms: game_content::realms::PackRealms,
    /// The first is the one a new world has (ADR 0099).
    pub modes: game_content::modes::ModeTable,
    /// What only the server runs (ADR 0050).
    pub scripts: Vec<game_content::scripts::PackScript>,
    /// ADR 0071.
    pub screens: PackScreens,
    /// ADR 0080.
    pub skies: game_content::skies::PackSkies,
    /// ADR 0086.
    pub gauges: game_content::gauges::PackGauges,
    /// The names that were others, which a world is rid of as it opens.
    pub renames: game_content::renamed::Renames,
}

/// The game pack's `worldgen.ron`, as read by `load_content`: what a new world snapshots, and
/// what an existing world's snapshot is compared with.
#[derive(Clone, Debug)]
pub struct PackWorldgen {
    /// The game pack it comes from (ADR 0039): a new world records it.
    pub pack: String,
    /// The packs loaded with it.
    pub packs: WorldPacks,
    /// What it proposes for the stacks of who dies in a new world (ADR 0091).
    pub on_death: OnDeath,
    /// Where it was read, for messages.
    pub path: PathBuf,
    /// The file as read: a new world stores it verbatim.
    pub text: String,
    /// `text`, parsed and validated against the registry.
    pub settings: WorldgenSettings,
    /// What the loaded packs' blocks do on their own, by block type name, on its way to the world's
    /// ids (`opening::LoadedWorld::content_rules`).
    pub rules: ServerRules,
    /// The rest of what the loaded packs hold.
    pub content: WorldContent,
    /// The loaded packs' `world/worldgen/` fragments, in load order: a new world
    /// snapshots them with `text`; an existing world keeps its own.
    pub fragments: Vec<WorldgenFragmentText>,
    /// `settings` with `fragments` merged (`game_content::worldgen::merge_worldgen`): what a new world
    /// generates with; the merge's error when they do not merge (a new world is then refused,
    /// an existing one never reads them: review of F7b).
    pub merged: Result<WorldgenSettings, String>,
}

impl WorldContent {
    /// The biomes of `land`, the main one of a world, and of the lands of the realms, for what names them from outside.
    pub(crate) fn biomes(&self, land: &WorldgenSettings) -> WorldBiomes {
        let mut biomes = WorldBiomes::of(land);
        for land in self.realms.lands() {
            biomes.add(land);
        }
        biomes
    }
}

impl PackWorldgen {
    /// The biomes of a new world and of the lands of its realms.
    pub(crate) fn biomes(&self) -> WorldBiomes {
        (self.content).biomes(self.merged.as_ref().unwrap_or(&self.settings))
    }

    /// The name today of the mode that a `world.ron` names `mode`: the file is never written again.
    pub(super) fn mode_today(&self, mode: &str) -> String {
        let today = self.content.renames.today(NameKind::Mode, mode);
        // One that no pack has is told under the id its pack has today.
        self.packs.former.renamed(today)
    }

    /// The mode that a setting names `asked`, whole or by what follows its pack where one alone has it, by a name it had
    /// before too: who keeps the server need not write it again the day a pack gives the name up.
    fn mode_asked(&self, asked: &str) -> Option<u8> {
        let modes = &self.content.modes;
        modes.named(asked).or_else(|| {
            let is_asked = |former: &str| {
                let short = former.split_once(':').map(|(_, short)| short);
                former == asked || short == Some(asked)
            };
            let mut found = (self.content.renames.iter())
                .filter(|&(kind, former, _)| kind == NameKind::Mode && is_asked(former))
                .filter_map(|(.., today)| modes.named(today));
            let first = found.next()?;
            found.all(|other| other == first).then_some(first)
        })
    }

    /// `land`, that of a world, its biomes in the groups they are in today: one made before a pack put them
    /// there keeps its own file for good.
    fn biomes_today(&self, land: &WorldgenSettings) -> WorldgenSettings {
        land.with_tags_of(self.merged.as_ref().unwrap_or(&self.settings))
    }
}

/// One `world/worldgen/<name>.ron` fragment of a pack, as read: kept verbatim in
/// a world's `world.ron`, as the game pack's `worldgen.ron` is.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldgenFragmentText {
    /// Its pack, the namespace of what it adds.
    pub pack: String,
    /// The file inside the pack (`world/worldgen/features.ron`), for messages.
    pub file: String,
    pub text: String,
}

/// The exclusive lock on a world's `world.lock`, released when dropped (or when the process
/// dies). Held by the `opening::WorldCloser`, so it outlives the server app and its database.
#[derive(Debug)]
pub struct WorldLock {
    file: File,
    path: PathBuf,
}

impl WorldLock {
    /// The locked file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for WorldLock {
    /// Released on the file itself, not by closing it: a program started meanwhile holds a copy of
    /// the open file until its `exec`, and with it the lock.
    fn drop(&mut self) {
        if let Err(error) = self.file.unlock() {
            warn!(path = %self.path.display(), %error, "the world's lock could not be released");
        }
    }
}

/// An opened (or new) world: what generation needs, and its lock.
#[derive(Debug)]
pub struct OpenedWorld {
    /// `worlds_dir/world_name`.
    pub dir: PathBuf,
    /// Its `world.ron`, its packs by the ids they have today.
    pub meta: WorldMeta,
    /// The settings it generates with: its snapshot, parsed (equal to the pack's, checked).
    pub worldgen: WorldgenSettings,
    /// Those, for what names biomes from outside the land ([`crate::LoadedWorld::biomes_today`]).
    pub biomes_today: WorldgenSettings,
    /// `world.ron` was written by this start.
    pub created: bool,
    /// Moved into the `opening::WorldCloser` by `opening::open_world_database`, which holds
    /// the world until its database is closed.
    pub lock: WorldLock,
    /// What the content's blocks do on their own ([`PackWorldgen::rules`]).
    pub rules: ServerRules,
    /// The rest of what the content's packs hold ([`PackWorldgen::content`]).
    pub content: WorldContent,
    /// Their ids ([`WorldPacks::ids`]).
    pub packs: Vec<String>,
}

/// Why a world could not be opened or created.
#[derive(Debug, thiserror::Error)]
pub enum WorldFolderError {
    #[error("invalid world name {0}")]
    InvalidName(String),
    #[error(
        "cannot make a world with {}: not installed (a pack is a folder of the content folder, \
         named after its id)",
        quoted(.packs)
    )]
    PacksAbsent { packs: BTreeSet<String> },
    /// The packs' land makes no new world ([`Mismatch::PackFragments`] or
    /// [`Mismatch::PackWorldgen`]).
    #[error("{0}")]
    NoLand(Mismatch),
    /// The mode asked for a new world is none of its packs'.
    #[error("cannot make a world in mode `{mode}`: its packs have {}", listed(.modes))]
    NoSuchMode { mode: String, modes: Vec<String> },
    #[error("there is no world `{name}` in {} (deleted?)", .dir.display())]
    NoSuchWorld { name: String, dir: PathBuf },
    #[error("{action} {}: {source}", .path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    #[error(
        "world `{name}` is already open in another process ({} is locked): stop that server \
         or game first (one that was just closed may still be saving it for a few seconds), \
         or choose another world_name",
        .path.display()
    )]
    Locked { name: String, path: PathBuf },
    #[error("{0}")]
    Unreadable(ConfigError),
    #[error("cannot write the world settings: {0}")]
    Unwritable(ConfigErrors),
    #[error(
        "{} has no world.ron but holds `{entry}`: not a world folder, nothing was created in it",
        .dir.display()
    )]
    NotAWorld { dir: PathBuf, entry: String },
    #[error(
        "cannot open world `{name}` ({}): a world keeps the settings it was created with \
         (its world.ron), and these differ:{}\n{}",
        .dir.display(),
        bullet_list(.mismatches),
        refusal_advice(.mismatches)
    )]
    Refused {
        name: String,
        dir: PathBuf,
        mismatches: Vec<Mismatch>,
    },
}

/// What to do about a refusal: a world no build of these settings opens (another format, made
/// before the engine/game split) is not helped by setting anything back.
fn refusal_advice(mismatches: &[Mismatch]) -> &'static str {
    let only_its_file = mismatches.iter().all(|mismatch| {
        matches!(
            mismatch,
            Mismatch::FormatVersion { .. } | Mismatch::BeforeTheSplit { .. }
        )
    });
    if only_its_file {
        "This build cannot open it whatever the settings."
    } else {
        "To create a new world with these settings, set world_name (or VOXEL_WORLD) to a new \
         name; to open this world, set them back."
    }
}

fn quoted(names: &BTreeSet<String>) -> String {
    let names: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    names.join(", ")
}

fn listed(modes: &[String]) -> String {
    if modes.is_empty() {
        return "none".to_owned();
    }
    let modes: Vec<String> = modes.iter().map(|name| format!("`{name}`")).collect();
    modes.join(", ")
}

/// The settings a new world of `pack` generates with. Refused, for whoever makes one to ask before
/// anything is created: packs not all installed (it would record a pack nobody can read, and miss
/// its blocks and its land for good), fragments that do not merge, a land the generator refuses
/// (that world could never open).
pub(super) fn land_of_a_new_world(
    seed: u64,
    registry: &BlockRegistry,
    pack: &PackWorldgen,
) -> Result<WorldgenSettings, WorldFolderError> {
    if !pack.packs.absent.is_empty() {
        return Err(WorldFolderError::PacksAbsent {
            packs: pack.packs.absent.clone(),
        });
    }
    let worldgen = pack
        .merged
        .clone()
        .map_err(|message| WorldFolderError::NoLand(Mismatch::PackFragments { message }))?;
    WorldGenerator::with_fluids(seed, &worldgen, registry, &pack.rules.fluids).map_err(|e| {
        WorldFolderError::NoLand(Mismatch::PackWorldgen {
            message: e.to_string(),
        })
    })?;
    Ok(worldgen)
}

fn bullet_list<T: Display>(items: &[T]) -> String {
    items.iter().map(|item| format!("\n  - {item}")).collect()
}

/// What [`open_or_create`] needs: the world's place and what the configuration asks for.
pub(crate) struct WorldRequest<'a> {
    pub worlds_dir: &'a Path,
    pub name: &'a str,
    /// The name a new world shows in the menus (`world.ron`'s `name`); `None` = its folder
    /// name. An existing world keeps its own.
    pub display_name: Option<&'a str>,
    /// Open only: a folder without `world.ron` is [`WorldFolderError::NoSuchWorld`], and
    /// nothing is created (a world chosen in a list, perhaps deleted since).
    pub existing_only: bool,
    /// The configured seed with its origin: only a set one (not the default) must match an
    /// existing world's.
    pub seed: &'a Sourced<u64>,
    /// Whether a new world allows cheats (ADR 0031), with its origin: only a set one must
    /// match an existing world's.
    pub allow_cheats: &'a Sourced<bool>,
    /// What becomes of the stacks of who dies in a new world (ADR 0091), `None` being what the pack
    /// proposes; with its origin: only a set one must match an existing world's.
    pub on_death: &'a Sourced<Option<OnDeath>>,
    /// The mode the players of a new world start in (ADR 0099), by its name, as `on_death`.
    pub mode: &'a Sourced<Option<String>>,
    pub pack: &'a PackWorldgen,
    pub registry: &'a BlockRegistry,
    /// Creation date written in a new `world.ron`.
    pub now_utc: String,
}

/// The world the settings name, and what they ask of it, each with its origin
/// (`ServerConfig::world_to_open`).
#[derive(Clone, Debug)]
pub struct WorldToOpen {
    pub worlds_dir: PathBuf,
    pub name: String,
    pub seed: Sourced<u64>,
    pub allow_cheats: Sourced<bool>,
    pub on_death: Sourced<Option<OnDeath>>,
    pub mode: Sourced<Option<String>>,
}

impl WorldToOpen {
    fn request<'a>(
        &'a self,
        existing_only: bool,
        registry: &'a BlockRegistry,
        pack: &'a PackWorldgen,
    ) -> WorldRequest<'a> {
        WorldRequest {
            worlds_dir: &self.worlds_dir,
            name: &self.name,
            display_name: None,
            existing_only,
            seed: &self.seed,
            allow_cheats: &self.allow_cheats,
            on_death: &self.on_death,
            mode: &self.mode,
            pack,
            registry,
            now_utc: meta::utc_now(),
        }
    }
}

/// Opens the world the settings name (`worlds_dir/world_name`), or creates it with their
/// seed and the pack's world generator settings if it has no `world.ron` yet. The lock is
/// taken first. Call at start-up, before anything reads the seed.
pub fn open_world(
    world: &WorldToOpen,
    registry: &BlockRegistry,
    pack: &PackWorldgen,
) -> Result<OpenedWorld, WorldFolderError> {
    open_or_create(&world.request(false, registry, pack))
}

/// [`open_world`] for a world that must exist (one chosen in the game's world list): a missing one
/// is [`WorldFolderError::NoSuchWorld`], and nothing is created.
pub fn open_existing_world(
    world: &WorldToOpen,
    registry: &BlockRegistry,
    pack: &PackWorldgen,
) -> Result<OpenedWorld, WorldFolderError> {
    open_or_create(&world.request(true, registry, pack))
}

/// The name of the mode the players of the world to make start in: the one asked for, else the one its packs
/// propose, if they do.
fn mode_of_a_new_world(request: &WorldRequest<'_>) -> Result<Option<String>, WorldFolderError> {
    let modes = &request.pack.content.modes;
    let number = match &request.mode.value {
        Some(mode) => Some(request.pack.mode_asked(mode).ok_or_else(|| {
            let modes = modes.iter().map(|(name, _)| name.to_owned()).collect();
            WorldFolderError::NoSuchMode {
                mode: mode.clone(),
                modes,
            }
        })?),
        None => modes.first(),
    };
    Ok(number
        .and_then(|number| modes.get(number))
        .map(|(name, _)| name.to_owned()))
}

pub(crate) fn open_or_create(request: &WorldRequest<'_>) -> Result<OpenedWorld, WorldFolderError> {
    validate_world_name(request.name).map_err(WorldFolderError::InvalidName)?;
    let dir = request.worlds_dir.join(request.name);
    // Before anything is created: no folder, no lock file.
    let new_land = || land_of_a_new_world(request.seed.value, request.registry, request.pack);
    let mut land = None;
    if !dir.join(WORLD_FILE).is_file() {
        if request.existing_only {
            return Err(WorldFolderError::NoSuchWorld {
                name: request.name.to_owned(),
                dir,
            });
        }
        mode_of_a_new_world(request)?;
        land = Some(new_land()?);
    }
    fs::create_dir_all(&dir).map_err(io_error("creating the world folder", &dir))?;
    let lock = lock(&dir, request.name)?;
    let path = dir.join(WORLD_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => {
            let shown = path.display().to_string();
            let meta = match WorldMeta::read(&text, &shown) {
                Ok(meta) => meta,
                Err(ReadError::Format(found)) => {
                    return Err(refused(
                        request,
                        dir,
                        vec![Mismatch::FormatVersion { found }],
                    ));
                }
                Err(ReadError::BeforeTheSplit(version)) => {
                    return Err(refused(
                        request,
                        dir,
                        vec![Mismatch::BeforeTheSplit { version }],
                    ));
                }
                Err(ReadError::Invalid(e)) => return Err(WorldFolderError::Unreadable(e)),
            };
            let worldgen = meta
                .check(
                    request.seed,
                    request.allow_cheats,
                    request.on_death,
                    request.mode,
                    request.pack,
                    request.registry,
                )
                .map_err(|mismatches| refused(request, dir.clone(), mismatches))?;
            if meta.worldgen != request.pack.text {
                info!(
                    world = request.name,
                    world_version = worldgen.version,
                    pack_version = request.pack.settings.version,
                    "this world keeps the land it was made with: the pack's worldgen.ron changed \
                     since, and only new worlds get it"
                );
            }
            // As checked: the same packs, one renamed since by its id of today.
            let meta = WorldMeta {
                game_pack: request.pack.pack.clone(),
                packs: request.pack.packs.add_ons.clone(),
                mode: (meta.mode.as_deref()).map(|mode| request.pack.mode_today(mode)),
                // As the player calls it now.
                name: super::label::read(&dir).unwrap_or(meta.name),
                ..meta
            };
            Ok(OpenedWorld {
                dir,
                meta,
                biomes_today: request.pack.biomes_today(&worldgen),
                worldgen,
                created: false,
                lock,
                rules: request.pack.rules.clone(),
                content: request.pack.content.clone(),
                packs: request.pack.packs.ids.clone(),
            })
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            refuse_foreign_files(&dir)?;
            // Judged above, unless its `world.ron` went away since.
            let worldgen = match land {
                Some(land) => land,
                None => new_land()?,
            };
            let meta = WorldMeta::new(
                request.display_name.unwrap_or(request.name),
                request.seed.value,
                request.allow_cheats.value,
                &request.pack.pack,
                &request.pack.text,
                &request.pack.fragments,
                request.now_utc.clone(),
            )
            .playing_with(&request.pack.packs.add_ons)
            .on_death(request.on_death.value.unwrap_or(request.pack.on_death))
            .in_mode(mode_of_a_new_world(request)?)
            .spreading(&request.pack.rules.fluids);
            let text = meta.render().map_err(WorldFolderError::Unwritable)?;
            // What is written must open again: checked before it is written.
            let parsed =
                WorldMeta::parse(&text, WORLD_FILE).map_err(WorldFolderError::Unreadable)?;
            if parsed != meta {
                let mut errors = ConfigErrors::default();
                errors.push(ConfigError {
                    field: String::new(),
                    origin: ConfigOrigin::Default,
                    message: "the text written does not read back to the same settings".to_owned(),
                });
                return Err(WorldFolderError::Unwritable(errors));
            }
            write_atomic(&dir, &text)?;
            Ok(OpenedWorld {
                dir,
                meta,
                biomes_today: request.pack.biomes_today(&worldgen),
                worldgen,
                created: true,
                lock,
                rules: request.pack.rules.clone(),
                content: request.pack.content.clone(),
                packs: request.pack.packs.ids.clone(),
            })
        }
        Err(e) => Err(io_error("reading", &path)(e)),
    }
}

/// The game pack and the add-on packs of the world in `dir`, read from its `world.ron` without
/// locking it (ADR 0039, ADR 0072): what to load before the world is opened. `Ok(None)` when there
/// is no
/// `world.ron` (a world not created yet); a `world.ron` this build cannot read is the reason,
/// so a world made before the split says so before any content is chosen.
pub fn packs_of_world(dir: &Path) -> Result<Option<PackChoice>, String> {
    if !dir.join(WORLD_FILE).is_file() {
        return Ok(None);
    }
    read_meta(dir).map(|meta| {
        Some(PackChoice {
            game: Some(meta.game_pack),
            add_ons: meta.packs,
        })
    })
}

/// Reads `dir/world.ron` without opening the world (no lock, no check): what a world list
/// shows. A file of another format version is an error naming it.
pub(crate) fn read_meta(dir: &Path) -> Result<WorldMeta, String> {
    let path = dir.join(WORLD_FILE);
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let shown = path.display().to_string();
    match WorldMeta::read(&text, &shown) {
        Ok(meta) => Ok(meta),
        Err(ReadError::Format(found)) => Err(Mismatch::FormatVersion { found }.to_string()),
        Err(ReadError::BeforeTheSplit(version)) => {
            Err(Mismatch::BeforeTheSplit { version }.to_string())
        }
        Err(ReadError::Invalid(e)) => Err(e.to_string()),
    }
}

fn refused(
    request: &WorldRequest<'_>,
    dir: PathBuf,
    mismatches: Vec<Mismatch>,
) -> WorldFolderError {
    WorldFolderError::Refused {
        name: request.name.to_owned(),
        dir,
        mismatches,
    }
}

pub(crate) fn io_error(
    action: &'static str,
    path: &Path,
) -> impl FnOnce(io::Error) -> WorldFolderError {
    let path = path.to_owned();
    move |source| WorldFolderError::Io {
        action,
        path,
        source,
    }
}

/// Opens (or creates) `dir/world.lock` and takes its exclusive lock, without waiting for the
/// process that holds it.
pub(crate) fn lock(dir: &Path, name: &str) -> Result<WorldLock, WorldFolderError> {
    let path = dir.join(LOCK_FILE);
    // Read and write: on Windows, a file opened for appending only cannot be locked (std
    // docs of `File::try_lock`). Never truncated: another process may hold it.
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    let file = retry_refused(|| options.open(&path)).map_err(io_error("opening", &path))?;
    match file.try_lock() {
        Ok(()) => Ok(WorldLock { file, path }),
        Err(TryLockError::WouldBlock) => Err(WorldFolderError::Locked {
            name: name.to_owned(),
            path,
        }),
        Err(TryLockError::Error(e)) => Err(io_error("locking", &path)(e)),
    }
}

/// A folder without `world.ron` becomes a world only if it holds nothing else than the lock
/// and a leftover temporary file: never write a new world over somebody else's files (or
/// over a world whose `world.ron` was lost).
fn refuse_foreign_files(dir: &Path) -> Result<(), WorldFolderError> {
    let entries = fs::read_dir(dir).map_err(io_error("listing", dir))?;
    for entry in entries {
        let entry = entry.map_err(io_error("listing", dir))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != LOCK_FILE && name != TEMP_FILE {
            return Err(WorldFolderError::NotAWorld {
                dir: dir.to_owned(),
                entry: name,
            });
        }
    }
    Ok(())
}

/// Writes `dir/world.ron` all at once: the whole text to `world.ron.tmp`, flushed to the disk,
/// then renamed over the final name, so `world.ron` is either absent or complete.
pub(super) fn write_atomic(dir: &Path, text: &str) -> Result<(), WorldFolderError> {
    let temp = dir.join(TEMP_FILE);
    let mut file = File::create(&temp).map_err(io_error("creating", &temp))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(io_error("writing", &temp))?;
    drop(file);
    failpoints::point(SETTINGS_WRITTEN);
    let path = dir.join(WORLD_FILE);
    // An antivirus may still hold the file just written.
    retry_refused(|| fs::rename(&temp, &path))
        .map_err(io_error("renaming the new world settings to", &path))?;
    failpoints::point(SETTINGS_RENAMED);
    sync_dir(dir)
}

/// Makes the rename itself durable: on Unix a new directory entry reaches the disk only when
/// the directory is flushed (`fsync` of the directory, as SQLite does for its journal). On
/// Windows a directory cannot be opened as a `File` this way, and NTFS journals the rename.
#[cfg(unix)]
pub(super) fn sync_dir(dir: &Path) -> Result<(), WorldFolderError> {
    File::open(dir)
        .and_then(|folder| folder.sync_all())
        .map_err(io_error("flushing", dir))
}

#[cfg(not(unix))]
pub(super) fn sync_dir(_dir: &Path) -> Result<(), WorldFolderError> {
    Ok(())
}
