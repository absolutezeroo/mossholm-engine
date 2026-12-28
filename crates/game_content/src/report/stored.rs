//! What the states of an old report come to under a new one, read as a world that opens reads its stored
//! keys ([`read_value`]), and what of them is not the same any more: one line for each kind of difference,
//! with how many states it touches and the first of them.

use std::collections::BTreeMap;

use game_voxel::registry::{PropertyAlias, StateKey, ValueAlias};

use super::compare::Change;
use super::{StateReport, TypeReport};
use crate::blocks::{HowResolved, read_value};

/// A state of an old report and the one its stored key names now.
struct Stored<'a> {
    old: &'a StateReport,
    new: &'a StateReport,
    /// Whether the key keeps every value it has, under another name perhaps.
    whole: bool,
}

/// Each state of `old` with the state of `new` that its key names now.
fn resolved<'a>(old: &'a TypeReport, new: &'a TypeReport) -> Vec<Stored<'a>> {
    let by_key: BTreeMap<&str, &StateReport> = (new.state_details.iter())
        .map(|state| (state.key.as_str(), state))
        .collect();
    let property_aliases: Vec<PropertyAlias> = (new.property_aliases.iter())
        .map(|alias| PropertyAlias {
            from: alias.from.clone(),
            to: alias.to.clone(),
        })
        .collect();
    let value_aliases: Vec<ValueAlias> = (new.value_aliases.iter())
        .map(|alias| ValueAlias {
            property: alias.property.clone(),
            from: alias.from.clone(),
            to: alias.to.clone(),
        })
        .collect();
    let mut found = Vec::new();
    for state in &old.state_details {
        // A report edited by hand may hold anything.
        let Ok(key) = StateKey::parse(&state.key) else {
            continue;
        };
        let mut read = 0;
        let mut whole = true;
        let mut values = Vec::new();
        for property in &new.properties {
            let value = read_value(
                &key,
                (&property.name, &property.values),
                &property_aliases,
                &value_aliases,
            );
            read += usize::from(value.written_as.is_some());
            whole &= value.how.iter().all(|how| {
                matches!(
                    how,
                    HowResolved::PropertyAlias { .. } | HowResolved::DefaultFilled(_)
                )
            });
            let value = value.value.unwrap_or_else(|| property.default.clone());
            values.push(format!("{}={value}", property.name));
        }
        // Each property reads one of the key's at most, and no two the same one: what is over is dropped.
        whole &= read == key.properties().len();
        let named = if values.is_empty() {
            new.name.clone()
        } else {
            format!("{}[{}]", new.name, values.join(","))
        };
        if let Some(&now) = by_key.get(named.as_str()) {
            found.push(Stored {
                old: state,
                new: now,
                whole,
            });
        }
    }
    found
}

/// What the blocks placed in a state of `old` are no more, now that `new` is their type; `block` is what the
/// changes call it.
pub(super) fn compare_states(
    old: &TypeReport,
    new: &TypeReport,
    block: &str,
    changes: &mut Vec<Change>,
) {
    let stored = resolved(old, new);
    let differing = |same: &dyn Fn(&Stored<'_>) -> bool| -> (usize, String) {
        let mut others = (stored.iter()).filter(|state| !same(state));
        let first = others.next().map(|state| state.old.key.clone());
        let states = usize::from(first.is_some()) + others.count();
        (states, first.unwrap_or_default())
    };
    let block = || block.to_owned();
    let mut reached: BTreeMap<&str, usize> = BTreeMap::new();
    for state in &stored {
        *reached.entry(&state.new.key).or_default() += 1;
    }
    let shared = |state: &&Stored<'_>| {
        !state.whole
            && reached
                .get(state.new.key.as_str())
                .is_some_and(|&by| by > 1)
    };
    let merged = stored.len() - reached.len();
    if merged > 0
        && let Some(first) = stored.iter().find(shared)
    {
        changes.push(Change::StatesMerged {
            block: block(),
            states: merged,
            first: first.old.key.clone(),
            into: first.new.key.clone(),
        });
    }
    let (states, first) = differing(&|state| state.old.collision == state.new.collision);
    if states > 0 {
        changes.push(Change::CollisionChanged {
            block: block(),
            states,
            first,
        });
    }
    if differing(&|state| state.old.shapes == state.new.shapes).0 > 0 {
        changes.push(Change::ShapesChanged { block: block() });
    }
    // One that became another state is placed or not as that one is: no change of the pack's.
    let (states, _) = differing(&|state| !state.whole || state.old.flags == state.new.flags);
    if states > 0 {
        changes.push(Change::FlagsChanged {
            block: block(),
            states,
        });
    }
    let (states, _) =
        differing(&|Stored { old, new, .. }| (old.emits, old.dampens) == (new.emits, new.dampens));
    if states > 0 {
        changes.push(Change::LightChanged {
            block: block(),
            states,
        });
    }
    let (states, _) = differing(&|Stored { old, new, .. }| {
        (old.surface, old.climb, &old.motion) == (new.surface, new.climb, &new.motion)
    });
    if states > 0 {
        changes.push(Change::SurfaceChanged {
            block: block(),
            states,
        });
    }
}
