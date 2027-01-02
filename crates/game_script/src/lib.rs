//! Runs mods' Luau scripts on the server (ADR 0050): the Luau VM built to Wasm
//! (`guest/mossholm.wasm`), run by wasmtime behind the contract of `wit/mossholm.wit`, one
//! instance a script, within [`Limits`]. A script hears [`Event`]s and asks [`Command`]s; this
//! crate judges none of them and touches no world: the server does.
//!
//! A [`Guest`] is compiled once; a [`ScriptHost`] on it loads scripts, queues what happened and
//! runs what a tick's budget holds. It holds what each pack keeps, and hands the server what
//! changed of it.

#![warn(clippy::too_many_arguments)]

mod account;
mod bindings;
mod block_box;
mod event;
mod faults;
mod host;
mod kept;
mod limits;
mod mods;
mod script;
mod storage;
mod timers;

pub use bindings::{
    AreasProtectCommand, BlockBox, BlocksBreakingEvent, BlocksBrokenEvent, BlocksChangedEvent,
    BlocksItemRestedEvent, BlocksMatchedEvent, BlocksNeighborChangedEvent, BlocksPlacedEvent,
    BlocksPlacingEvent, BlocksSetCommand, BlocksSetDataCommand, BlocksSignalledEvent,
    BlocksUsedEvent, BlocksUsingEvent, Command, CommandsTypedEvent, ContainersLoadedEvent,
    ContainersPutEvent, ContainersPuttingEvent, ContainersTakenEvent, ContainersTakingEvent,
    Creature, CreaturesCameEvent, CreaturesDeedEvent, CreaturesDiedEvent, CreaturesHarmedEvent,
    CreaturesHarmingEvent, CreaturesMadeEvent, CreaturesUsedEvent, CreaturesUsingEvent,
    EmotesAskedEvent, FluidsMoveCommand, FluidsPutCommand, FluidsTakeCommand, GaugesReachedEvent,
    Given, GroundPickedUpEvent, GroundPickingUpEvent, GroundStack, GroundThrowingEvent,
    GroundThrownEvent, HarmsDealtEvent, HarmsDiedEvent, HarmsRespawnedEvent, HeldAddedEvent,
    HeldExpiredEvent, HeldTakenEvent, Hook, Improvement, Ingredient, InnerStack, ItemKind,
    ItemTool, ItemsBlockGivesEvent, ItemsConsumedEvent, ItemsCraftedEvent, ItemsCraftingEvent,
    ItemsCreatureGivesEvent, ItemsDrawingEvent, ItemsGiveMoreCommand, ItemsImprovedEvent,
    ItemsMendedEvent, ItemsReleasedEvent, ItemsReleasingEvent, ItemsTakenOffEvent,
    ItemsTakingOffEvent, ItemsUsedEvent, ItemsWearingEvent, ItemsWornEvent, LabelLine,
    ListsAllowCommand, ListsCreateCommand, ListsDropCommand, ListsForbidCommand,
    ListsRemoveCommand, ListsSetCommand, LootChoice, LootDrawn, LootEntry, ModesChangedEvent,
    ModsMessageEvent, ModsSendCommand, NetworksChangedEvent, PlayersGoingEvent, PlayersJoinedEvent,
    PlayersLeftEvent, PlayersRealmChangedEvent, PlayersRealmRefusedEvent, PlayersTeleportCommand,
    PlayersTellCommand, Pos, ProjectilesLaunchCommand, ProjectilesMetEvent,
    ProjectilesStrikingEvent, RealmsEmptiedEvent, RealmsEndedEvent, RealmsOpenCommand,
    RealmsOpenedEvent, RealmsRefusedEvent, Recipe, ScreensClosedEvent, ScreensEnteredEvent,
    ScreensPressedEvent, ScreensShowListCommand, ServerRefusedEvent, Stack, StatusesEndedEvent,
    StatusesStartedEvent, TimePartEvent, TimersFiredEvent, TransactionsEndedEvent,
    TransactionsOpenCommand, WaitingStack, WeatherChangedEvent, WornStack,
};
pub use block_box::box_of;
pub use event::Event;
pub use faults::{LoadAgain, LoadedAgain};
pub use host::{
    Asked, Back, Failure, Guest, LoadError, Refused, ScriptHost, ScriptStats, Stored, Tick,
};
pub use kept::{
    NotRows, RowFields, rows as read_rows, scalar as read_scalar, value as stored_value,
};
pub use limits::Limits;
pub use script::{ScriptWorld, made_together};
pub use storage::{Change, Space};

#[cfg(test)]
mod tests;
