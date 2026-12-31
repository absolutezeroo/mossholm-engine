//! What creatures there may be: those of the packs, each with the body it moves with and what it decides by.

use std::collections::{BTreeMap, BTreeSet};

use bevy::log::warn;
use bevy::prelude::Resource;
use game_content::creatures::{Creature, PackCreatures};
use game_content::items::ItemRegistry;
use game_protocol::{BoundedList, CreatureName, CreaturesToClient, MAX_TAKEN_ITEMS};
use game_sim::{Bodies, BodyId, BodyState, Posture};
use game_voxel::{BlockId, BlockRegistry, ItemTypeId};

use super::rules::Rules;
use super::senses::{HowLoud, Loudness};
use crate::mechanisms::{FlowRules, TouchRules};

/// One of [`Kinds`], for as long as they are the same.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct KindId(usize);

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Kind {
    pub name: CreatureName,
    pub body: BodyId,
    /// How far its body is heard.
    pub(super) loud: Loudness,
    pub(super) rules: Rules,
    /// The groups of creatures it is in, by their whole names.
    tags: BTreeSet<Box<str>>,
    scripted: ScriptUses,
}

/// What scripts use on the creatures of one kind, besides what its file takes.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct ScriptUses {
    items: BTreeSet<ItemTypeId>,
    /// An empty hand.
    bare: bool,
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
        let mut items: BTreeSet<ItemTypeId> =
            (rules.iter().flat_map(|rule| &rule.of).flatten().copied()).collect();
        items.extend(&self.scripted.items);
        let bare = self.scripted.bare || rules.iter().any(|rule| rule.of.is_none());
        if items.is_empty() && !bare {
            return None;
        }
        Some(CreaturesToClient::Takes {
            kind: self.name.clone(),
            // The files were checked; what scripts add past the list's bound is left out.
            items: BoundedList::new(items.into_iter().take(MAX_TAKEN_ITEMS).collect())?,
            bare,
        })
    }

    /// Whether a press with `item`, or an empty hand, is one its file or a script asked for: what a client
    /// sends besides is heard by no script.
    pub(super) fn is_used_with(&self, item: Option<ItemTypeId>) -> bool {
        let in_file = |of: Option<ItemTypeId>| {
            (self.rules.takes.iter()).any(|rule| match (&rule.of, of) {
                (None, None) => true,
                (Some(items), Some(item)) => items.contains(&item),
                _ => false,
            })
        };
        self.is_used_by_scripts(item) || in_file(item)
    }

    /// Whether a script asked for presses with `item`, or an empty hand, on one.
    pub(super) fn is_used_by_scripts(&self, item: Option<ItemTypeId>) -> bool {
        item.map_or(self.scripted.bare, |item| {
            self.scripted.items.contains(&item)
        })
    }
}

/// The creatures of the world's packs.
#[derive(Resource, Clone, PartialEq, Debug, Default)]
pub(crate) struct Kinds(Vec<Kind>);

impl Kinds {
    /// Those of `creatures` whose body is among `bodies`, in a world of `blocks` and of `items`, where a body
    /// is to keep out of `perils` ([`what_hurts`]) and is as loud as `loud` says: the content was checked, so all of them.
    pub(crate) fn new(
        creatures: &PackCreatures,
        (bodies, loud): (Option<&Bodies>, &HowLoud),
        (blocks, items): (Option<&BlockRegistry>, Option<&ItemRegistry>),
        perils: &Perils,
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
            loud: loud.of(*body),
            rules: Rules::new(creature, &ids, (blocks, items), (perils, loud.loudest())),
            tags: creatures.tags_of(name.as_str()).map(Into::into).collect(),
            scripted: ScriptUses::default(),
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

    /// Whether the kind `kind` names is in the group `tag`, `#` before it or not.
    pub(crate) fn is_in(&self, kind: &str, tag: &str) -> bool {
        let tag = tag.strip_prefix('#').unwrap_or(tag);
        let kind = self.named(kind).and_then(|id| self.get(id));
        kind.is_some_and(|kind| kind.tags.contains(tag))
    }

    pub(crate) fn get(&self, id: KindId) -> Option<&Kind> {
        self.0.get(id.0)
    }

    /// Takes what scripts use on creatures, in place of what they used before: each a kind, `None` for every
    /// one, and an item, `None` for an empty hand.
    pub(crate) fn set_uses(
        &mut self,
        uses: &[(Option<String>, Option<String>)],
        items: Option<&ItemRegistry>,
    ) {
        for kind in &mut self.0 {
            kind.scripted = ScriptUses::default();
        }
        for (kind, item) in uses {
            let only = match kind.as_deref().map(|name| self.named(name)) {
                None => None,
                Some(Some(only)) => Some(only),
                Some(None) => {
                    warn!(kind, "a script uses something on a creature no pack has");
                    continue;
                }
            };
            let id = match item.as_deref().map(|name| items?.id_of(name)) {
                None => None,
                Some(Some(id)) => Some(id),
                Some(None) => {
                    warn!(item, "a script uses on creatures an item no pack has");
                    continue;
                }
            };
            for (number, kind) in self.0.iter_mut().enumerate() {
                if only.is_some_and(|only| only != KindId(number)) {
                    continue;
                }
                match id {
                    Some(id) => {
                        kind.scripted.items.insert(id);
                    }
                    None => kind.scripted.bare = true,
                }
            }
        }
    }
}

/// The blocks and the fluids of a world that are no place for a body.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Perils {
    /// They harm who is on or in them, each by these kinds of harm.
    pub hurts: BTreeMap<BlockId, Vec<String>>,
    /// The fluids that cannot be breathed.
    pub airless: BTreeSet<BlockId>,
    /// The kinds of harm that are kinds of others, each with these.
    pub kinds_of: BTreeMap<String, Vec<String>>,
}

/// What of `blocks` harms a body or leaves it no breath, by the rules of a world.
pub(crate) fn what_hurts(
    blocks: &BlockRegistry,
    (flow, touch): (&FlowRules, &TouchRules),
) -> Perils {
    let burns = |id| (flow.contact(id)).filter(|contact| contact.damage > 0);
    let by = |id| {
        let kind = touch.hurt(id).map(|hurt| usize::from(hurt.kind));
        let touched = kind.and_then(|kind| Some(touch.kinds().get(kind)?.name.clone()));
        let harms = touched.into_iter();
        let harms = harms.chain(burns(id).and_then(|contact| contact.harm.clone()));
        harms.collect::<Vec<String>>()
    };
    let kinds_of = (0..).zip(touch.kinds()).filter_map(|(number, kind)| {
        let of = touch.family(number).skip(1);
        let of: Vec<String> = of.map(|kind| kind.name.clone()).collect();
        (!of.is_empty()).then(|| (kind.name.clone(), of))
    });
    let is_airless = |id| (flow.contact(id)).is_some_and(|contact| !contact.breathable);
    Perils {
        hurts: (blocks.ids())
            .filter(|&id| touch.hurt(id).is_some() || burns(id).is_some())
            .map(|id| (id, by(id)))
            .collect(),
        airless: (blocks.ids()).filter(|&id| is_airless(id)).collect(),
        kinds_of: kinds_of.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_creature_is_found_by_its_name_when_one_alone_has_it() {
        let kind = |name: &str| Kind {
            name: CreatureName::new(name).unwrap(),
            body: BodyId(1),
            loud: Loudness::DEFAULT,
            rules: Rules::default(),
            tags: BTreeSet::new(),
            scripted: ScriptUses::default(),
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
