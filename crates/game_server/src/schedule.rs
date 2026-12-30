//! The stages of a server tick in `Update`, in order: every `Update` system of the server goes in
//! one [`ServerSet`], so the order between stages is written once, here: a system is ordered
//! against what runs in another stage by its stage alone, never by naming that stage's systems.
//!
//! Inside a stage, systems that touch the same data are still ordered (`chain`, `before`,
//! `after`) by the module that adds them, naming another module's system of the same stage when
//! needed, or by its [`Step`] when that module is above it; `tests/schedule.rs` fails on any pair left to the
//! executor. A test app that adds a
//! single plugin adds [`plugin`] too, or its stages run in no order. The other schedules (`PreUpdate`, `PostUpdate`, `FinalSave`, the metrics' marks)
//! keep their own explicit orders.

use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;

/// A stage of the server tick in `Update`, run in declaration order (after `FixedMain`'s
/// simulation step, before `PostUpdate`'s saves and lightyear's sends).
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ServerSet {
    /// The stopping frame's work (`shutdown::stop_server`, only when `Stopping` is added).
    Stop,
    /// The chunks acquired off the tick enter the world (`world::collect_generated`): this
    /// tick's joins, edits and sends see them.
    Arrive,
    /// Links admitted and players spawned and placed (pre-game, joins, placement), then the
    /// rights whose grants ended computed again, before anything judges an intent with them.
    Join,
    /// The clients' intents read (`intents`): acks, view distance and looks recorded, command
    /// lines and edit requests queued; then the edit requests applied, settled, journaled and
    /// sent (`edit::systems`).
    Intents,
    /// Commands run, then what follows from changed rights (abilities, command names, looks),
    /// and the LAN reaper.
    Commands,
    /// What the clients are sent this tick: open-sky changes, then the chunk streams.
    Send,
    /// Generation started for what the streams want, then the far view's surface and tiles.
    Generate,
    /// Idle chunks unloaded (`world::unload_idle_chunks`), last: everything above has used them.
    Unload,
}

impl ServerSet {
    /// Every stage, in order (`tests/schedule.rs` checks every `Update` system of the server is
    /// in one of these: a stage missing here fails it).
    pub const ALL: [Self; 8] = [
        Self::Stop,
        Self::Arrive,
        Self::Join,
        Self::Intents,
        Self::Commands,
        Self::Send,
        Self::Generate,
        Self::Unload,
    ];
}

/// What a stage does that systems of other domains come after or before. Each is one system, put in it by the
/// domain that has it: who only needs the order names the step, not that domain.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Step {
    /// The intents of every link with a player are read (stage [`ServerSet::Intents`]).
    ReadIntents,
    /// The commands run (stage [`ServerSet::Commands`]).
    RunCommands,
    /// The players' abilities follow the rights and the modes, after every change of a tick (stage
    /// [`ServerSet::Commands`]).
    FollowRights,
    /// The clients are told the weather (stage [`ServerSet::Send`]).
    TellWeather,
    /// They are told whether players harm one another (stage [`ServerSet::Send`]).
    TellPlayersHarm,
    /// The chunks are sent, last on their channel (stage [`ServerSet::Send`]).
    SendChunks,
    /// The players still there are saved as the server stops (schedule [`FinalSave`]).
    SavePlayersOnStop,
}

/// Runs last in every server tick, after `Last`: the metrics put it there, and measure the tick in it
/// (`ServerMetrics` is up to date after `end_tick`).
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TickEnd;

/// Present from the stop request on: the server is saving and closing.
#[derive(Resource, Debug)]
pub struct Stopping;

/// Present once the final save is answered: the time left goes to the explored chunks that still
/// wait for their first save (`shutdown::save_explored`).
#[derive(Resource, Debug)]
pub(crate) struct SavingExplored;

/// Run condition of everything that changes the world or lets players in: false while
/// [`Stopping`].
pub fn running(stopping: Option<Res<'_, Stopping>>) -> bool {
    stopping.is_none()
}

/// Run once when the server stops, after the last tick, with full `World` access: each
/// persistence owner adds a system that queues what it still holds (`try_send` on
/// `WorldDatabase`). The barrier is queued after it. The players are already gone then
/// (lightyear despawned them with their links in the first stopping frame): their state is
/// queued on `Disconnected`, or in `stop_server` before the `Stop`.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FinalSave;

pub(crate) fn plugin(app: &mut App) {
    app.configure_sets(
        Update,
        (
            ServerSet::Stop,
            ServerSet::Arrive,
            ServerSet::Join,
            ServerSet::Intents,
            ServerSet::Commands,
            ServerSet::Send,
            ServerSet::Generate,
            ServerSet::Unload,
        )
            .chain(),
    );
}
