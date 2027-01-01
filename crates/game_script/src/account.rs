//! What the commands asked count for against a quota a tick (ADR 0104). An event is made whole, so that it may go past
//! the quota: what is past it is owed, and the next ticks pay it before anything else is asked.

use crate::bindings::Hook;
use crate::event::changes_gives;

/// Commands counted, each for what it costs.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Account {
    /// What is not paid yet. Only the tick's own, or a debt of those before it.
    spent: usize,
}

impl Account {
    /// Whether more may be asked, for `quota` a tick.
    pub(crate) fn is_open(self, quota: usize) -> bool {
        // No quota at all would close it for ever.
        self.spent < quota.max(1)
    }

    pub(crate) fn spend(&mut self, cost: usize) {
        self.spent = self.spent.saturating_add(cost);
    }

    /// A tick ends: it paid for `quota` of it.
    fn pay(&mut self, quota: usize) {
        self.spent = self.spent.saturating_sub(quota.max(1));
    }
}

/// What a script is asked about before it is done: each kind is counted apart from the others, in steps and in
/// commands, and from the events it hears afterwards.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Asking {
    /// What players do to blocks, containers and what they wear: the noise of a script's events never closes what it
    /// protects.
    Players,
    /// What they do to creatures: one blow asks about several, and must not leave the rest without a judge.
    Creatures,
    /// The stacks they walk over: a heap underfoot asks about many at each tick.
    Stacks,
    /// What blocks and creatures give: a thousand that fall at once take nothing from what players do.
    Gives,
    /// Whom what flies comes to: a volley among a crowd asks about many, long after anybody did anything.
    Flights,
}

impl Asking {
    pub(crate) const ALL: [Self; 5] = [
        Self::Players,
        Self::Creatures,
        Self::Stacks,
        Self::Gives,
        Self::Flights,
    ];

    /// The kind of `hook`, which must be a question.
    pub(crate) fn of(hook: Hook) -> Self {
        match hook {
            Hook::CreaturesUsing | Hook::CreaturesHarming => Self::Creatures,
            Hook::GroundPickingUp => Self::Stacks,
            Hook::ProjectilesStriking => Self::Flights,
            hook if changes_gives(hook) => Self::Gives,
            _ => Self::Players,
        }
    }
}

/// The accounts of a pack, or of all of them together.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Accounts {
    pub events: Account,
    players: Account,
    creatures: Account,
    stacks: Account,
    gives: Account,
    flights: Account,
}

impl Accounts {
    /// What scripts asked beside their answers about `asking`.
    pub(crate) fn beside(&self, asking: Asking) -> Account {
        match asking {
            Asking::Players => self.players,
            Asking::Creatures => self.creatures,
            Asking::Stacks => self.stacks,
            Asking::Gives => self.gives,
            Asking::Flights => self.flights,
        }
    }

    fn beside_mut(&mut self, asking: Asking) -> &mut Account {
        match asking {
            Asking::Players => &mut self.players,
            Asking::Creatures => &mut self.creatures,
            Asking::Stacks => &mut self.stacks,
            Asking::Gives => &mut self.gives,
            Asking::Flights => &mut self.flights,
        }
    }

    /// Counts `cost` more of it.
    pub(crate) fn spend_beside(&mut self, asking: Asking, cost: usize) {
        self.beside_mut(asking).spend(cost);
    }

    /// A tick ends: the events pay `quota`, and what was asked about each kind what `beside` says of it.
    pub(crate) fn pay(&mut self, quota: usize, beside: impl Fn(Asking) -> usize) {
        self.events.pay(quota);
        for asking in Asking::ALL {
            self.beside_mut(asking).pay(beside(asking));
        }
    }

    /// Whether a tick has something left to pay.
    pub(crate) fn owes(self) -> bool {
        let asked = |asking| self.beside(asking).spent > 0;
        self.events.spent > 0 || Asking::ALL.into_iter().any(asked)
    }
}
