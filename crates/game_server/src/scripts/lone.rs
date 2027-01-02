//! The blocks that are for the main realm alone: those whose script is of a pack that does not say `realms: true`. Such a script hears
//! nothing of another realm, so a block there would do none of what it is for (a lock would lock nothing): no player places one, no script
//! sets one. A flat layer of one is refused as the packs are loaded (`game_content::realms`).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::Resource;
use game_persistence::RealmId;
use game_voxel::{BlockId, BlockRegistry};

use super::PackScript;
use crate::mechanisms::BlockScripts;

/// What a player who places one elsewhere is told.
pub(super) const TOLD: &str =
    "This block would do nothing here: its mod only knows the main world.";
/// Why a script does not set one there.
pub(super) const NOT_SET: &str =
    "the script of that block knows the main realm alone: its pack does not say `realms: true`";

/// Every state of those blocks, one set shared with the judge: the scripts loaded again may be of packs that say otherwise
/// ([`Self::set`]).
#[derive(Resource, Clone, Default, Debug)]
pub(super) struct MainAlone(Arc<Mutex<BTreeSet<BlockId>>>);

impl MainAlone {
    /// From now on, those of `blocks` whose script is one of `scripts`, of a pack that knows the main realm alone. One that no pack has
    /// does nothing anywhere.
    pub fn set(&self, registry: &BlockRegistry, blocks: &BlockScripts, scripts: &[PackScript]) {
        let lone: BTreeSet<&str> = (scripts.iter())
            .filter(|script| !script.realms)
            .map(|script| script.name.as_str())
            .collect();
        let types: BTreeSet<_> = (blocks.0.iter())
            .filter(|(_, block)| lone.contains(block.script.as_str()))
            .filter_map(|(name, _)| registry.type_of(name))
            .collect();
        let of_them = |id: &BlockId| {
            let found = registry.block_type(*id);
            found.is_some_and(|block| types.contains(&block))
        };
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            registry.ids().filter(of_them).collect();
    }

    /// Whether `block` may be put in `realm`.
    pub fn lets(&self, block: BlockId, realm: RealmId) -> bool {
        realm.is_main() || !(self.0.lock().unwrap_or_else(PoisonError::into_inner)).contains(&block)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use game_content::blocks::{ScriptParam, ScriptedBlock};

    use super::*;

    #[test]
    fn a_block_whose_script_knows_the_main_realm_alone_stays_in_it() {
        let registry = &game_content::test_support::shipped().registry;
        let [lone, knows, none] = ["ns:lone", "other:knows", "gone:none"].map(str::to_owned);
        let script = |name: &String, realms| PackScript {
            name: name.clone(),
            source: String::new(),
            data_version: 0,
            realms,
        };
        let scripts = [script(&lone, false), script(&knows, true)];
        let all_know = [script(&lone, true), script(&knows, true)];
        let names = ["oak_door", "stone", "dirt"].map(|name| format!("mossholm_survival:{name}"));
        let named = (names.iter().cloned()).zip([lone, knows, none]);
        let blocks = named.map(|(block, script)| {
            let params = ScriptParam::Bool(true);
            (block, ScriptedBlock { script, params })
        });
        let blocks = BlockScripts(Arc::new(blocks.collect::<BTreeMap<_, _>>()));
        let alone = MainAlone::default();
        let of_the_judge = alone.clone();
        alone.set(registry, &blocks, &scripts);
        let elsewhere = RealmId::new(3).expect("a number");
        let states = |name: &String| {
            let block = registry.type_of(name).expect("a shipped block");
            (registry.ids()).filter(move |id| registry.block_type(*id) == Some(block))
        };
        let [door, stone, dirt] = &names;
        assert!(states(door).count() > 1, "each of its states is looked at");
        for id in states(door) {
            assert!(alone.lets(id, RealmId::MAIN) && !alone.lets(id, elsewhere));
        }
        for id in states(stone).chain(states(dirt)) {
            assert!(alone.lets(id, elsewhere));
        }
        // Loaded again, the pack having learnt of realms meanwhile.
        alone.set(registry, &blocks, &all_know);
        assert!(states(door).all(|id| of_the_judge.lets(id, elsewhere)));
    }
}
