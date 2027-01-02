//! What becomes of a script that fails (ADR 0104): it loses the event it failed on. One whose instance is lost is
//! loaded again off the tick ([`LoadAgain`]), unless it decides what players do. One that goes on failing is stopped.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use crate::bindings::{Hook, ModPre};
use crate::limits::Limits;
use crate::script::{Script, ScriptWorld, State};

/// Whether a script that hears `hook` is asked before something is done, and may refuse it.
pub(crate) fn decides(hook: Hook) -> bool {
    matches!(
        hook,
        Hook::BlocksBreaking
            | Hook::BlocksPlacing
            | Hook::BlocksUsing
            | Hook::ContainersPutting
            | Hook::ContainersTaking
            | Hook::ItemsCrafting
            | Hook::ItemsWearing
            | Hook::ItemsTakingOff
            | Hook::ItemsDrawing
            | Hook::ItemsReleasing
            | Hook::GroundPickingUp
            | Hook::GroundThrowing
            | Hook::CreaturesUsing
            | Hook::CreaturesHarming
            | Hook::ProjectilesStriking
            | Hook::PlayersGoing
    )
}

/// When a script failed lately, in seconds of the world: the events of one second count once, or a crowd doing one
/// thing at once would stop a script that is wrong about that thing alone.
#[derive(Debug, Default)]
pub(crate) struct Faults(VecDeque<u64>);

impl Faults {
    /// Counts a failure at the tick `now`, `rate` of them making a second: whether that is one too many.
    pub(crate) fn count(&mut self, limits: &Limits, now: u64, rate: u32) -> bool {
        let second = u64::from(rate.max(1));
        let window = u64::from(limits.failure_seconds).saturating_mul(second);
        while self
            .0
            .front()
            .is_some_and(|&first| now.saturating_sub(first) >= window)
        {
            self.0.pop_front();
        }
        if self
            .0
            .back()
            .is_none_or(|&last| now.saturating_sub(last) >= second)
        {
            self.0.push_back(now);
        }
        self.0.len() >= usize::try_from(most(limits)).unwrap_or(usize::MAX)
    }
}

/// The seconds that fail before a script is stopped: 1 for the first failure. No more of them fail than there are, so
/// that a script that never stops failing is always stopped.
pub(crate) fn most(limits: &Limits) -> u32 {
    limits.failures.min(limits.failure_seconds).max(1)
}

/// A script to be loaded again from its source: a bounded piece of work that is never done in a tick. It holds
/// nothing of the world.
pub struct LoadAgain<W: 'static> {
    pub(crate) pre: ModPre<State<W>>,
    pub(crate) limits: Limits,
    pub(crate) name: String,
    pub(crate) source: Arc<str>,
    pub(crate) allowed: Vec<String>,
    /// Its pack knows of other realms than the main one.
    pub(crate) realms: bool,
    /// Which one it is: the answer to another is not waited for any more.
    pub(crate) number: u64,
}

/// What came of a [`LoadAgain`], for [`ScriptHost::loaded_again`](crate::ScriptHost::loaded_again).
pub struct LoadedAgain<W: 'static> {
    pub(crate) name: String,
    pub(crate) number: u64,
    /// The script and what it wrote to the log, or why it does not load.
    pub(crate) loaded: Result<(Script<W>, Vec<String>), String>,
}

impl<W: 'static> LoadedAgain<W> {
    /// The script it is.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl<W: ScriptWorld> LoadAgain<W> {
    /// Loads it, within the bounds of any loading.
    #[must_use]
    pub fn run(self) -> LoadedAgain<W> {
        let loaded = catch_unwind(AssertUnwindSafe(|| {
            Script::load(
                &self.pre,
                &self.limits,
                &self.name,
                &self.source,
                (&self.allowed, self.realms),
            )
        }))
        .unwrap_or_else(|_| Err("the runtime failed".to_owned()));
        LoadedAgain {
            name: self.name,
            number: self.number,
            loaded,
        }
    }
}
