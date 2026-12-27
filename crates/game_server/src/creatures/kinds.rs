//! What creatures there may be: those of the packs, each with the body it moves with and its deeds.

use bevy::log::warn;
use bevy::prelude::Resource;
use game_content::creatures::{Deed, PackCreatures};
use game_protocol::CreatureName;
use game_sim::{Bodies, BodyId, BodyState, Posture};

/// One of [`Kinds`], for as long as they are the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct KindId(usize);

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Kind {
    pub name: CreatureName,
    pub body: BodyId,
    pub does: Vec<Deed>,
}

impl Kind {
    /// What names its body, held in `posture`.
    pub(super) fn body_in(&self, posture: Posture) -> BodyState {
        BodyState {
            body: self.body,
            posture,
        }
    }
}

/// The creatures of the world's packs.
#[derive(Resource, Clone, PartialEq, Debug, Default)]
pub(crate) struct Kinds(Vec<Kind>);

impl Kinds {
    /// Those of `creatures` whose body is among `bodies`: the content was checked, so all of them.
    pub(crate) fn new(creatures: &PackCreatures, bodies: Option<&Bodies>) -> Self {
        let kinds = creatures.iter().filter_map(|(name, creature)| {
            let body = bodies.and_then(|bodies| bodies.named(&creature.body));
            let (Some(kind), Some(body)) = (CreatureName::new(name), body) else {
                warn!(name, body = %creature.body, "a creature is left out");
                return None;
            };
            Some(Kind {
                name: kind,
                body,
                does: creature.does.clone(),
            })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_creature_is_found_by_its_name_when_one_alone_has_it() {
        let kind = |name: &str| Kind {
            name: CreatureName::new(name).unwrap(),
            body: BodyId(1),
            does: Vec::new(),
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
    }

    #[test]
    fn every_creature_of_the_game_has_its_body() {
        let content = super::super::tests::shipped();
        assert_eq!(content.kinds.0.len(), content.creatures.iter().len());
        assert!(!content.kinds.0.is_empty());
    }
}
