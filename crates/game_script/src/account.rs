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

/// The accounts of a pack, or of all of them together. What scripts ask as an action is decided is counted apart: the
/// events of a noisy script never close what it protects. So is what they ask as blocks and creatures give: a thousand
/// that fall at once take nothing from what players do.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Accounts {
    pub events: Account,
    pub decisions: Account,
    pub gives: Account,
}

impl Accounts {
    /// Where a script asked about `hook` before it is done counts what it asks beside its answer.
    pub(crate) fn asked_before(&mut self, hook: Hook) -> &mut Account {
        if changes_gives(hook) {
            &mut self.gives
        } else {
            &mut self.decisions
        }
    }

    /// Each pays its quota at the end of a tick.
    pub(crate) fn pay(&mut self, quota: usize) {
        for account in [&mut self.events, &mut self.decisions, &mut self.gives] {
            account.pay(quota);
        }
    }

    /// Whether a tick has something left to pay.
    pub(crate) fn owes(self) -> bool {
        let accounts = [self.events, self.decisions, self.gives];
        accounts.iter().any(|account| account.spent > 0)
    }
}
