//! What the harm that strikes a creature shows on it, by the server's word alone: the colour its body takes for a
//! moment, the particles and the sounds, as the packs' `assets/harms/` say for a player (ADR 0086, ADR 0101). A
//! creature has not the bones these files name: it all starts from the middle of its body. One that died of it is
//! gone, and is heard all the same.

use bevy::prelude::*;
use game_sim::Blocks;

use super::ShownCreatures;
use crate::character::particles::Giving;
use crate::character::sounds::Sounding;
use crate::creatures::Creatures;
use crate::particles::play;
use crate::schedule::ClientSet;
use crate::shading::tints::Tinted;
use crate::statuses::Laid;
use crate::statuses::looks::Looks;

pub(in crate::character) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (color, burst)
            .chain()
            .run_if(resource_exists::<Blocks>)
            .in_set(ClientSet::Scene)
            // Each writes what starts.
            .after(super::gives::call)
            .before(play),
    );
}

fn color(
    (looks, creatures, shown): (Res<'_, Looks>, Res<'_, Creatures>, Res<'_, ShownCreatures>),
    mut tinted: Query<'_, '_, &mut Tinted>,
    mut commands: Commands<'_, '_>,
) {
    for (id, drawn) in &shown.all {
        let hurt = creatures.get(*id).and_then(|it| it.hurt.as_ref());
        let flash = hurt.and_then(|(by, ago)| {
            let look = looks.0.harms.get(by.as_str())?;
            Some((look.flash.as_ref()?, *ago))
        });
        let laid = flash.map_or(Laid::default(), |(flash, ago)| {
            Laid::default().flash(flash, ago)
        });
        let tint = Tinted::new(laid.color, laid.strength);
        match tinted.get_mut(drawn.root) {
            Ok(mut tinted) => {
                tinted.set_if_neq(tint);
            }
            Err(_) if tint.is_none() => {}
            Err(_) => {
                commands.entity(drawn.root).try_insert(tint);
            }
        }
    }
}

pub(in crate::character) fn burst(
    (looks, creatures): (Res<'_, Looks>, Res<'_, Creatures>),
    mut giving: Giving<'_, '_>,
    mut sounding: Sounding<'_, '_>,
) {
    for hurt in creatures.struck() {
        let Some(look) = looks.0.harms.get(hurt.by.as_str()) else {
            continue;
        };
        for one in &look.given.particles {
            giving.start_at(&one.effect, hurt.at, Vec3::ZERO);
        }
        for one in &look.given.sounds {
            sounding.play(&one.sound, hurt.at, (1.0, 0.0));
        }
    }
}
