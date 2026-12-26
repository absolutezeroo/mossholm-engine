//! Content packs: the base game and mods are directories of RON files (`pack.ron`, one
//! `blocks/<name>.ron` per block), loaded by the same code into a [`game_voxel::BlockRegistry`], plus the
//! world generator's settings (`worldgen.ron`, [`WorldgenSettings`]) and the player characters
//! (`characters/<name>.ron`, the blocky format of ADR 0043, [`SkinsDef`]),
//! the settings and keys a pack adds to the player's options (`client_settings.ron`,
//! `client_actions.ron`, [`load_client_settings`]), the clips its characters play
//! (`assets/animations/<name>.ron`, [`load_animations`], ADR 0074), what its items look like in the
//! hand (`assets/items/<name>.ron`, [`load_item_looks`], ADR 0023), the rules of its emotes
//! (`emotes/<name>.ron`, [`load_emotes`], ADR 0074), the words of its language files
//! (`assets/lang/<code>.ron`, [`parse_languages`]),
//! and the client-side block appearances
//! (`assets/blocks/<name>.ron`, [`load_engine_appearances`], ADR 0022).
//! Plan and format rationale: report "Modular content and voxel mods"; rules: `AGENTS.md`.
//!
//! No Bevy and no file I/O: every function takes the file *contents* as `&str`, the binaries
//! read the disk. Loading runs in two passes: serde checks syntax and types (errors carry a
//! line and column), then [`validate`] checks the cross-cutting rules and reports every
//! violation at once.
//!
//! [`ContentReport`] is the off-game content report: ids,
//! preimage bytes and longest keys against the format's caps, per block type, and
//! [`compare_reports`] lists what an update of a pack risks. [`describe_state`] is what the
//! registry says of one state (key, flags, offered support per face): the report's per-state
//! lines, and the client's block inspector later.
//!
//! [`config`] holds the shared helpers of the layered configuration (ADR 0020): the same RON
//! parsing and error collection, applied to `server.ron`, `world.ron` and `client.ron`.

mod animations;
mod appearance;
mod blocks;
mod bodies;
mod client_options;
pub mod config;
mod content_hash;
mod describe;
mod emotes;
mod families;
mod item_looks;
mod items;
mod lang;
mod listing;
mod missing;
mod pack;
mod program;
mod report;
mod screens;
mod skins;
mod snapshot;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod texture_meta;
mod worldgen;

pub use animations::{
    AnimationPack, AnimationsFile, BodyClip, BodySlot, CharacterAnimations, EmoteClip, Filled,
    HoldClip, InHand, MAX_ANIMATIONS_FILE_BYTES, MAX_CLIP_FADE_MS, MAX_CLIP_MODEL_BYTES,
    MAX_CLIP_NAME_BYTES, MAX_HAND_CLIPS, STRIDE_RANGE, StrikeClip, load_animations,
};
pub use appearance::{
    AnimatedStates, AppearanceEntry, BlockAnimation, BlockGlow, Connect, ConnectWith, DrawnStates,
    ElementFace, Extra, FaceName, GlowTexture, GlowingStates, MAX_LAYER_NUMBERS,
    MAX_TEXTURE_LAYERS, Model, ModelElement, MovingPart, PackAppearances, PackLooks, PartAxis,
    PartBox, PartCurve, PartEase, PartKey, PartMotion, PartMove, PartPose, PartRender, RegistryOf,
    Replay, ResolvedAppearances, Textures, TiledTexture, Tint, TolerantAppearances,
    appearance_mistakes, load_appearances, load_engine_appearances, parse_appearances,
    parse_engine_appearances,
};
pub use blocks::{
    BadLanding, BlockEntry, BlockItem, BlockTableError, BlockTag, ChosenPacks, CollapseOwns,
    CollapseRule, Component, Condition, EXTENDED, FallRule, Family, Flooding, FluidContact,
    FluidMotionSpec, FluidOutcome, FluidOutcomes, FluidReaction, FluidRenewal, FluidRule,
    FluidSide, FluidSourceState, FluidSpread, FluidSpreadRule, FluidTurns, FormerIds, HowResolved,
    IdleComponent, InFluid, LoadedPack, LoadedPacks, LocalFace, MAX_COLLAPSE_CELLS,
    MAX_COMPONENT_BYTES, MAX_COMPONENTS, MAX_COVERS, MAX_FALL_DELAY_MS, MAX_FALL_DISTANCE,
    MAX_FALL_SPAN, MAX_FLUID_DELAY_MS, MAX_NEAR, MAX_NEAR_CELLS, MAX_OWNED_BLOCKS, MAX_PARAM_DEPTH,
    MAX_PERMUTATIONS, MAX_PUSH_REACH, MAX_PUSH_STRENGTH, MAX_RESPONSE_ACTIONS, MAX_RESPONSE_NAMES,
    MAX_RESPONSE_TEST_DEPTH, MAX_RESPONSE_TESTS, MAX_RESPONSES, MAX_REVERT_MS, MAX_SIGNAL,
    MAX_SIGNAL_CHANGES, MAX_SIGNAL_DELAY_MS, MAX_SIGNAL_GIVES, MAX_SPREAD_MS, MAX_SPREAD_READS,
    MAX_TIMED_JITTER, MAX_TIMED_MS, MAX_TIMED_PERCENT, MAX_TIMED_SPEEDS, MAX_WORD_BYTES,
    MIN_REVERT_MS, MIN_SPREAD_MS, MIN_TIMED_MS, NamedTags, PackChoice, PackSource, Permutation,
    Placed, PushReaction, Pushed, PusherRule, PusherState, Pushes, Resolution, Responds, Response,
    ResponseAction, ResponseChange, ResponseEvent, ResponseRule, ResponseTest, RevertRule, Scope,
    ScriptParam, ServerRules, ShapeSpec, SignalCarried, SignalCarries, SignalGiven, SignalGives,
    SignalRead, SignalReads, SignalRule, Signals, SpreadReach, SpreadRule, Spreads, Sticks,
    SupportSide, SupportSpec, Timed, TimedEnd, TimedRule, TimedSpan, TimedSpeed, TypeResponses,
    UNKNOWN_BLOCK_COLOR, WorldBlocks, add_ons_of, assign_block_ids, block_tags,
    build_engine_registry, choose_game, choose_packs, game_pack_of, idle_components,
    load_engine_pack, load_engine_pack_with_sources, load_order, load_packs, pack_set,
    packs_left_out, packs_made_for, parse_manifests, scope, validate,
};
pub use bodies::{
    Body, BodyAir, BodyCan, BodyClimb, BodyFall, BodyFeels, BodyFly, BodyJump, BodyPosture,
    BodyPostures, BodyRangeError, BodySource, BodySwim, BodyWalk, EdgeGuard, MAX_BODIES,
    MAX_BODY_FILE_BYTES, PackBodies, PackBodiesError, load_bodies,
};
pub use client_options::{
    ClientAction, ClientActionsDef, ClientSetting, ClientSettingsDef, MAX_ACTION_KEYS,
    MAX_CLIENT_OPTIONS, MAX_OPTION_CHOICES, MAX_OPTION_NAME, MAX_OPTION_TEXT, OptionLevel,
    OptionPage, SettingKind, SettingValue, load_client_actions, load_client_settings,
};
pub use content_hash::{CONTENT_HASH_VERSION, ContentHash, content_hash, encode_preimage};
pub use describe::{FACE_NAMES, StateDescription, describe_state, flag_names, support_name};
pub use emotes::{
    EMOTE_LASTS_MS_RANGE, EmoteRule, EmoteSource, MAX_EMOTE_FILE_BYTES, MAX_EMOTE_NAME_BYTES,
    MAX_EMOTES, PackEmotes, load_emotes,
};
pub use families::{
    FamilyError, FamilyFile, GENERATED_MARKER, GeneratedFile, Material, Override, Shape, expand,
    materials_without_block, parse_family, unwritten_members,
};
pub use item_looks::{
    HandPlace, ItemDrawn, ItemLook, ItemLookPack, MAX_ITEM_LOOK_FILE_BYTES, MAX_ITEM_MODEL_BYTES,
    MAX_ITEM_PICTURE_SIDE, check_item_looks, load_item_looks,
};
pub use items::{
    DEFAULT_STACK, ItemError, ItemRegistry, ItemType, MAX_ITEM_FILE_BYTES, MAX_ITEM_TYPES,
    MAX_STACK,
};
pub use lang::{
    ENGINE_ENGLISH, FALLBACK_LANGUAGE, LanguageSource, Languages, MAX_LANGUAGE_FILE_BYTES,
    MAX_LANGUAGE_FILES, MAX_LANGUAGE_TEXTS, MAX_TEXT_CHARS, MAX_TEXT_KEY_BYTES, PackLanguage,
    PluralRule, built_in as built_in_english, is_language_code, is_text_key, language_notes,
    parse_languages,
};
pub use listing::{folder_listing, pack_folders};
pub use missing::{BadToken, ConsentToken, Detection, MissingBlock, MissingContent, TOKEN_LEN};
pub use pack::{
    Dependency, ENGINE_PACK_ID, PackManifest, SUPPORTED_API_VERSIONS, is_valid_pack_id,
    parse_manifest,
};
pub use program::{program_commit, program_version};
pub use report::{
    BodyReport, Change, ContentReport, MAX_IDS, MESH_FACE_BYTES, PropertyReport, REPORT_FORMAT,
    ReportError, TagReport, TypeReport, ValueAliasReport, compare_reports, render_changes,
};
pub use screens::{
    ButtonTextures, Click, Corner, Direction, Element, ElementKind, Fill, Flow, Layout, Length,
    MAX_SCREEN_DEPTH, MAX_SCREEN_ELEMENTS, MAX_SCREEN_FILE_BYTES, MAX_SCREEN_NAME_BYTES,
    MAX_SCREEN_NAMES, MAX_SCREEN_SLOTS, MAX_SCREEN_TEXT, MAX_SCREEN_TEXT_SIZE,
    MAX_SCREEN_TEXTURE_SIDE, MAX_SCREENS, MENUS, Margin, MenuSpec, Offset, SCREEN_CANVAS,
    SCREEN_SLOT_SIDE, SCREEN_TEXT_SIZE, Screen, ScreenDef, ScreenDefs, ScreenLook, ScreenPack,
    SlotGroup, SlotLook, ValueDef, ValueKind, check_menu, load_screens, menu_texture_ids,
};
/// Re-exported so callers build and compare versions with the same `semver` as the manifest.
pub use semver::{Version, VersionReq};
pub use skins::{
    BodyShape, GeometryPart, LayerPixels, Look, LookError, MAX_LAYOUT_SIDE, MAX_LOOK_NAME_BYTES,
    MAX_RAMPS, MAX_SKIN_LAYERS, MAX_TINT_CHANNELS, RAMP_LEN, Ramp, SkinLayer, SkinsDef,
    composite_texel, load_skins, parse_skins, resolve_look, validate_layer_pixels, validate_look,
    validate_skins,
};
pub use snapshot::{
    BuiltSnapshot, SNAPSHOT_ZSTD_LEVEL, SnapshotError, VerifiedContent, build_snapshot,
    verify_cached, verify_snapshot,
};
pub use texture_meta::{
    AnimationError, AnimationStart, FRAME_MS_RANGE, FrameOrder, FrameStep, GLOW_SUFFIX, Glow,
    MAX_ANIMATION_FRAMES, MAX_ANIMATION_SLOTS, MAX_ANIMATION_SPEED, MAX_ANIMATION_STEPS,
    MAX_TILE_WEIGHTS, MAX_TILES, TEXTURE_META_EXTENSION, TextureAnimation, TextureMeta, Tiling,
    Timeline, TimelineSlot, is_texture_meta,
};
pub use worldgen::{
    BiomeClimate, BiomeSettings, BiomeShore, BiomeSpread, Bump, COURSE_SHORE_FROM, CaveBand,
    CaveBiome, CaveChanges, CaveClimate, CaveColumn, CaveCover, CaveDepth, CaveEntrances,
    CaveFormation, CaveLength, CavePatches, CavePools, CaveRegion, CaveScatter, CaveSettings,
    CaveSurface, CaveTerm, ClimateFields, ClimateFit, CourseChanges, CourseFluid, CourseHead,
    CourseSettings, CourseShore, ENTRANCE_CELLS, FIELD_COORDINATE_LIMIT, FeatureCover, FeatureKind,
    FeaturePlacement, FeatureScatter, FeatureSettings, FieldGraph, FieldNode, FloorSettings,
    Fractal, FragmentSource, GRID_CELLS, GraphNode, Groves, GrowthKit, KindBounds, KindWeight,
    LandPart, MAX_BIOME_DEPTH, MAX_BIOMES, MAX_CAVE_BIOMES, MAX_CAVE_CLEARANCE, MAX_CAVE_COLUMNS,
    MAX_CAVE_DEPTH, MAX_CAVE_FORMATIONS, MAX_CAVE_SCATTERS, MAX_CAVE_TAPER, MAX_CAVE_TERMS,
    MAX_COLUMN_LENGTH, MAX_COURSE_DEPTH, MAX_COURSE_HEADS, MAX_COURSE_WIDTH, MAX_DITHER,
    MAX_DRAWN_REACH, MAX_ENTRANCE_DEPTH, MAX_ENTRANCE_RADIUS, MAX_ENTRANCE_SEARCH,
    MAX_FEATURE_CELLS, MAX_FEATURE_HEIGHT, MAX_FEATURE_REACH, MAX_FIELD_DEPTH, MAX_FIELD_NODES,
    MAX_FIELD_OCTAVES, MAX_FIELD_VALUE, MAX_FLOOR_LAYERS, MAX_FORK_DEPTH, MAX_FORMATION_RADIUS,
    MAX_FORMATION_SINK, MAX_FORMATION_TIERS, MAX_GLOW_CHANCE, MAX_HEAD_LOBES, MAX_HEAD_RADIUS,
    MAX_OCTAVES, MAX_PROGRAM_CELLS, MAX_PROGRAM_LEN, MAX_SCATTERS, MAX_STACKS, MAX_STEM_REACH,
    MAX_SURFACE_DEPTH, MAX_SURFACE_RULES, MIN_CAVE_WAVELENGTH, NoiseBasis, NoiseSettings,
    OverhangSettings, PoolSurfaces, ProgramCell, ProgramError, RootKit, ScatterBase, ScatterStack,
    SeaSettings, ShapeChange, ShapeName, ShapeOperation, ShapeRanges, ShapeSettings, ShapeSlot,
    Slots, Span, SplinePoint, SurfaceRule, Warp, WorldgenFragment, WorldgenSettings, cave_floor,
    column_reach, course_heads, cover_offsets, decode_program, decode_program_turned,
    decoded_library, encode_program, fluid_rest_hash, fragment_file, grow_program, load_worldgen,
    merge_worldgen, parse_worldgen, program_bounds, stem_states, surface_order, validate_worldgen,
};

use game_voxel::RegistryError;

/// A syntax or type error in one RON file, at a 1-based line and column.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{line}:{col}: {message}")]
pub struct ParseError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

/// A rule broken by otherwise well-formed content. [`validate`] returns all of them.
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
    #[error("block name `{name}` is {len} bytes, past the {max} a name may have", max = game_voxel::MAX_BLOCK_NAME_LEN)]
    NameTooLong { name: String, len: usize },
    /// A block's name with its properties (`ns:block[facing=north]`), which is a name too.
    #[error(
        "block `{block}`: the name of its state `{key}` is {len} bytes, past the {max} a name may have: the properties count in it, shorten their names or values, or the block's name",
        max = game_voxel::MAX_BLOCK_NAME_LEN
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
    #[error("pack `{0}`: `title` must be 1 to 24 characters on one line")]
    PackTitle(String),
    /// A block names a tag no loaded pack declares (`block_tags/<stem>.ron`, ADR 0040). `file` is
    /// followed by the line, here and below, once a pack is loaded.
    #[error("{file}: tag `{tag}` is not declared by any loaded pack (a `block_tags/` file)")]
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
        game_voxel::MAX_STATES_PER_BLOCK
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
    /// An item look that cannot be (ADR 0023); `at` is the file as shown to the user.
    #[error("{at}: {message}")]
    ItemLook { at: String, message: String },
    /// A block's `mining` is out of its bounds (`game_voxel::Mining::is_valid`).
    #[error(
        "{file}: `mining` takes 1 to {max} `ticks` and a `wrong_tool` of 100 to 10000 percent; \
         `tool` is `namespace:name`, and `tier`, `requires_tool` and `wrong_tool` need it",
        max = game_voxel::MAX_MINING_TICKS
    )]
    InvalidMining { file: String },
    /// An item that cannot be (ADR 0023); `at` is its file as shown to the user.
    #[error("{at}: {error}")]
    Item { at: String, error: ItemError },
    /// A body that cannot be (ADR 0055); `at` is its file as shown to the user.
    #[error("{at}: {message}")]
    Body { at: String, message: String },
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
    /// `content/mossholm_survival/characters/player.ron`) that does not parse.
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
