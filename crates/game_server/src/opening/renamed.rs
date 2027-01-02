//! The names that packs gave up ([`Renames`]), written as they are today in the world that opens, before anything of it
//! is read by its name. Once: a world opened again has none of them.

use game_content::renamed::{NameKind, Renames};
use game_persistence::{DbClient, DbError, KeptName, MAX_STACK_DATA_LEN, Rename, Renaming};

use crate::inventory::{StackData, improvement_bytes, improvements_renamed};

/// How many rows of the world of `client` were written otherwise.
pub(super) fn rename(client: &mut DbClient, renames: &Renames) -> Result<u64, DbError> {
    let mut names = Vec::new();
    let mut improvements = Vec::new();
    for (kind, from, to) in renames.iter() {
        let kind = match kind {
            NameKind::Block => KeptName::Fluid,
            NameKind::Item => KeptName::Item,
            NameKind::Creature => KeptName::Creature,
            NameKind::Spawn => KeptName::Spawn,
            NameKind::Gauge => KeptName::Gauge,
            NameKind::CreatureGauge => KeptName::CreatureGauge,
            NameKind::Status => KeptName::Status,
            NameKind::Mode => KeptName::Mode,
            NameKind::Inventory => KeptName::Inventory,
            NameKind::Danger => KeptName::Danger,
            NameKind::Realm => KeptName::Realm,
            // Among what stacks carry, which the database does not read.
            NameKind::Improvement => {
                improvements.extend(improvement_bytes(from));
                continue;
            }
        };
        names.push(Rename {
            kind,
            from: from.to_owned(),
            to: to.to_owned(),
        });
    }
    let mut carried = Vec::new();
    if !improvements.is_empty() {
        carried = client.carrying_blocking(improvements)?;
        carried.retain_mut(|stack| {
            let data = StackData::new(std::mem::take(&mut stack.data));
            let renamed = improvements_renamed(&data, renames);
            // A longer name may not go in what is full already: that stack keeps the one it has.
            let Some(renamed) = renamed.filter(|data| data.bytes().len() <= MAX_STACK_DATA_LEN)
            else {
                return false;
            };
            stack.data = renamed.bytes().to_vec();
            true
        });
    }
    if names.is_empty() && carried.is_empty() {
        return Ok(0);
    }
    client.rename_blocking(Renaming { names, carried })
}

#[cfg(test)]
mod tests;
