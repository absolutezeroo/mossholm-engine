//! Content packs: the base game and mods are directories of RON files (`pack.ron`, one
//! `blocks/<name>.ron` per block), loaded by the same code into a [`game_voxel::BlockRegistry`], plus the
//! world generator's settings (`worldgen.ron`, [`worldgen::WorldgenSettings`]) and the player characters
//! (`player/characters/<name>.ron`, the blocky format of ADR 0043, [`skins::SkinsDef`]), with the
//! layers other packs add to them (`player/wardrobes/<name>.ron`, [`skins::add_wardrobes`]),
//! the settings and keys a pack adds to the player's options (`client_settings.ron`,
//! `client_actions.ron`, [`client_options::load_client_settings`]), the clips its characters play
//! (`assets/animations/<name>.ron`, [`animations::load_animations`], ADR 0074), what its items look like in the
//! hand (`assets/items/<name>.ron`, [`item_looks::load_item_looks`], ADR 0023) and lying in the world
//! (`assets/ui/lying.ron`, [`lying_looks::load_lying_looks`], ADR 0091), the rules of its emotes
//! (`player/emotes/<name>.ron`, [`emotes::load_emotes`], ADR 0074), its gauges (`rules/gauges/<name>.ron`,
//! [`gauges::load_gauges`], ADR 0086), its modes (`rules/modes/<name>.ron`, [`modes::load_modes`], ADR 0099), its harms (`rules/harms/<name>.ron`, [`pack_rules::load_harms`]), its statuses (`rules/statuses/<name>.ron`, [`pack_rules::load_statuses`]),
//! the structures its players build (`world/structures/<name>.ron`, [`pack_rules::load_structures`], ADR 0094), its skies (`world/skies/<name>.ron`,
//! [`skies::load_skies`], ADR 0080), the words of its language files
//! (`assets/lang/<code>.ron`, [`lang::parse_languages`]),
//! and the client-side block appearances
//! (`assets/blocks/<name>.ron`, [`appearance::load_engine_appearances`], ADR 0022), and its particles
//! (`assets/particles/<name>.ron`, [`particles::load_particles`], ADR 0083), and what is seen and heard of
//! its statuses and harms (`assets/statuses/<name>.ron`, `assets/harms/<name>.ron`,
//! [`status_looks::load_status_looks`], ADR 0086), and its creatures (`creatures/<name>.ron`,
//! [`creatures::load_creatures`], ADR 0096) with their looks (`assets/creatures/<name>.ron`,
//! `assets/creature_changes/<name>.ron`, [`creature_looks::load_creature_looks`]), and the small life that only makes a place alive
//! (`assets/critters/<name>.ron`, [`critters::load_critters`], ADR 0103), and the tabs of its catalogue (`assets/catalogue/<name>.ron`,
//! [`catalogue::load_catalogue`], ADR 0099), and the slots where its players wear things
//! (`player/worn_slots/<name>.ron`, [`worn::load_worn_slots`]) with what they show while empty
//! (`assets/ui/worn_slots.ron`, [`worn_looks::load_worn_looks`]).
//! Plan and format rationale: report "Modular content and voxel mods"; rules: `AGENTS.md`.
//!
//! No Bevy and no file I/O: every function takes the file *contents* as `&str`, the binaries
//! read the disk. Loading runs in two passes: serde checks syntax and types (errors carry a
//! line and column), then [`blocks::validate`] checks the cross-cutting rules and reports every
//! violation at once.
//!
//! [`report::ContentReport`] is the off-game content report: ids,
//! preimage bytes and longest keys against the format's caps, per block type, and
//! [`report::compare_reports`] lists what an update of a pack risks. [`describe::describe_state`] is what the
//! registry says of one state (key, flags, offered support per face): the report's per-state
//! lines, and the client's block inspector later.
//!
//! [`config`] holds the shared helpers of the layered configuration (ADR 0020): the same RON
//! parsing and error collection, applied to `server.ron`, `world.ron` and `client.ron`.

#![warn(clippy::too_many_arguments)]

pub mod animations;
pub mod appearance;
pub mod assets;
mod between;
mod block_names;
pub mod blocks;
pub mod bodies;
pub mod catalogue;
mod changed_files;
mod changes;
mod checks;
pub mod client_options;
mod condition;
pub mod config;
mod content_hash;
pub mod creature_looks;
pub mod creatures;
pub mod critters;
pub mod dangers;
pub mod describe;
pub mod emotes;
pub mod families;
pub mod gauges;
pub mod harms;
pub mod improvements;
pub mod item_looks;
pub mod items;
pub mod lang;
pub mod listing;
pub mod loot;
pub mod lying_looks;
pub mod missing;
pub mod modes;
mod named;
pub mod pack;
pub mod pack_rules;
pub mod particles;
mod program;
pub mod projectiles;
pub mod realms;
pub mod recipes;
pub mod renamed;
pub mod report;
pub mod screens;
pub mod script_api;
pub mod scripts;
mod seconds;
pub mod skies;
pub mod skins;
pub mod slot_rules;
pub mod snapshot;
pub mod sounds;
pub mod status_looks;
pub mod statuses;
pub mod structures;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod texture_meta;
pub mod worldgen;
pub mod worn;
pub mod worn_looks;

pub use content_hash::{CONTENT_HASH_VERSION, ContentHash, content_hash, encode_preimage};
pub use program::{program_commit, program_version};
/// Re-exported so callers build and compare versions with the same `semver` as the manifest.
pub use semver::{Version, VersionReq};

use game_voxel::registry::RegistryError;
use items::ItemError;
use pack::{ENGINE_PACK_ID, SUPPORTED_API_VERSIONS, is_valid_pack_id};
use skins::LookError;
use texture_meta::AnimationError;
use worldgen::ProgramError;

/// A syntax or type error in one RON file, at a 1-based line and column.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{line}:{col}: {message}")]
pub struct ParseError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

/// A rule broken by otherwise well-formed content. [`blocks::validate`] returns all of them.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ContentError {
    #[error("invalid pack id `{0}`: expected `[a-z0-9_]+`")]
    InvalidPackId(String),
    #[error("invalid dependency id `{0}`: expected `[a-z0-9_]+`")]
    InvalidDependencyId(String),
    #[error(
        "pack `{pack}` is written for `api_version: {found}`, and this build supports only {SUPPORTED_API_VERSIONS:?}"
    )]
    ApiVersion { pack: String, found: u32 },
    #[error("invalid block name `{0}`: expected `namespace:path` with `[a-z0-9_]` parts")]
    InvalidName(String),
    #[error("block `{name}` is outside the namespace of pack `{pack}`")]
    WrongNamespace { name: String, pack: String },
    #[error("block `{0}` is defined twice")]
    Duplicate(String),
    /// ADR 0022 stage D: a cutout block has holes, so it may not hide its neighbours' faces.
    #[error("block `{0}` is drawn cutout but declared opaque: write `opaque: false`")]
    OpaqueCutout(String),
    #[error("block name `{name}` is {len} bytes, past the {max} a name may have", max = game_voxel::registry::MAX_BLOCK_NAME_LEN)]
    NameTooLong { name: String, len: usize },
    /// A block's name with its properties (`ns:block[facing=north]`), which is a name too.
    #[error(
        "block `{block}`: the name of its state `{key}` is {len} bytes, past the {max} a name may have: the properties count in it, shorten their names or values, or the block's name",
        max = game_voxel::registry::MAX_BLOCK_NAME_LEN
    )]
    StateNameTooLong {
        block: String,
        key: String,
        len: usize,
    },
    #[error("expected the `{ENGINE_PACK_ID}` pack, found `{0}`")]
    NotEngine(String),
    #[error("the `{ENGINE_PACK_ID}` pack must define `{}`", game_voxel::AIR_NAME)]
    MissingAir,
    #[error("pack `{0}` is given twice")]
    DuplicatePack(String),
    #[error("the engine pack `{ENGINE_PACK_ID}` is not loaded")]
    MissingEnginePack,
    #[error("pack `{0}` must depend on the engine pack `{ENGINE_PACK_ID}`")]
    EngineDependency(String),
    #[error("pack `{pack}` depends on `{dependency}` {range}, which is not loaded")]
    MissingDependency {
        pack: String,
        dependency: String,
        range: String,
    },
    #[error("pack `{pack}` depends on `{dependency}` {range}, but {found} is loaded")]
    DependencyVersion {
        pack: String,
        dependency: String,
        range: String,
        found: String,
    },
    #[error("packs depend on each other in a cycle: {}", .0.join(", "))]
    DependencyCycle(Vec<String>),
    /// `dir` as shown to the user (`content/my_pack`).
    #[error("{dir}: the folder of pack `{id}` must be named `{id}`")]
    PackFolder { dir: String, id: String },
    #[error(
        "pack `{pack}`: `player_character: \"{name}\"` must be a `[a-z0-9_]+` file stem, in a game pack"
    )]
    PlayerCharacter { pack: String, name: String },
    #[error(
        "pack `{pack}`: `player_body: \"{name}\"` must be a `[a-z0-9_]+` file stem, in a game pack"
    )]
    PlayerBody { pack: String, name: String },
    #[error(
        "pack `{pack}`: `inventory_screen: \"{name}\"` must name a file of its `screens/`, in a game \
         pack"
    )]
    InventoryScreen { pack: String, name: String },
    #[error(
        "pack `{pack}`: `world_sky: \"{name}\"` must be a `[a-z0-9_]+` file stem, in a game pack"
    )]
    WorldSky { pack: String, name: String },
    #[error(
        "pack `{pack}`: `first_mode: \"{name}\"` must name a file of its `rules/modes/`, in a game pack"
    )]
    FirstMode { pack: String, name: String },
    /// A former name that is none, or cannot be followed: `field` is that of `former_names`.
    #[error("pack `{pack}`: `former_names`, `{field}`, `{former}`: {message}")]
    FormerName {
        pack: String,
        field: &'static str,
        former: String,
        message: String,
    },
    #[error("pack `{0}`: `on_death` is a game pack's to propose")]
    OnDeath(String),
    #[error("pack `{0}`: `title` must be 1 to 24 characters on one line")]
    PackTitle(String),
    /// A block names a tag no loaded pack declares (`tags/blocks/<stem>.ron`, ADR 0040). `file` is
    /// followed by the line, here and below, once a pack is loaded.
    #[error("{file}: tag `{tag}` is not declared by any loaded pack (a `tags/blocks/` file)")]
    UnknownTag { file: String, tag: String },
    /// A block names a tag of a pack its own pack does not depend on.
    #[error("{file}: tag `{tag}` belongs to a pack `{pack}` does not depend on")]
    TagOutOfReach {
        file: String,
        tag: String,
        pack: String,
    },
    #[error("{file}: tag `{tag}` is listed twice")]
    DuplicateTag { file: String, tag: String },
    /// `at` as shown to the user (`content/my_pack/recipes`), `to` its new place in the pack.
    #[error("{at}: it is read no more there: move it to `{to}` in the same pack")]
    Moved { at: String, to: &'static str },
    /// An entry of the content folder that is no folder.
    #[error("`{0}` in the content folder is not a pack: it holds only pack folders")]
    NotAPack(String),
    #[error("game pack `{0}` is not installed (no game pack of that id in the content folder)")]
    GamePackAbsent(String),
    /// An id a world (or the settings) names, that several packs had before being renamed.
    #[error(
        "pack `{id}` is not installed, and several installed packs had this id before \
         (`former_ids` in their pack.ron): {}. Only one of them can be meant",
        .packs.join(", ")
    )]
    SharedPackId { id: String, packs: Vec<String> },
    #[error("pack `{0}` is installed but is not a game pack (no `game: true` in its pack.ron)")]
    NotAGamePack(String),
    #[error(
        "pack `{0}` is a game: a world is made with one game (`game_pack`), never with another added to it"
    )]
    AddOnIsAGame(String),
    #[error(
        "pack `{pack}` is made for the game `{game}`: it cannot be added to a world of `{world}`"
    )]
    AddOnOfAnotherGame {
        pack: String,
        game: String,
        world: String,
    },
    #[error("no loaded pack is a game (`game: true` in its `pack.ron`)")]
    NoGamePack,
    #[error("several loaded packs are games, choose one: {}", .0.join(", "))]
    SeveralGamePacks(Vec<String>),
    /// `at` is the field's path in the file, such as `biomes[1].top`.
    #[error("{at}: no loaded pack defines block `{name}`")]
    UnknownBlock { at: String, name: String },
    /// A block `worldgen.ron` makes the land of (`at`: its field) which the generator cannot use
    /// as such.
    #[error(
        "{at}: the land cannot be made of `{name}`: expected a solid, full, opaque cube that needs no support"
    )]
    NotGround { at: String, name: String },
    /// The land of `worldgen.ron`, with the features standing on it, does not fit in the world.
    #[error(
        "the land spans y {lowest} to {highest}, beyond the world's {} to {}: lower `shape.height`, `shape.amplitude` or the features",
        game_voxel::WORLD_MIN_Y,
        game_voxel::WORLD_MAX_Y - 1
    )]
    LandOutOfWorld { lowest: i32, highest: i32 },
    #[error("{at}: `{name}` is not a valid `namespace:path` id")]
    InvalidId { at: String, name: String },
    #[error("{at}: `{name}` is already used")]
    DuplicateId { at: String, name: String },
    #[error("{0}: must not be empty")]
    EmptyTable(String),
    /// Fields of `worldgen.ron` (`FieldGraph`) that read each other.
    #[error("fields read each other in a cycle: {}", .0.join(", "))]
    FieldCycle(Vec<String>),
    #[error("{at}: x must strictly increase (point {index})")]
    SplineNotIncreasing { at: String, index: usize },
    #[error("{at}: expected {expected}")]
    OutOfRange { at: String, expected: &'static str },
    /// `kind` says what `name` should have named: a bone, a region, a tint slot, a part...
    #[error("{at}: unknown {kind} `{name}`")]
    UnknownName {
        at: String,
        kind: &'static str,
        name: String,
    },
    #[error("{file}: {error}")]
    Animation { file: String, error: AnimationError },
    #[error("{at}: missing entry for `{name}`")]
    MissingEntry { at: String, name: String },
    #[error("{at}: invalid colour `{value}`, expected `#rrggbb` (lowercase)")]
    InvalidColor { at: String, value: String },
    #[error("{at}: invalid model path `{path}`")]
    InvalidPath { at: String, path: String },
    /// A name of a blocky character that a look cannot carry on the wire (ADR 0043 amendment of
    /// 2026-12-21).
    #[error("{at}: `{name}` must be 1 to 32 bytes of `[a-z0-9_/]`: looks carry it by name")]
    InvalidLookName { at: String, name: String },
    /// A blocky character's look that does not hold (its defaults, ADR 0043).
    #[error("{at}: {error}")]
    InvalidLook { at: String, error: LookError },
    /// A worldgen fragment of a pack that does not parse or breaks a merge
    /// rule (`merge_worldgen`); `file` as shown to the user.
    #[error("{file}: {message}")]
    WorldgenFragment { file: String, message: String },
    /// A feature program that does not decode (`decode_program`).
    #[error("{at}: {error}")]
    InvalidProgram { at: String, error: ProgramError },
    /// `file` is the path shown to the user, such as `content/ns/blocks/Block.ron`;
    /// `extension` the one the folder holds (`ron`, `png`).
    #[error("{file}: invalid file name, expected `[a-z0-9_]+.{extension}` directly in the folder")]
    InvalidFileName {
        file: String,
        extension: &'static str,
    },
    /// A block property that cannot be (ADR 0033).
    #[error("block `{block}`: property `{property}`: {reason}")]
    InvalidProperty {
        block: String,
        property: String,
        reason: &'static str,
    },
    /// A component that cannot be (ADR 0033): where it starts, or where its
    /// error is (`line` 0 when the rule concerns a whole list and the file's text is not at hand).
    #[error("{file}:{line}:{col}: {at}: {message}")]
    Component {
        file: String,
        line: usize,
        col: usize,
        at: String,
        message: String,
    },
    #[error("block `{block}`: alias `{alias}`: {reason}")]
    InvalidAlias {
        block: String,
        alias: String,
        reason: &'static str,
    },
    /// A mistake whose own words name the block alone, where its file writes it.
    #[error("{file}:{line}:{col}: {error}")]
    InFile {
        file: String,
        line: usize,
        col: usize,
        error: Box<ContentError>,
    },
    /// Two blocks claim one former name (`aliases`, or a pack's `former_ids`), here blocks of two
    /// packs in most cases.
    #[error(
        "`{first}` and `{second}` both claim the former name `{alias}`: a world's blocks of that name can only become one of them"
    )]
    SharedAlias {
        alias: String,
        first: String,
        second: String,
    },
    /// `properties`: each one's number of values, those its components add included.
    #[error(
        "block `{block}` has {states} states ({}), past the {} a block may have",
        product(.properties),
        game_voxel::registry::MAX_STATES_PER_BLOCK
    )]
    TooManyStates {
        block: String,
        states: usize,
        properties: Vec<(String, usize)>,
    },
    #[error("block `{block}`: default of `{property}`: {reason}")]
    InvalidDefault {
        block: String,
        property: String,
        reason: &'static str,
    },
    /// A syntax or type error in one file of a folder (`content/ns/blocks/block.ron:3:5`).
    #[error("{file}:{error}")]
    Parse { file: String, error: ParseError },
    /// A screen file that cannot be (ADR 0071); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Screen { at: String, message: String },
    /// An animations file that cannot be (ADR 0074); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    CharacterAnimation { at: String, message: String },
    /// An emote that cannot be (ADR 0074); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Emote { at: String, message: String },
    /// A gauge that cannot be (ADR 0086); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Gauge { at: String, message: String },
    /// A mode that cannot be (ADR 0099); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Mode { at: String, message: String },
    /// A slot to wear things in that cannot be; `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    WornSlot { at: String, message: String },
    /// A harm that cannot be, or that nothing has (ADR 0086); `at` is what names it.
    #[error("{at}: {message}")]
    Harm { at: String, message: String },
    /// A status that cannot be, or that nothing has (ADR 0086); `at` is what names it.
    #[error("{at}: {message}")]
    Status { at: String, message: String },
    /// A projectile that cannot be, or that nothing has (ADR 0106); `at` is what names it.
    #[error("{at}: {message}")]
    Projectile { at: String, message: String },
    /// A danger that cannot be (ADR 0108); `at` is what names it.
    #[error("{at}: {message}")]
    Danger { at: String, message: String },
    /// A realm or its land that cannot be, or that names what nothing has (ADR 0109); `at` is what names it.
    #[error("{at}: {message}")]
    Realm { at: String, message: String },
    /// An improvement that cannot be, or that names what nothing has (ADR 0107); `at` is what names it.
    #[error("{at}: {message}")]
    Improvement { at: String, message: String },
    /// What a block gives, a table or a tag of items that cannot be, or that nothing has (ADR 0092); `at`
    /// is what names it.
    #[error("{at}: {message}")]
    Loot { at: String, message: String },
    /// A recipe or a kind of place that cannot be, or that names what nothing has (ADR 0092); `at` is what
    /// names it.
    #[error("{at}: {message}")]
    Recipe { at: String, message: String },
    /// An item or a tag of items that a component of a block names, and that nothing has.
    #[error("block `{block}`: `{component}`: {message}")]
    ItemNamed {
        block: String,
        component: &'static str,
        message: String,
    },
    /// A structure that cannot be, or that nothing has (ADR 0094); `at` is what names it.
    #[error("{at}: {message}")]
    Structure { at: String, message: String },
    /// A script too large, or one too many (ADR 0050); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Script { at: String, message: String },
    /// A wardrobe that cannot be (ADR 0043); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Wardrobe { at: String, message: String },
    /// An item look that cannot be (ADR 0023); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    ItemLook { at: String, message: String },
    /// A block's `mining` is out of its bounds (`game_voxel::mining::Mining::is_valid`).
    #[error(
        "{file}: `mining` takes 1 to {max} `ticks` and a `wrong_tool` of 100 to 10000 percent; \
         `tool` is `namespace:name`, and `tier`, `requires_tool` and `wrong_tool` need it",
        max = game_voxel::mining::MAX_MINING_TICKS
    )]
    InvalidMining { file: String },
    /// An item that cannot be (ADR 0023); `at` is its file as shown to the user.
    #[error("{at}: {error}")]
    Item { at: String, error: ItemError },
    /// A body that cannot be (ADR 0055); `at` is its file as shown to the user.
    #[error("{at}: {message}")]
    Body { at: String, message: String },
    /// A sky's rules or looks that cannot be (ADR 0080); `at` is the file as shown to the user, and
    /// the entry.
    #[error("{at}: {message}")]
    Sky { at: String, message: String },
    /// An effect, or what a block says of its own, that cannot be (ADR 0083); `at` is the file as
    /// shown to the user, and the entry.
    #[error("{at}: {message}")]
    Particles { at: String, message: String },
    /// A sound, a set of sounds or an ambience, or what a block or a character says of them (`at`: the
    /// file as shown to the user, and the entry).
    #[error("{at}: {message}")]
    Sounds { at: String, message: String },
    /// The look of a status or of a harm that cannot be (ADR 0086); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    StatusLook { at: String, message: String },
    /// A tab of the catalogue that cannot be (ADR 0099); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Catalogue { at: String, message: String },
    /// A creature that cannot be (ADR 0096); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Creature { at: String, message: String },
    /// The look of a creature that cannot be (ADR 0096); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    CreatureLook { at: String, message: String },
    /// A critter that cannot be (ADR 0103); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    Critter { at: String, message: String },
    /// A setting or an action a pack adds to the options (`at`: the file, the entry, the field).
    #[error("{at}: {message}")]
    ClientOption { at: String, message: String },
    /// A language file that cannot be (ADR 0073), left out alone; `at` as shown to the user.
    #[error("{at}: {message}")]
    Language { at: String, message: String },
    /// An appearance file names a texture the pack does not have:
    /// `at` is `file:line: field`, `block` the block the file draws, `expected` the resource
    /// that would provide it (`content/ns/assets/textures/blocks/base.png`).
    #[error("{at}: block `{block}`: unknown texture `{texture}`, expected the file `{expected}`")]
    UnknownTexture {
        at: String,
        block: String,
        texture: String,
        expected: String,
    },
}

/// Why a pack could not become a registry. The `Display` names the file.
#[derive(PartialEq, Eq, Debug, thiserror::Error)]
pub enum LoadError {
    /// `file` is the path shown to the user, such as `content/mossholm/pack.ron`.
    #[error("{file}:{error}")]
    Manifest { file: String, error: ParseError },
    #[error("worldgen.ron:{0}")]
    Worldgen(ParseError),
    /// A character file (`file` as shown to the user, such as
    /// `content/mossholm_survival/player/characters/player.ron`) that does not parse.
    #[error("{file}:{error}")]
    Character { file: String, error: ParseError },
    #[error("{} content error(s):{}", .0.len(), bullet_list(.0))]
    Invalid(Vec<ContentError>),
    #[error(transparent)]
    Registry(#[from] RegistryError),
}

/// `facing 4 × open 2`: the properties whose values multiply into a block's states.
fn product(properties: &[(String, usize)]) -> String {
    let factors: Vec<String> = properties
        .iter()
        .map(|(name, values)| format!("{name} {values}"))
        .collect();
    factors.join(" × ")
}

fn bullet_list<E: std::fmt::Display>(errors: &[E]) -> String {
    errors.iter().map(|e| format!("\n  - {e}")).collect()
}

/// The stem of a definition or asset file name, if it is `[a-z0-9_]+.<extension>`. Anything
/// else is refused, including a path in a subfolder (`sub/block.ron`), upper case, and extra
/// dots (`block.ron.bak`): no silent skip, and no case collision between file systems.
fn file_stem<'a>(file_name: &'a str, extension: &str) -> Option<&'a str> {
    // Same character rule as a block name's path part (and a pack id).
    file_name
        .strip_suffix(extension)
        .and_then(|rest| rest.strip_suffix('.'))
        .filter(|stem| is_valid_pack_id(stem))
}

/// Whether `path` is a file of a pack with that `extension`, from the pack's folder: lower case and no
/// `..`, so the same file on every system, inside the pack.
fn is_pack_path(path: &str, extension: &str) -> bool {
    (path.strip_suffix(extension))
        .and_then(|rest| rest.strip_suffix('.'))
        .is_some_and(|stem| stem.split('/').all(is_valid_pack_id))
}

/// `#rrggbb`, lowercase (one spelling per colour), as sRGB bytes.
fn parse_hex_color(s: &str) -> Option<[u8; 3]> {
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let byte = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
    };
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// 1-based line of the first occurrence of `needle` in `src`, comment lines skipped: points a
/// validation error (an unknown name, found after parsing) at its line, as serde does for
/// syntax errors.
// ponytail: text search, not a span (`ron` 0.12 keeps no positions for values): a needle
// repeated earlier on a code line points there; switch to spans if `ron` offers them.
fn line_of(src: &str, needle: &str) -> Option<usize> {
    src.lines()
        .position(|line| !line.trim_start().starts_with("//") && line.contains(needle))
        .map(|i| i + 1)
}

/// Deserializes one RON document, mapping `ron`'s error to our own type so `ron` does not
/// leak into the public API.
pub(crate) fn parse_ron<T: serde::de::DeserializeOwned>(src: &str) -> Result<T, ParseError> {
    parse_ron_with(&ron::Options::default(), src)
}

/// [`parse_ron`] for a type that borrows from `src` (a block file's raw components).
fn parse_ron_borrowed<'a, T: serde::Deserialize<'a>>(src: &'a str) -> Result<T, ParseError> {
    ron::Options::default()
        .from_str(src)
        .map_err(|e| ParseError {
            line: e.span.start.line,
            col: e.span.start.col,
            message: e.code.to_string(),
        })
}

/// [`parse_ron`] with explicit `ron` options (configuration layers enable `implicit_some`).
fn parse_ron_with<T: serde::de::DeserializeOwned>(
    options: &ron::Options,
    src: &str,
) -> Result<T, ParseError> {
    options.from_str(src).map_err(|e| ParseError {
        line: e.span.start.line,
        col: e.span.start.col,
        message: e.code.to_string(),
    })
}
