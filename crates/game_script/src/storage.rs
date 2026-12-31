//! What the mods keep (ADR 0050): one store a pack, read and written by that pack's scripts
//! alone, its bytes never read here. What an event changes is undone if it fails, and what
//! changed is handed to the server to save.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use crate::account::Accounts;
use crate::limits::Limits;
use crate::mods::PUBLIC;

/// The bytes of a key, and of a value as the guest writes it.
pub(crate) const MAX_KEY: usize = 256;
pub(crate) const MAX_VALUE: usize = 16 * 1024;

/// A key that begins so is the engine's: no script reads or writes it.
pub(crate) const RESERVED: char = '\u{1f}';
/// The key of the version of a pack's data, four bytes, the low one first.
const DATA_VERSION: &str = "\u{1f}data";
/// The keys `storage.keys` gives at once.
const KEYS_AT_ONCE: usize = 256;

/// Which of the things a pack keeps a value is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// What `storage` keeps.
    Storage,
    /// A timer: its key names its script and it.
    Timers,
}

/// A key whose value changed, for the server to save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub pack: String,
    pub space: Space,
    pub key: String,
    /// `None`: the key is forgotten.
    pub value: Option<Vec<u8>>,
}

/// What one pack keeps.
#[derive(Debug, Default)]
pub(crate) struct Pack {
    entries: BTreeMap<String, Vec<u8>>,
    /// Bytes of the keys and values kept.
    bytes: usize,
    /// Bytes set since the tick began.
    written: usize,
    /// What the event running changed: each key with what it held before.
    before: Vec<(String, Option<Vec<u8>>)>,
    /// Keys changed since the server last took them.
    changed: BTreeSet<String>,
    /// Public keys changed since the other scripts were last shown them.
    unpublished: BTreeSet<String>,
    /// Its data waits to be brought to the pack's version: nothing else of the pack runs.
    pub(crate) upgrading: bool,
    /// What its scripts asked, all of them together.
    pub(crate) accounts: Accounts,
    /// Ticks in a row in which it had something to hear and no turn: who waited longest goes first.
    pub(crate) missed: u32,
    /// Whether it had one in the tick being run.
    pub(crate) heard: bool,
}

impl Pack {
    /// Puts `value` under `key`, whatever the bounds say: what it held before.
    fn put(&mut self, key: &str, value: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let added = value.as_ref().map_or(0, |value| key.len() + value.len());
        let before = match value {
            Some(value) => self.entries.insert(key.to_owned(), value),
            None => self.entries.remove(key),
        };
        let removed = before.as_ref().map_or(0, |value| key.len() + value.len());
        self.bytes = self.bytes + added - removed;
        before
    }

    /// Takes what was saved of this pack, at start-up: no bound refuses it, a lower one only
    /// keeps it from growing.
    pub(crate) fn restore(&mut self, key: &str, value: Vec<u8>) {
        self.put(key, Some(value));
        if key.starts_with(PUBLIC) {
            self.unpublished.insert(key.to_owned());
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Vec<u8>> {
        self.entries.get(key)
    }

    /// The keys and bytes of the scripts' own: the version is the engine's.
    pub(crate) fn own(&self) -> (usize, usize) {
        let version = self.entries.get(DATA_VERSION);
        let bytes = version.map_or(0, |value| DATA_VERSION.len() + value.len());
        (
            self.entries.len() - usize::from(version.is_some()),
            self.bytes - bytes,
        )
    }

    /// The version the data was brought to, 0 for data that says none; `None` when what is
    /// saved is not a version.
    pub(crate) fn data_version(&self) -> Option<u32> {
        let Some(saved) = self.entries.get(DATA_VERSION) else {
            return Some(0);
        };
        <[u8; 4]>::try_from(saved.as_slice())
            .ok()
            .map(u32::from_le_bytes)
    }

    /// Says the data is of `version`, which stays or is undone with what the event changes.
    pub(crate) fn stamp(&mut self, version: u32) {
        let value = Some(version.to_le_bytes().to_vec());
        let before = self.put(DATA_VERSION, value);
        self.before.push((DATA_VERSION.to_owned(), before));
    }

    /// The scripts' keys that begin with `prefix` and come after `after`, the first of them.
    pub(crate) fn keys(&self, prefix: &str, after: Option<&str>) -> Vec<String> {
        let from = match after {
            Some(after) if after >= prefix => Bound::Excluded(after),
            _ => Bound::Included(prefix),
        };
        (self.entries.range::<str, _>((from, Bound::Unbounded)))
            .map(|(key, _)| key)
            .take_while(|key| key.starts_with(prefix))
            .filter(|key| !key.starts_with(RESERVED))
            .take(KEYS_AT_ONCE)
            .cloned()
            .collect()
    }

    /// Forgets every key of the scripts' own, not the version of the data: how many. No event undoes it.
    pub(crate) fn clear(&mut self) -> usize {
        let keys = self.entries.keys();
        let own = keys.filter(|key| !key.starts_with(RESERVED)).cloned();
        let own: Vec<String> = own.collect();
        let cleared = own.len();
        for key in own {
            self.put(&key, None);
            if key.starts_with(PUBLIC) {
                self.unpublished.insert(key.clone());
            }
            self.changed.insert(key);
        }
        cleared
    }

    /// Whether some change waits to be handed to the server.
    pub(crate) fn has_changes(&self) -> bool {
        !self.changed.is_empty()
    }

    /// A new tick: it may set as many bytes again.
    pub(crate) fn tick(&mut self) {
        self.written = 0;
    }

    /// Marks every public key as not yet shown: for a pack handed to a new runtime.
    pub(crate) fn republish(&mut self) {
        let public = self.entries.keys().filter(|key| key.starts_with(PUBLIC));
        self.unpublished.extend(public.cloned());
    }

    /// The public keys changed by events that ended well since the last time, each as it is
    /// now.
    pub(crate) fn take_published(&mut self) -> Vec<(String, Option<Vec<u8>>)> {
        std::mem::take(&mut self.unpublished)
            .into_iter()
            .map(|key| {
                let value = self.entries.get(&key).cloned();
                (key, value)
            })
            .collect()
    }

    /// Counts `bytes` against what the pack may set in a tick: `false` when that is past it.
    pub(crate) fn spend(&mut self, limits: &Limits, bytes: usize) -> bool {
        let fits = self.written.saturating_add(bytes) <= limits.storage_tick_bytes;
        if fits {
            self.written += bytes;
        }
        fits
    }

    /// Keeps `value` under `key`, `None` to forget it. `false`, with nothing changed, when
    /// there is no room for it or too much was set in this tick.
    pub(crate) fn set(&mut self, limits: &Limits, key: String, value: Option<Vec<u8>>) -> bool {
        let old = self.entries.get(&key);
        // What is already so is no write.
        if old == value.as_ref() {
            return true;
        }
        let length = value.as_ref().map_or(0, Vec::len);
        if value.is_some() {
            let removed = old.map_or(0, |old| key.len() + old.len());
            let added = key.len() + length;
            let (keys, bytes) = self.own();
            let full = added > removed && bytes - removed + added > limits.storage_bytes;
            if full || (old.is_none() && keys >= limits.storage_keys) {
                return false;
            }
        }
        let cost = key.len() + length;
        if self.written.saturating_add(cost) > limits.storage_tick_bytes {
            return false;
        }
        self.written += cost;
        let before = self.put(&key, value);
        self.before.push((key, before));
        true
    }

    /// The event ended well: what it changed stays.
    pub(crate) fn keep(&mut self) {
        for (key, _) in self.before.drain(..) {
            if key.starts_with(PUBLIC) {
                self.unpublished.insert(key.clone());
            }
            self.changed.insert(key);
        }
    }

    /// The event failed: all it changed is as before.
    pub(crate) fn undo(&mut self) {
        while let Some((key, value)) = self.before.pop() {
            self.put(&key, value);
        }
    }

    /// Adds to `into` what changed since the last time, each key once, as it is now.
    pub(crate) fn take_changes(&mut self, pack: &str, into: &mut Vec<Change>) {
        for key in std::mem::take(&mut self.changed) {
            into.push(Change {
                pack: pack.to_owned(),
                space: Space::Storage,
                value: self.entries.get(&key).cloned(),
                key,
            });
        }
    }
}
