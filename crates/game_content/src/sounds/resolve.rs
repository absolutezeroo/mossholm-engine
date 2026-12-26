//! What the states of a registry sound like by themselves, when they change, and to what goes through
//! them.

use std::collections::BTreeMap;
use std::sync::Arc;

use game_voxel::{BlockId, BlockRegistry};

use super::{Sound, SoundEvent, Sounds};
use crate::appearance::{file_name_of, meets, state_values};
use crate::particles::{Kinds, Need, Neighbour};

/// A sound a state makes by itself.
#[derive(Clone, PartialEq, Debug)]
pub struct BlockVoice {
    pub sound: Arc<Sound>,
    pub how: Sounding,
    /// All of them must be there.
    pub needs: Vec<Need>,
}

/// How a block makes a sound by itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sounding {
    /// Now and then: how often, a second and a block.
    NowAndThen { per_s: f32 },
    /// All the time: how many around make it as loud as it gets.
    GoesOn { whole: f32 },
}

impl Sounds {
    /// What each state of `registry` makes by itself, for those that make any.
    #[must_use]
    pub fn voices(&self, registry: &BlockRegistry) -> BTreeMap<BlockId, Vec<BlockVoice>> {
        let mut found = BTreeMap::new();
        let mut kinds = Kinds::new(registry);
        for id in registry.ids() {
            let Some(own) = self.blocks.get(file_name_of(registry, id)) else {
                continue;
            };
            let values = state_values(registry, id);
            let given = own.given_off.iter().map(|one| {
                let how = Sounding::NowAndThen { per_s: one.per_s };
                (&one.sound, &one.when, how, one.needs.as_slice())
            });
            let goes_on = own.goes_on.iter().map(|one| {
                let how = Sounding::GoesOn { whole: one.whole };
                (&one.sound, &one.when, how, &[] as &[Neighbour])
            });
            let voices: Vec<BlockVoice> = (given.chain(goes_on))
                .filter(|(_, when, ..)| meets(when, &values))
                .filter_map(|(sound, _, how, needs)| {
                    Some(BlockVoice {
                        sound: Arc::clone(self.sounds.get(sound)?),
                        how,
                        needs: (needs.iter())
                            .map(|need| need.resolved(&mut kinds))
                            .collect(),
                    })
                })
                .collect();
            if !voices.is_empty() {
                found.insert(id, voices);
            }
        }
        found
    }

    /// What `event` of a block in state `id` starts.
    #[must_use]
    pub fn of_state(
        &self,
        registry: &BlockRegistry,
        id: BlockId,
        event: SoundEvent,
    ) -> Vec<&Arc<Sound>> {
        self.at(file_name_of(registry, id), event)
    }

    /// What is heard when a block goes from the state `was` to `now`, two of the same block.
    #[must_use]
    pub fn of_change(
        &self,
        registry: &BlockRegistry,
        was: BlockId,
        now: BlockId,
    ) -> Vec<&Arc<Sound>> {
        let name = file_name_of(registry, now);
        let Some(own) = self.blocks.get(name) else {
            return Vec::new();
        };
        if own.changed.is_empty() || was == now || file_name_of(registry, was) != name {
            return Vec::new();
        }
        let (before, after) = (state_values(registry, was), state_values(registry, now));
        (own.changed.iter())
            .filter(|one| meets(&one.when, &after) && !meets(&one.when, &before))
            .filter_map(|one| self.sounds.get(&one.sound))
            .collect()
    }

    /// How much the state `id` takes of a sound, and how much it gives back.
    #[must_use]
    pub fn walls_of(&self, registry: &BlockRegistry, id: BlockId) -> (f32, f32) {
        self.walls(file_name_of(registry, id))
    }
}
