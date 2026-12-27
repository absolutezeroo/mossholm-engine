//! What goes with the creatures drawn: the sounds and the particles of their movements and of what they do, at the
//! moments their looks say, and their calls. Their steps come with the ground, as those of players
//! (`crate::happened`).
//!
//! A call is heard from one that is not drawn too, where it is: it may be behind a hill, or past how far creatures
//! are drawn.

use bevy::prelude::*;
use game_content::animations::BodySlot;
use game_protocol::{ActName, CreatureName};
use game_sim::{Blocks, Bodies};

use super::ShownCreatures;
use crate::character::animation::{CreatureAnimator, CreatureMoves};
use crate::character::particles::{Giving, goes_on, starts, times};
use crate::character::sounds::Sounding;
use crate::creatures::looks::Looks;
use crate::creatures::{Called, Creatures};
use crate::particles::play;
use crate::schedule::ClientSet;
use crate::units::{BLOCKS_PER_SECOND_PER_UNIT, to_blocks_f32};

/// How far from the camera a creature gives anything as it moves, in blocks.
const GIVES_WITHIN: f32 = 48.0;

/// Apart from what draws them: it writes what starts, which only a client with a window has.
pub(in crate::character) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (give_off, call)
            .chain()
            .run_if(resource_exists::<Blocks>)
            .in_set(ClientSet::Scene)
            // Each writes what starts.
            .after(crate::character::sounds::sound)
            .before(play),
    );
}

/// On a creature drawn: how long it has done what it does.
#[derive(Component, Debug)]
pub(super) struct Gives {
    kind: CreatureName,
    /// How high it is heard, beside others of its kind: a small one is higher.
    pitch: f32,
    body: Option<(BodySlot, f32)>,
    act: Option<(ActName, f32)>,
}

impl Gives {
    /// One of `kind`, `size` times as large as its model.
    pub fn new(kind: CreatureName, size: f32) -> Self {
        Self {
            kind,
            pitch: 1.0 / size,
            body: None,
            act: None,
        }
    }
}

type Drawn<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static GlobalTransform,
        &'static CreatureMoves,
        &'static CreatureAnimator,
        &'static mut Gives,
    ),
>;

fn give_off(
    (time, looks): (Res<'_, Time>, Res<'_, Looks>),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut drawn: Drawn<'_, '_>,
    mut giving: Giving<'_, '_>,
    mut sounding: Sounding<'_, '_>,
) {
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let seconds = time.delta_secs();
    for (root, place, moves, animator, mut gives) in &mut drawn {
        let gives = &mut *gives;
        let Some(look) = looks.0.get(gives.kind.as_str()) else {
            continue;
        };
        let slot = animator.does();
        let body = goes_on(&mut gives.body, slot, seconds);
        let act = (moves.act.as_ref()).filter(|_| slot == BodySlot::Idle);
        let act = match act.and_then(|name| Some((name, look.acts.get(name.as_str())?))) {
            Some((name, clip)) => {
                let moment = goes_on(&mut gives.act, name.clone(), seconds);
                Some((&clip.sounds, &clip.particles, moment))
            }
            None => {
                gives.act = None;
                None
            }
        };
        if place.translation().distance_squared(eye) > GIVES_WITHIN * GIVES_WITHIN {
            continue;
        }
        let vel = moves.state.vel;
        let carried =
            Vec3::new(vel.x as f32, vel.y as f32, vel.z as f32) * BLOCKS_PER_SECOND_PER_UNIT;
        let moved = (look.gives.get(&slot)).map(|slot| (&slot.sounds, &slot.particles, body));
        for (sounds, particles, moment) in moved.into_iter().chain(act) {
            for one in particles.iter().filter(|one| starts(one, moment)) {
                let from = bone(animator, one.from.as_ref()).unwrap_or(root);
                giving.start(&one.effect, from, one.offset, carried);
            }
            for one in sounds {
                let from = bone(animator, one.from.as_ref()).unwrap_or(root);
                if times(one.at_s, one.every_s, moment)
                    && let Some(at) = sounding.place(from)
                {
                    sounding.play(&one.sound, at, (gives.pitch, 0.0));
                }
            }
        }
    }
}

fn bone(animator: &CreatureAnimator, name: Option<&String>) -> Option<Entity> {
    animator.bone(name?)
}

/// What the calls made since the last frame sound like, from the mouths that made them.
pub(in crate::character) fn call(
    (called, creatures, looks): (Res<'_, Called>, Res<'_, Creatures>, Res<'_, Looks>),
    (shown, bodies): (Res<'_, ShownCreatures>, Res<'_, Bodies>),
    animators: Query<'_, '_, &CreatureAnimator>,
    mut sounding: Sounding<'_, '_>,
) {
    for (id, name) in &called.0 {
        let Some((creature, feet)) = creatures.get(*id).zip(creatures.feet(*id)) else {
            continue;
        };
        let Some(look) = looks.0.get(creature.kind.as_str()) else {
            continue;
        };
        let size = look.size(creature.own);
        let up = to_blocks_f32(bodies.of(Some(&creature.held())).eyes) * size;
        let animator = (shown.all.get(id)).and_then(|shown| animators.get(shown.root).ok());
        for one in look.calls.get(name.as_str()).into_iter().flatten() {
            let from = animator.and_then(|animator| bone(animator, one.from.as_ref()));
            let at = (from.and_then(|bone| sounding.place(bone))).unwrap_or(feet + Vec3::Y * up);
            sounding.play(&one.sound, at, (1.0 / size, one.at_s));
        }
    }
}

#[cfg(test)]
mod tests;
