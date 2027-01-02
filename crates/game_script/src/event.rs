//! What happens in a server, as the scripts hear it.

use crate::bindings::{
    BlocksBreakingEvent, BlocksBrokenEvent, BlocksChangedEvent, BlocksItemRestedEvent,
    BlocksMatchedEvent, BlocksNeighborChangedEvent, BlocksPlacedEvent, BlocksPlacingEvent,
    BlocksSignalledEvent, BlocksUsedEvent, BlocksUsingEvent, CommandsTypedEvent,
    ContainersLoadedEvent, ContainersPutEvent, ContainersPuttingEvent, ContainersTakenEvent,
    ContainersTakingEvent, CreaturesCameEvent, CreaturesDeedEvent, CreaturesDiedEvent,
    CreaturesHarmedEvent, CreaturesHarmingEvent, CreaturesMadeEvent, CreaturesUsedEvent,
    CreaturesUsingEvent, EmotesAskedEvent, GaugesReachedEvent, GroundPickedUpEvent,
    GroundPickingUpEvent, GroundThrowingEvent, GroundThrownEvent, HarmsDealtEvent, HarmsDiedEvent,
    HarmsRespawnedEvent, HeldAddedEvent, HeldExpiredEvent, HeldTakenEvent, Hook,
    ItemsBlockGivesEvent, ItemsConsumedEvent, ItemsCraftedEvent, ItemsCraftingEvent,
    ItemsCreatureGivesEvent, ItemsDrawingEvent, ItemsImprovedEvent, ItemsMendedEvent,
    ItemsReleasedEvent, ItemsReleasingEvent, ItemsTakenOffEvent, ItemsTakingOffEvent,
    ItemsUsedEvent, ItemsWearingEvent, ItemsWornEvent, ModesChangedEvent, ModsMessageEvent,
    NetworksChangedEvent, PlayersGoingEvent, PlayersJoinedEvent, PlayersLeftEvent,
    PlayersRealmChangedEvent, PlayersRealmRefusedEvent, Pos, ProjectilesMetEvent,
    ProjectilesStrikingEvent, RealmsEmptiedEvent, RealmsEndedEvent, RealmsOpenedEvent,
    RealmsRefusedEvent, ScreensClosedEvent, ScreensEnteredEvent, ScreensPressedEvent,
    ServerRefusedEvent, Stack, StatusesEndedEvent, StatusesStartedEvent, StorageUpgradeEvent,
    TimePartEvent, TimersFiredEvent, TransactionsEndedEvent, WeatherChangedEvent,
};

/// Something that happened, which the scripts that hear it run for.
#[derive(Clone, Debug)]
pub enum Event {
    /// Asked before the edit, through [`ScriptHost::decide`](crate::ScriptHost::decide) alone.
    BlocksBreaking(BlocksBreakingEvent),
    BlocksPlacing(BlocksPlacingEvent),
    BlocksUsing(BlocksUsingEvent),
    BlocksBroken(BlocksBrokenEvent),
    BlocksPlaced(BlocksPlacedEvent),
    BlocksUsed(BlocksUsedEvent),
    /// For the scripts of the blocks that were and are there
    /// ([`ScriptHost::tell`](crate::ScriptHost::tell)).
    BlocksChanged(BlocksChangedEvent),
    /// For the script of the block beside the change alone.
    BlocksNeighborChanged(BlocksNeighborChangedEvent),
    /// For the script its block names alone
    /// ([`ScriptHost::tell`](crate::ScriptHost::tell)).
    BlocksSignalled(BlocksSignalledEvent),
    /// As [`Self::BlocksSignalled`].
    BlocksMatched(BlocksMatchedEvent),
    /// As [`Self::BlocksSignalled`].
    BlocksItemRested(BlocksItemRestedEvent),
    ItemsConsumed(ItemsConsumedEvent),
    ItemsReleased(ItemsReleasedEvent),
    ItemsCrafted(ItemsCraftedEvent),
    ItemsImproved(ItemsImprovedEvent),
    ItemsMended(ItemsMendedEvent),
    /// Asked before it is made, by [`ScriptHost::change_gives`](crate::ScriptHost::change_gives): never to be queued.
    ItemsBlockGives(ItemsBlockGivesEvent),
    ItemsCreatureGives(ItemsCreatureGivesEvent),
    ItemsUsed(ItemsUsedEvent),
    /// Asked before the action, as [`Self::BlocksBreaking`].
    ItemsCrafting(ItemsCraftingEvent),
    ItemsDrawing(ItemsDrawingEvent),
    ItemsReleasing(ItemsReleasingEvent),
    ItemsWearing(ItemsWearingEvent),
    ItemsTakingOff(ItemsTakingOffEvent),
    ItemsWorn(ItemsWornEvent),
    ItemsTakenOff(ItemsTakenOffEvent),
    /// Asked before, as [`Self::BlocksBreaking`].
    GroundPickingUp(GroundPickingUpEvent),
    GroundThrowing(GroundThrowingEvent),
    GroundPickedUp(GroundPickedUpEvent),
    GroundThrown(GroundThrownEvent),
    /// Asked before, as [`Self::BlocksBreaking`].
    PlayersGoing(PlayersGoingEvent),
    PlayersJoined(PlayersJoinedEvent),
    PlayersRealmChanged(PlayersRealmChangedEvent),
    PlayersRealmRefused(PlayersRealmRefusedEvent),
    PlayersLeft(PlayersLeftEvent),
    RealmsOpened(RealmsOpenedEvent),
    RealmsRefused(RealmsRefusedEvent),
    RealmsEmptied(RealmsEmptiedEvent),
    RealmsEnded(RealmsEndedEvent),
    HeldAdded(HeldAddedEvent),
    HeldTaken(HeldTakenEvent),
    HeldExpired(HeldExpiredEvent),
    ScreensPressed(ScreensPressedEvent),
    /// For a script with a block in it.
    NetworksChanged(NetworksChangedEvent),
    /// For the script it is sent to alone.
    ModsMessage(ModsMessageEvent),
    /// For the script that opened it alone.
    TransactionsEnded(TransactionsEndedEvent),
    ScreensClosed(ScreensClosedEvent),
    ScreensEntered(ScreensEnteredEvent),
    /// Told by the runtime itself, to the one script of a pack that brings its data up to date
    /// ([`ScriptHost::check_data`](crate::ScriptHost::check_data)).
    StorageUpgrade(StorageUpgradeEvent),
    /// A player typed a command of one script: that script alone hears it
    /// ([`ScriptHost::tell`](crate::ScriptHost::tell)).
    CommandsTyped(CommandsTypedEvent),
    /// A command of one script was not made: that script alone hears it
    /// ([`ScriptHost::tell`](crate::ScriptHost::tell)).
    ServerRefused(ServerRefusedEvent),
    /// A timer of one script is due: the runtime queues it for that script alone.
    TimersFired(TimersFiredEvent),
    ModesChanged(ModesChangedEvent),
    EmotesAsked(EmotesAskedEvent),
    GaugesReached(GaugesReachedEvent),
    StatusesStarted(StatusesStartedEvent),
    StatusesEnded(StatusesEndedEvent),
    HarmsDealt(HarmsDealtEvent),
    HarmsDied(HarmsDiedEvent),
    HarmsRespawned(HarmsRespawnedEvent),
    TimePart(TimePartEvent),
    WeatherChanged(WeatherChangedEvent),
    /// The stacks one script asked for are read: that script alone hears it
    /// ([`ScriptHost::tell`](crate::ScriptHost::tell)).
    ContainersLoaded(ContainersLoadedEvent),
    /// Asked before the action, as [`Self::BlocksBreaking`].
    ContainersPutting(ContainersPuttingEvent),
    ContainersTaking(ContainersTakingEvent),
    ContainersPut(ContainersPutEvent),
    ContainersTaken(ContainersTakenEvent),
    CreaturesUsing(CreaturesUsingEvent),
    CreaturesHarming(CreaturesHarmingEvent),
    CreaturesUsed(CreaturesUsedEvent),
    CreaturesDied(CreaturesDiedEvent),
    /// For the script that asked for the creature alone.
    CreaturesMade(CreaturesMadeEvent),
    CreaturesCame(CreaturesCameEvent),
    CreaturesHarmed(CreaturesHarmedEvent),
    CreaturesDeed(CreaturesDeedEvent),
    ProjectilesMet(ProjectilesMetEvent),
    /// Asked before, as [`Self::BlocksBreaking`].
    ProjectilesStriking(ProjectilesStrikingEvent),
}

/// Whether a script that hears `hook` is asked to change what something gives.
pub(crate) fn changes_gives(hook: Hook) -> bool {
    matches!(hook, Hook::ItemsBlockGives | Hook::ItemsCreatureGives)
}

impl Event {
    /// What it gives, for the scripts to change; `None` for an event that gives nothing.
    pub(crate) fn gives(&mut self) -> Option<&mut Vec<Stack>> {
        match self {
            Self::ItemsBlockGives(giving) => Some(&mut giving.gives),
            Self::ItemsCreatureGives(giving) => Some(&mut giving.gives),
            _ => None,
        }
    }

    /// Where it happened; `None` for what happens nowhere, or to a player wherever it is.
    #[must_use]
    pub fn place(&self) -> Option<Pos> {
        match self {
            Self::BlocksBreaking(event) => Some(event.at),
            Self::BlocksPlacing(event) => Some(event.at),
            Self::BlocksUsing(event) => Some(event.at),
            Self::BlocksBroken(event) => Some(event.at),
            Self::BlocksPlaced(event) => Some(event.at),
            Self::BlocksUsed(event) => Some(event.at),
            Self::BlocksChanged(event) => Some(event.at),
            Self::BlocksNeighborChanged(event) => Some(event.at),
            Self::BlocksSignalled(event) => Some(event.at),
            Self::BlocksMatched(event) => Some(event.at),
            Self::BlocksItemRested(event) => Some(event.at),
            Self::ItemsBlockGives(event) => Some(event.at),
            Self::ItemsCreatureGives(event) => Some(event.at),
            Self::GroundPickingUp(event) => Some(event.at),
            Self::GroundPickedUp(event) => Some(event.at),
            Self::GroundThrown(event) => Some(event.at),
            Self::NetworksChanged(event) => Some(event.at),
            Self::ContainersLoaded(event) => Some(event.at),
            Self::ContainersPutting(event) => Some(event.at),
            Self::ContainersTaking(event) => Some(event.at),
            Self::ContainersPut(event) => Some(event.at),
            Self::ContainersTaken(event) => Some(event.at),
            Self::CreaturesUsing(event) => Some(event.at),
            Self::CreaturesHarming(event) => Some(event.at),
            Self::CreaturesUsed(event) => Some(event.at),
            Self::CreaturesDied(event) => Some(event.at),
            Self::CreaturesMade(event) => Some(event.at),
            Self::CreaturesCame(event) => Some(event.at),
            Self::CreaturesHarmed(event) => Some(event.at),
            Self::CreaturesDeed(event) => Some(event.at),
            Self::ProjectilesMet(event) => Some(event.at),
            Self::ProjectilesStriking(event) => Some(event.at),
            Self::ItemsImproved(event) => event.at,
            Self::ItemsMended(event) => event.at,
            Self::ItemsUsed(event) => event.at,
            Self::ServerRefused(event) => event.at,
            Self::ItemsConsumed(_)
            | Self::ItemsReleased(_)
            | Self::ItemsCrafted(_)
            | Self::ItemsCrafting(_)
            | Self::ItemsDrawing(_)
            | Self::ItemsReleasing(_)
            | Self::ItemsWearing(_)
            | Self::ItemsTakingOff(_)
            | Self::ItemsWorn(_)
            | Self::ItemsTakenOff(_)
            | Self::GroundThrowing(_)
            | Self::PlayersGoing(_)
            | Self::PlayersJoined(_)
            | Self::PlayersLeft(_)
            | Self::PlayersRealmChanged(_)
            | Self::PlayersRealmRefused(_)
            | Self::RealmsOpened(_)
            | Self::RealmsRefused(_)
            | Self::RealmsEmptied(_)
            | Self::RealmsEnded(_)
            | Self::HeldAdded(_)
            | Self::HeldTaken(_)
            | Self::HeldExpired(_)
            | Self::ScreensPressed(_)
            | Self::ModsMessage(_)
            | Self::TransactionsEnded(_)
            | Self::ScreensClosed(_)
            | Self::ScreensEntered(_)
            | Self::StorageUpgrade(_)
            | Self::CommandsTyped(_)
            | Self::TimersFired(_)
            | Self::ModesChanged(_)
            | Self::EmotesAsked(_)
            | Self::GaugesReached(_)
            | Self::StatusesStarted(_)
            | Self::StatusesEnded(_)
            | Self::HarmsDealt(_)
            | Self::HarmsDied(_)
            | Self::HarmsRespawned(_)
            | Self::TimePart(_)
            | Self::WeatherChanged(_) => None,
        }
    }

    /// Whether it is only for the packs that know of other realms than the main one: it happens in one, or is about one.
    #[must_use]
    pub fn is_of_realms(&self) -> bool {
        matches!(
            self,
            Self::PlayersGoing(_)
                | Self::PlayersRealmChanged(_)
                | Self::PlayersRealmRefused(_)
                | Self::RealmsOpened(_)
                | Self::RealmsRefused(_)
                | Self::RealmsEmptied(_)
                | Self::RealmsEnded(_)
        ) || self.place().is_some_and(|at| at.realm.is_some())
    }

    #[must_use]
    pub fn hook(&self) -> Hook {
        match self {
            Self::BlocksBreaking(_) => Hook::BlocksBreaking,
            Self::BlocksPlacing(_) => Hook::BlocksPlacing,
            Self::BlocksUsing(_) => Hook::BlocksUsing,
            Self::BlocksBroken(_) => Hook::BlocksBroken,
            Self::BlocksPlaced(_) => Hook::BlocksPlaced,
            Self::BlocksUsed(_) => Hook::BlocksUsed,
            Self::BlocksChanged(_) => Hook::BlocksChanged,
            Self::BlocksNeighborChanged(_) => Hook::BlocksNeighborChanged,
            Self::BlocksSignalled(_) => Hook::BlocksSignalled,
            Self::BlocksMatched(_) => Hook::BlocksMatched,
            Self::BlocksItemRested(_) => Hook::BlocksItemRested,
            Self::ItemsConsumed(_) => Hook::ItemsConsumed,
            Self::ItemsReleased(_) => Hook::ItemsReleased,
            Self::ItemsCrafted(_) => Hook::ItemsCrafted,
            Self::ItemsImproved(_) => Hook::ItemsImproved,
            Self::ItemsMended(_) => Hook::ItemsMended,
            Self::ItemsBlockGives(_) => Hook::ItemsBlockGives,
            Self::ItemsCreatureGives(_) => Hook::ItemsCreatureGives,
            Self::ItemsUsed(_) => Hook::ItemsUsed,
            Self::ItemsCrafting(_) => Hook::ItemsCrafting,
            Self::ItemsDrawing(_) => Hook::ItemsDrawing,
            Self::ItemsReleasing(_) => Hook::ItemsReleasing,
            Self::ItemsWearing(_) => Hook::ItemsWearing,
            Self::ItemsTakingOff(_) => Hook::ItemsTakingOff,
            Self::ItemsWorn(_) => Hook::ItemsWorn,
            Self::ItemsTakenOff(_) => Hook::ItemsTakenOff,
            Self::GroundPickingUp(_) => Hook::GroundPickingUp,
            Self::GroundThrowing(_) => Hook::GroundThrowing,
            Self::GroundPickedUp(_) => Hook::GroundPickedUp,
            Self::GroundThrown(_) => Hook::GroundThrown,
            Self::PlayersGoing(_) => Hook::PlayersGoing,
            Self::PlayersJoined(_) => Hook::PlayersJoined,
            Self::PlayersLeft(_) => Hook::PlayersLeft,
            Self::PlayersRealmChanged(_) => Hook::PlayersRealmChanged,
            Self::PlayersRealmRefused(_) => Hook::PlayersRealmRefused,
            Self::RealmsOpened(_) => Hook::RealmsOpened,
            Self::RealmsRefused(_) => Hook::RealmsRefused,
            Self::RealmsEmptied(_) => Hook::RealmsEmptied,
            Self::RealmsEnded(_) => Hook::RealmsEnded,
            Self::HeldAdded(_) => Hook::HeldAdded,
            Self::HeldTaken(_) => Hook::HeldTaken,
            Self::HeldExpired(_) => Hook::HeldExpired,
            Self::ScreensPressed(_) => Hook::ScreensPressed,
            Self::ModsMessage(_) => Hook::ModsMessage,
            Self::TransactionsEnded(_) => Hook::TransactionsEnded,
            Self::NetworksChanged(_) => Hook::NetworksChanged,
            Self::StorageUpgrade(_) => Hook::StorageUpgrade,
            Self::ScreensClosed(_) => Hook::ScreensClosed,
            Self::ScreensEntered(_) => Hook::ScreensEntered,
            Self::CommandsTyped(_) => Hook::CommandsTyped,
            Self::ServerRefused(_) => Hook::ServerRefused,
            Self::TimersFired(_) => Hook::TimersFired,
            Self::ModesChanged(_) => Hook::ModesChanged,
            Self::EmotesAsked(_) => Hook::EmotesAsked,
            Self::GaugesReached(_) => Hook::GaugesReached,
            Self::StatusesStarted(_) => Hook::StatusesStarted,
            Self::StatusesEnded(_) => Hook::StatusesEnded,
            Self::HarmsDealt(_) => Hook::HarmsDealt,
            Self::HarmsDied(_) => Hook::HarmsDied,
            Self::HarmsRespawned(_) => Hook::HarmsRespawned,
            Self::TimePart(_) => Hook::TimePart,
            Self::WeatherChanged(_) => Hook::WeatherChanged,
            Self::ContainersLoaded(_) => Hook::ContainersLoaded,
            Self::ContainersPutting(_) => Hook::ContainersPutting,
            Self::ContainersTaking(_) => Hook::ContainersTaking,
            Self::ContainersPut(_) => Hook::ContainersPut,
            Self::ContainersTaken(_) => Hook::ContainersTaken,
            Self::CreaturesUsing(_) => Hook::CreaturesUsing,
            Self::CreaturesHarming(_) => Hook::CreaturesHarming,
            Self::CreaturesUsed(_) => Hook::CreaturesUsed,
            Self::CreaturesDied(_) => Hook::CreaturesDied,
            Self::CreaturesMade(_) => Hook::CreaturesMade,
            Self::CreaturesCame(_) => Hook::CreaturesCame,
            Self::CreaturesHarmed(_) => Hook::CreaturesHarmed,
            Self::CreaturesDeed(_) => Hook::CreaturesDeed,
            Self::ProjectilesMet(_) => Hook::ProjectilesMet,
            Self::ProjectilesStriking(_) => Hook::ProjectilesStriking,
        }
    }
}
