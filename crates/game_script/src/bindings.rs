//! The host's side of the contract, written by wasmtime from `wit/mossholm.wit`, which
//! `cargo xtask script-api` writes from the API's one description.

wasmtime::component::bindgen!({
    path: "../../wit",
    world: "mod",
    // A read past its cap ends the instance.
    imports: { default: trappable },
});

// The world names the events, the commands and the hooks itself: a position is only a field, a
// stack only what a read gives, a tooltip's line only a part of a command, the server makes
// one command of its own, a line to a player, and says itself what is given with data.
pub use mossholm_script::api::types::{
    AreasProtectCommand, BlockBox, BlocksSetCommand, BlocksSetDataCommand, Creature,
    FluidsMoveCommand, FluidsPutCommand, FluidsTakeCommand, Given, GroundStack, Improvement,
    Ingredient, InnerStack, ItemKind, ItemTool, ItemsGiveMoreCommand, LabelLine, ListsAllowCommand,
    ListsCreateCommand, ListsDropCommand, ListsForbidCommand, ListsRemoveCommand, ListsSetCommand,
    LootChoice, LootDrawn, LootEntry, ModsSendCommand, PlayersTeleportCommand, PlayersTellCommand,
    Pos, ProjectilesLaunchCommand, RealmsOpenCommand, Recipe, ScreensShowListCommand, Stack,
    TransactionsOpenCommand, WaitingStack, WornStack,
};
