//! What the packs have start once for an item: sounds and particles, where a stack lies or where one broke.

use std::collections::BTreeSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::lying_looks::LyingMoment;
use game_sim::Items;
use game_voxel::ItemTypeId;

use super::ItemLooks;
use crate::coords::sub_block_to_vec3;
use crate::net::BreaksTold;
use crate::particles::Starts;
use crate::particles::pool::{Place, Start};
use crate::sounds::voices::{Play, Plays};

/// Starts what a moment says.
#[derive(SystemParam)]
pub(super) struct Moments<'w> {
    sounds: Res<'w, crate::sounds::looks::Looks>,
    particles: Res<'w, crate::particles::looks::Looks>,
    plays: ResMut<'w, Plays>,
    starts: ResMut<'w, Starts>,
}

impl Moments<'_> {
    /// All of `moment` at `at`; what no pack here has is left out.
    pub(super) fn start(&mut self, moment: &LyingMoment, at: Vec3) {
        for name in &moment.sounds {
            match self.sounds.0.sounds.get(name) {
                Some(sound) => self.plays.push(Play::at(sound, at)),
                None => debug!("an item asks for the sound `{name}`, which is not here"),
            }
        }
        for name in &moment.particles {
            match self.particles.particles.effects.get(name) {
                Some(effect) => (self.starts).push(Start::new(effect, Place::point(at), None)),
                None => debug!("an item asks for the particles `{name}`, which are not here"),
            }
        }
    }
}

/// What is heard and seen as an item of type `kind` breaks: what it says itself, else what is said of every item.
fn breaks<'a>(kind: ItemTypeId, items: &Items, looks: &'a ItemLooks) -> Option<&'a LyingMoment> {
    let item = items.0.get(kind)?;
    let own = looks.0.looks.get(&item.name);
    own.and_then(|look| look.breaks.as_ref())
        .or(looks.0.every.breaks.as_ref())
}

/// Starts what the packs say of the items the server told broke. Those that broke at one place in a frame are heard
/// once for each type.
pub(super) fn show_breaks(
    mut told: ResMut<'_, BreaksTold>,
    items: Option<Res<'_, Items>>,
    looks: Res<'_, ItemLooks>,
    mut moments: Moments<'_>,
) {
    let mut done = BTreeSet::new();
    for one in told.take() {
        let place = (one.at.x, one.at.y, one.at.z);
        if !done.insert((one.item, place)) {
            continue;
        }
        let moment = (items.as_deref()).and_then(|items| breaks(one.item, items, &looks));
        if let Some(moment) = moment {
            moments.start(moment, sub_block_to_vec3(one.at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::ItemsInHand;

    #[test]
    fn an_item_breaks_as_it_says_else_as_every_item() {
        let items = Items(game_content::test_support::shipped().items);
        let of = |name: &str| items.id_of(name).unwrap();
        let (own, silent, other) = (
            of("mossholm_survival:wooden_hoe"),
            of("mossholm_survival:wooden_axe"),
            of("mossholm_survival:wooden_shovel"),
        );
        let snaps = |name: &str| LyingMoment {
            sounds: vec![name.to_owned()],
            particles: Vec::new(),
        };
        let content = crate::content::default_content_dir();
        let shipped = crate::content::load_server_items_in_hand(&content).unwrap();
        let mut looks = ItemLooks(ItemsInHand {
            every: game_content::item_looks::EveryItem {
                breaks: Some(snaps("a:snap")),
            },
            ..shipped
        });
        let mut say = |name: &str, moment| {
            looks.0.looks.get_mut(name).unwrap().breaks = Some(moment);
        };
        say("mossholm_survival:wooden_hoe", snaps("a:own"));
        say("mossholm_survival:wooden_axe", LyingMoment::default());
        assert_eq!(breaks(own, &items, &looks), Some(&snaps("a:own")));
        assert_eq!(
            breaks(silent, &items, &looks),
            Some(&LyingMoment::default())
        );
        assert_eq!(breaks(other, &items, &looks), Some(&snaps("a:snap")));
        assert_eq!(breaks(ItemTypeId(u16::MAX), &items, &looks), None);
    }
}
