//! What creatures there may be: those of the packs, each with the body it moves with and what it decides by.

use std::collections::{BTreeMap, BTreeSet};

use bevy::log::warn;
use bevy::prelude::Resource;
use game_content::creatures::{Creature, PackCreatures};
use game_content::items::ItemRegistry;
use game_protocol::{BoundedList, CreatureName, CreaturesToClient};
use game_sim::{Bodies, BodyId, BodyState, Posture};
use game_voxel::{BlockId, BlockRegistry, ItemTypeId};

use super::rules::Rules;
use crate::mechanisms::{FlowRules, TouchRules};

/// One of [`Kinds`], for as long as they are the same.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct KindId(usize);

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Kind {
    pub name: CreatureName,
    pub body: BodyId,
    pub(super) rules: Rules,
}

impl Kind {
    /// What names its body, held in `posture`.
    pub(super) fn body_in(&self, posture: Posture) -> BodyState {
        BodyState {
            body: self.body,
            posture,
        }
    }

    /// What a client is told before the first of them: what may be used on one. `None`: nothing is.
    pub(super) fn takes(&self) -> Option<CreaturesToClient> {
        let rules = &self.rules.takes;
        let items: BTreeSet<ItemTypeId> =
            (rules.iter().flat_map(|rule| &rule.of).flatten().copied()).collect();
        let bare = rules.iter().any(|rule| rule.of.is_none());
        if items.is_empty() && !bare {
            return None;
        }
        Some(CreaturesToClient::Takes {
            kind: self.name.clone(),
            // No more than the list takes: the content was checked.
            items: BoundedList::new(items.into_iter().collect())?,
            bare,
        })
    }
}

/// The creatures of the world's packs.
#[derive(Resource, Clone, PartialEq, Debug, Default)]
pub(crate) struct Kinds(Vec<Kind>);

impl Kinds {
    /// Those of `creatures` whose body is among `bodies`, in a world of `blocks` and of `items`, those of `hurts`
    /// harming who is on them ([`what_hurts`]): the content was checked, so all of them.
    pub(crate) fn new(
        creatures: &PackCreatures,
        bodies: Option<&Bodies>,
        (blocks, items): (Option<&BlockRegistry>, Option<&ItemRegistry>),
        hurts: &BTreeSet<BlockId>,
    ) -> Self {
        let kept: Vec<(CreatureName, BodyId, &Creature)> = (creatures.iter())
            .filter_map(|(name, creature)| {
                let body = bodies.and_then(|bodies| bodies.named(&creature.body));
                let (Some(kind), Some(body)) = (CreatureName::new(name), body) else {
                    warn!(name, body = %creature.body, "a creature is left out");
                    return None;
                };
                Some((kind, body, creature))
            })
            .collect();
        // Their numbers first: each may speak of any other.
        let ids: BTreeMap<&str, KindId> = (kept.iter().enumerate())
            .map(|(index, (name, ..))| (name.as_str(), KindId(index)))
            .collect();
        let kinds = kept.iter().map(|(name, body, creature)| Kind {
            name: name.clone(),
            body: *body,
            rules: Rules::new(creature, &ids, (blocks, items), hurts),
        });
        Self(kinds.collect())
    }

    /// The one `name` names: its whole name, or the part after the pack when one alone has it.
    pub(crate) fn named(&self, name: &str) -> Option<KindId> {
        let of = |kind: &Kind| {
            let full = kind.name.as_str();
            full == name || full.split_once(':').is_some_and(|(_, path)| path == name)
        };
        let mut found = (self.0.iter().enumerate()).filter(|(_, kind)| of(kind));
        let (index, _) = found.next()?;
        found.next().is_none().then_some(KindId(index))
    }

    pub(crate) fn get(&self, id: KindId) -> Option<&Kind> {
        self.0.get(id.0)
    }
}

/// The `blocks` and the fluids that harm a body, by the rules of a world.
pub(crate) fn what_hurts(
    blocks: &BlockRegistry,
    (flow, touch): (&FlowRules, &TouchRules),
) -> BTreeSet<BlockId> {
    let burns = |id| (flow.contact(id)).is_some_and(|contact| contact.damage > 0);
    (blocks.ids())
        .filter(|&id| touch.hurt(id).is_some() || burns(id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_creature_is_found_by_its_name_when_one_alone_has_it() {
        let kind = |name: &str| Kind {
            name: CreatureName::new(name).unwrap(),
            body: BodyId(1),
            rules: Rules::default(),
        };
        let kinds = Kinds(vec![kind("a:grazer"), kind("b:grazer"), kind("b:hopper")]);
        assert_eq!(kinds.named("hopper"), Some(KindId(2)));
        assert_eq!(kinds.named("b:grazer"), Some(KindId(1)));
        assert_eq!(kinds.named("grazer"), None);
        assert_eq!(kinds.named("nobody"), None);
    }

    /// Whatever a pack's file may be named goes over the wire.
    #[test]
    fn the_name_of_a_file_fits_the_wire() {
        assert_eq!(
            game_content::creatures::MAX_CREATURE_NAME_BYTES,
            game_protocol::MAX_CONTENT_NAME_BYTES
        );
        assert_eq!(
            game_content::creatures::MAX_ACT_NAME_BYTES,
            game_protocol::MAX_ACT_NAME_BYTES
        );
        assert_eq!(
            game_content::creatures::MAX_TAKEN_ITEMS,
            game_protocol::MAX_TAKEN_ITEMS
        );
        assert_eq!(
            game_content::creatures::MAX_TRUST,
            game_persistence::MAX_TRUST
        );
    }

    /// The content was checked: no deed, nor anybody, is left out as it is made ready.
    #[test]
    fn every_deed_of_the_game_is_ready() {
        let content = super::super::tests::shipped();
        for (kind, (name, creature)) in content.kinds.0.iter().zip(content.creatures.iter()) {
            assert_eq!(kind.name.as_str(), name);
            assert_eq!(kind.rules.does.len(), creature.does.len(), "{name}");
            assert_eq!(kind.rules.feels.len(), creature.feels.len(), "{name}");
            assert_eq!(kind.rules.takes.len(), creature.takes.len(), "{name}");
            let measures = kind.rules.measures.len();
            assert_eq!(measures, creature.gauges.iter().len(), "{name}");
        }
    }

    #[test]
    fn every_creature_of_the_game_has_its_body() {
        let content = super::super::tests::shipped();
        assert_eq!(content.kinds.0.len(), content.creatures.iter().len());
        assert!(!content.kinds.0.is_empty());
    }
}
