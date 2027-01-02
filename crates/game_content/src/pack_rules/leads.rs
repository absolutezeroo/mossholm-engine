//! What is wrong with the realms that the packs' blocks lead to (`leads_to`, ADR 0109), once the realms are read.

use std::collections::BTreeSet;

use crate::ContentError;
use crate::blocks::{Leads, LeadsTo, LoadedPacks};
use crate::realms::PackRealms;

#[cfg(test)]
mod tests;

/// What keeps the blocks of `loaded` from leading where they say, among `realms`.
pub(super) fn unknown_leads(loaded: &LoadedPacks, realms: &PackRealms) -> Vec<ContentError> {
    let mut wrong = BTreeSet::new();
    for (block, states) in &loaded.rules.leads {
        for leads in states.iter().flatten() {
            if let Some(message) = problem(block, leads, realms) {
                // Its states say the same.
                wrong.insert((block, message));
            }
        }
    }
    (wrong.into_iter())
        .map(|(block, message)| ContentError::Realm {
            at: format!("block `{block}`"),
            message: format!("`leads_to`: {message}"),
        })
        .collect()
}

fn problem(block: &str, leads: &Leads, realms: &PackRealms) -> Option<String> {
    let LeadsTo::Realm(name) = &leads.to else {
        return None;
    };
    let pack_of = |name: &str| name.split_once(':').map(|(pack, _)| pack.to_owned());
    let Some(realm) = realms.get(name) else {
        return Some(format!("no pack has the realm `{name}`"));
    };
    match (&realm.ends, leads.whose) {
        (None, None) => None,
        (None, Some(_)) => Some(format!(
            "`{name}` is kept, and the same for all: it takes no `for`"
        )),
        (Some(_), None) => Some(format!(
            "`{name}` is made on demand: say `for: player` or `for: everyone`, or let a script open it"
        )),
        // By such a block a player has one made, which its own pack alone may.
        (Some(_), Some(_)) if pack_of(block) != pack_of(name) => {
            Some(format!("`{name}` is made on demand, by its own pack alone"))
        }
        (Some(_), Some(_)) => None,
    }
}
