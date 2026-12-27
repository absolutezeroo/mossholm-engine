//! What one script knows of the others (ADR 0050): which run, and what their packs publish. A
//! script never runs inside another: what it asks of one is a message, heard by the next run.

use std::collections::{BTreeMap, BTreeSet};

/// What the keys every script may read begin with.
pub(crate) const PUBLIC: &str = "public:";

/// The pack of the script `name`, `pack:script`.
pub(crate) fn pack_of(name: &str) -> &str {
    name.split_once(':').map_or(name, |(pack, _)| pack)
}

#[derive(Clone, Default, Debug)]
pub(crate) struct Others {
    /// The scripts that are loaded and not stopped.
    pub(crate) running: BTreeSet<String>,
    /// What each pack keeps under a public key, as last kept by an event that ended well.
    published: BTreeMap<String, BTreeMap<String, Vec<u8>>>,
}

impl Others {
    pub(crate) fn published(&self, pack: &str, key: &str) -> Option<&Vec<u8>> {
        self.published.get(pack)?.get(key)
    }

    /// `pack` keeps `value` under the public `key` from now on, `None` for nothing.
    pub(crate) fn publish(&mut self, pack: &str, key: String, value: Option<Vec<u8>>) {
        let kept = self.published.entry(pack.to_owned()).or_default();
        match value {
            Some(value) => kept.insert(key, value),
            None => kept.remove(&key),
        };
    }
}
