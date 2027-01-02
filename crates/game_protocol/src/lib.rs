//! Client <-> server network protocol: message types and versioning. Lightyear, registered in
//! `game_net`, encodes and decodes the game messages with postcard through their serde impls,
//! and the hand-written ones bound what they read ([`EncodedChunk`]); the LAN token exchange
//! (plain TCP, outside lightyear) has its own bounded codec (`lan.rs`).
//!
//! Rules: see `crates/game_protocol/AGENTS.md` and `docs/adr/0004-serialization.md`.
//! This crate does not depend on Bevy and must never panic on network input.
#![warn(clippy::indexing_slicing)]
#![warn(clippy::too_many_arguments)]

mod appearance;
mod biomes;
mod command;
mod creatures;
mod edit;
mod far;
mod flight;
mod input;
mod item;
mod lan;
mod lying;
mod names;
mod player;
mod pre_game;
mod realm;
mod ui;
mod world;

pub use appearance::{
    Appearance, ColorChoice, LayerChoice, LookName, MAX_APPEARANCE_BYTES, MAX_LOOK_COLORS,
    MAX_LOOK_LAYERS, MAX_LOOK_NAME_BYTES, MAX_LOOK_PARTS,
};
pub use biomes::{BIOME_COLUMNS, BiomeRun, BiomeRuns, ChunkBiomes, NotAChunk};
pub use command::{
    BoundedList, BoundedText, CommandFailure, CommandLine, CommandNamesPart, CommandOutcome,
    MAX_ARG_NAME_BYTES, MAX_COMMAND_LINE_BYTES, MAX_COMMAND_NAME_BYTES, MAX_COMMAND_NAMES_PER_PART,
    MAX_REPLY_ARG_BYTES, MAX_REPLY_ARGS, MAX_REPLY_KEY_BYTES, ReplyText,
};
/// What the messages name an item by.
pub use game_voxel::ItemTypeId;
// The replies in English, for both consoles.
pub use command::text::{MarkedLine, failure_text, printable, reply_text};
pub use creatures::{
    CreatureEvent, CreatureId, CreatureState, CreaturesToClient, Looked, MAX_CREATURE_EVENTS,
    MAX_TAKEN_ITEMS, WirePosture,
};
pub use edit::{ClientIntent, Edit, EditResult, PlaceAim, VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN};
pub use far::{
    FAR_VIEW_MAX, FarToClient, InvalidTileKey, MAX_TILE_PAYLOAD_LEN, TilePayload,
    TilePayloadTooLarge, WireTileKey,
};
pub use flight::{FlightEnd, FlightEvent, FlightId, Flying, MAX_FLIGHT_EVENTS};
pub use input::MoveInput;
pub use item::ItemId;
pub use lan::{
    ANNOUNCEMENT_MAGIC, CONNECT_TOKEN_LEN, ConnectTokenBytes, DISCOVERY_GROUP, DISCOVERY_PORT,
    DeviceId, LanAnnouncement, LanWireError, MAX_ACCESS_CODE, MAX_ANNOUNCED_NAME_CHARS,
    MAX_ANNOUNCEMENT_LEN, MAX_REPLY_LEN, MAX_REQUEST_LEN, MAX_TOKEN_LIFETIME_SECS,
    TOKEN_REQUEST_MAGIC, TokenRefusal, TokenReply, TokenRequest, USER_DATA_LEN,
    decode_announcement, decode_reply, decode_request, device_from_user_data, device_user_data,
    encode_announcement, encode_reply, encode_request, is_hidden,
};
pub use lying::{LyingEnd, LyingEvent, LyingId, LyingStack, MAX_LYING_EVENTS, Points};
pub use names::{
    ActName, ContentName, CreatureName, EffectName, EmoteName, MAX_ACT_NAME_BYTES,
    MAX_CONTENT_NAME_BYTES, MAX_EMOTE_NAME_BYTES, SoundName,
};
pub use player::PlayerId;
pub use pre_game::{
    ASSET_PART_LEN, AssetManifestBytes, AssetPartBytes, AssetSet, BoundedBytes,
    MAX_ASSET_MANIFEST_LEN, MAX_PACK_ID_BYTES, MAX_REQUESTED_ASSETS, MAX_SNAPSHOT_COMPRESSED_LEN,
    MAX_SNAPSHOT_LEN, MAX_WORLD_PACKS, PreGameToClient, PreGameToServer, RefusalReason,
    RegistrySnapshot, SnapshotPayload, SnapshotTooLarge, WireContentHash, WorldPackIds,
};
pub use realm::EnterRealm;
pub use ui::{
    Container, FIRST_GRID_SLOT, FIRST_WORN_SLOT, Improved, InputAnswer, InputValue, LABEL_BAR_FULL,
    Label, LabelLine, ListExtent, ListRow, MAX_GONE_ROWS, MAX_IMPROVED, MAX_LABEL_ARG_BYTES,
    MAX_LABEL_ARGS, MAX_LABEL_LINE_BYTES, MAX_LABEL_LINES, MAX_ROW_NUMBER_BYTES, MAX_ROW_VALUES,
    MAX_ROWS_BYTES, MAX_SCREEN_VALUE_BYTES, MAX_SLOT_CHANGES, MAX_SPLIT_SLOTS, MAX_WORN,
    RecipeStop, RowNumber, RowSays, RowsBytes, RowsUnreadable, ScreenValue, Seen, SlotAction,
    SlotChange, SlotRef, UiToClient, WireStack,
};
pub use world::{
    BlockPush, ChangedCell, ChunkPayload, DayTime, DeathLine, DeathPart, EncodedChunk,
    FallenColumn, GaugeNow, GaugesNow, ItemBroke, MAX_CHANGED_CELLS, MAX_CHUNK_PAYLOAD_LEN,
    MAX_DEATH_LINES, MAX_DEATH_WORDS_BYTES, MAX_FALLEN_CELLS, MAX_FALLEN_COLUMNS, MAX_NOTICE_BYTES,
    MAX_OFFERED_EMOTES, MAX_PUSHED_CELLS, MAX_TOLD_GAUGES, ParticlesStarted, PayloadTooLarge,
    SkyMask, SoundStarted, StartsAt, WeatherNow, WeatherSpell, WorldToClient,
};

/// Protocol version exchanged during the handshake. Any wire format change (adding, removing
/// or reordering a variant or field) increments this value and adds an entry to
/// `PROTOCOL_CHANGELOG.md`. Checked by `cargo xtask protocol-check`.
pub const PROTOCOL_VERSION: u32 = 86;
