//! A script's timers (ADR 0050): started under a name, heard once when due, saved with the
//! world. Only the due ones are ever looked at (INV-30). What an event changes is undone if it
//! fails, so a timer whose handler failed is still there when the script is loaded again.

use std::collections::{BTreeMap, BTreeSet};

use crate::limits::Limits;

/// The bytes of the value a timer carries: enough for a cell and a few names.
pub(crate) const MAX_TIMER_VALUE: usize = 1024;
/// The longest a timer waits, in seconds: about thirty years.
pub(crate) const MAX_SECONDS: f64 = 1.0e9;
/// The times that the wait of a timer that fails again and again is doubled: 64 seconds.
const MOST_DOUBLED: u32 = 6;

#[derive(Clone, Debug)]
struct Timer {
    /// The world tick it is due at.
    due: u64,
    /// The tick it may be heard from: later than `due` for one whose handler failed.
    from: u64,
    /// How many times in a row its handler failed.
    failed: u32,
    value: Option<Vec<u8>>,
}

/// The timers of one script.
#[derive(Debug, Default)]
pub(crate) struct Timers {
    entries: BTreeMap<String, Timer>,
    /// Those not queued to be heard yet, the soonest first.
    waiting: BTreeSet<(u64, String)>,
    /// Those queued to be heard.
    queued: BTreeSet<String>,
    /// Events still queued, by name, of timers stopped or started again since: not heard.
    stale: BTreeMap<String, u32>,
    /// Bytes set since the tick began: what the server writes to disk.
    written: usize,
    /// What the event running changed: each name with what it held before.
    before: Vec<(String, Option<Timer>)>,
    /// Names changed since the server last took them.
    changed: BTreeSet<String>,
}

impl Timers {
    /// Puts `timer` under `name`, to be queued when due: what was there before.
    fn put(&mut self, name: &str, timer: Option<Timer>) -> Option<Timer> {
        let from = timer.as_ref().map(|timer| timer.from);
        let before = match timer {
            Some(timer) => self.entries.insert(name.to_owned(), timer),
            None => self.entries.remove(name),
        };
        if let Some(before) = &before {
            self.waiting.remove(&(before.from, name.to_owned()));
        }
        // Its queued event is of what it was: the next of that name is another's.
        if self.queued.remove(name) {
            *self.stale.entry(name.to_owned()).or_default() += 1;
        }
        if let Some(from) = from {
            self.waiting.insert((from, name.to_owned()));
        }
        before
    }

    /// Forgets what was queued: every timer may be queued again. For the script loaded anew.
    pub(crate) fn unqueue(&mut self) {
        self.queued.clear();
        self.stale.clear();
        self.waiting = (self.entries.iter())
            .map(|(name, timer)| (timer.from, name.clone()))
            .collect();
    }

    /// Takes a saved timer, at start-up: the tick it is due at, then its value. What is not
    /// that is left out.
    pub(crate) fn restore(&mut self, name: &str, saved: &[u8]) {
        let Some((due, value)) = saved.split_first_chunk::<8>() else {
            return;
        };
        let due = u64::from_le_bytes(*due);
        let value = (!value.is_empty()).then(|| value.to_vec());
        let from = due;
        let failed = 0;
        self.put(
            name,
            Some(Timer {
                due,
                from,
                failed,
                value,
            }),
        );
    }

    /// Starts the timer `name`, or starts it again. `false`, with nothing changed, when the
    /// script has as many as it may or the value is too large.
    pub(crate) fn start(
        &mut self,
        limits: &Limits,
        name: String,
        due: u64,
        value: Option<Vec<u8>>,
    ) -> bool {
        let length = value.as_ref().map_or(0, Vec::len);
        let cost = name.len() + length + size_of::<u64>();
        // Too much to carry, or too much set in this tick.
        let large = length > MAX_TIMER_VALUE
            || self.written.saturating_add(cost) > limits.storage_tick_bytes;
        let full = !self.entries.contains_key(&name) && self.entries.len() >= limits.timers;
        if large || full {
            return false;
        }
        self.written += cost;
        let from = due;
        let failed = 0;
        let before = self.put(
            &name,
            Some(Timer {
                due,
                from,
                failed,
                value,
            }),
        );
        self.before.push((name, before));
        true
    }

    /// Whether there was a timer `name` to stop.
    pub(crate) fn stop(&mut self, name: &str) -> bool {
        let before = self.put(name, None);
        let was = before.is_some();
        if was {
            self.before.push((name.to_owned(), before));
        }
        was
    }

    /// A new tick: it may set as many bytes again.
    pub(crate) fn tick(&mut self) {
        self.written = 0;
    }

    /// The tick the timer `name` is due at.
    pub(crate) fn due(&self, name: &str) -> Option<u64> {
        self.entries.get(name).map(|timer| timer.due)
    }

    /// Whether a timer is due at `now` and not queued yet.
    pub(crate) fn has_due(&self, now: u64) -> bool {
        self.waiting.first().is_some_and(|&(due, _)| due <= now)
    }

    /// The soonest timer due at `now`, to be queued: it stays until its handler runs.
    pub(crate) fn pop_due(&mut self, now: u64) -> Option<(String, Option<Vec<u8>>)> {
        if !self.has_due(now) {
            return None;
        }
        let (_, name) = self.waiting.pop_first()?;
        let value = self.entries.get(&name)?.value.clone();
        self.queued.insert(name.clone());
        Some((name, value))
    }

    /// Has the timer `name`, whose handler failed at the tick `now`, wait: a `second` of ticks, then twice as long
    /// each time it fails again, a minute or so at most. Heard again sooner, the one timer its script cannot digest
    /// would stop it, and once more after each reload. What is saved of it is the same.
    pub(crate) fn put_off(&mut self, name: &str, now: u64, second: u64) {
        let Some(timer) = self.entries.get_mut(name) else {
            return;
        };
        if self.waiting.remove(&(timer.from, name.to_owned())) {
            let wait = second.saturating_mul(1 << timer.failed.min(MOST_DOUBLED));
            timer.failed = timer.failed.saturating_add(1);
            timer.from = now.saturating_add(wait);
            self.waiting.insert((timer.from, name.to_owned()));
        }
    }

    /// Ends the queued timer `name` as its handler is about to run. `false` if it was stopped
    /// or started again since it was queued: it is not heard.
    pub(crate) fn fire(&mut self, name: &str) -> bool {
        if let Some(older) = self.stale.get_mut(name) {
            *older -= 1;
            if *older == 0 {
                self.stale.remove(name);
            }
            return false;
        }
        let heard = self.queued.remove(name);
        if heard {
            self.stop(name);
        }
        heard
    }

    /// The event ended well: what it changed stays.
    pub(crate) fn keep(&mut self) {
        self.changed
            .extend(self.before.drain(..).map(|(name, _)| name));
    }

    /// Where what changes from here on begins, for [`Self::undo_to`].
    pub(crate) fn mark(&self) -> usize {
        self.before.len()
    }

    /// Takes back what changed since `mark`, and keeps what changed before it.
    pub(crate) fn undo_to(&mut self, mark: usize) {
        while self.before.len() > mark
            && let Some((name, timer)) = self.before.pop()
        {
            self.put(&name, timer);
        }
        self.keep();
    }

    /// The event failed: all it changed is as before.
    pub(crate) fn undo(&mut self) {
        while let Some((name, timer)) = self.before.pop() {
            self.put(&name, timer);
        }
    }

    /// Gives `save` each timer that changed since the last time, once, as it is now: as it is
    /// saved, or `None` if it is gone.
    pub(crate) fn take_changes(&mut self, mut save: impl FnMut(&str, Option<Vec<u8>>)) {
        for name in std::mem::take(&mut self.changed) {
            let saved = self.entries.get(&name).map(|timer| {
                let mut saved = timer.due.to_le_bytes().to_vec();
                saved.extend_from_slice(timer.value.as_deref().unwrap_or_default());
                saved
            });
            save(&name, saved);
        }
    }
}
