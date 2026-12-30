//! Those drawn beside a creature that is many (`swarm` of its look): the server has one, and each client places the
//! others around it, each on a way of its own that comes back on itself; those of one that swims turn with it, as a shoal.
//! Nothing is told of them, and no two clients see them in the same places.

use bevy::prelude::*;
use game_content::animations::BodySlot;
use game_protocol::MoveInput;

use crate::character::animation::{CreatureAnimator, CreatureMoves, facing_yaw};
use crate::character::light::CreatureInWorld;

/// Farther than this from the camera only the creature itself is drawn, in blocks.
const SEEN_WITHIN: f32 = 48.0;
/// The part of the way out they are while it sleeps.
const HUDDLED: f32 = 0.35;
/// How much slower each goes its own way in a shoal than in the air, and how much of where it goes is seen of its heading.
const IN_SHOAL: f32 = 0.35;
const OWN_WAY: f32 = 0.5;
/// How far ahead on its way one looks to where it goes, in seconds.
const AHEAD: f32 = 0.05;

/// On one of them, a child of the creature's own entity.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct Member {
    /// Its own among all.
    pub seed: u32,
    /// How far from the creature it goes, in blocks.
    pub within: f32,
}

impl Member {
    /// From 0 to 1, its own for each `of`.
    fn share(self, of: u32) -> f32 {
        let mixed = (self.seed.wrapping_mul(31).wrapping_add(of)).wrapping_mul(0x9E37_79B9);
        // 16 bits, which an `f32` holds.
        ((mixed ^ mixed >> 15) & 0xFFFF) as f32 / 65_536.0
    }

    /// Where it is at `t` seconds from the creature's feet, the world's axes.
    fn place(self, t: f32) -> Vec3 {
        let turn = |of: u32| {
            let (rate, begin) = (0.7 + 1.1 * self.share(of), self.share(of + 1));
            (t * rate + begin * std::f32::consts::TAU).sin()
        };
        let wide = self.within * (0.45 + 0.55 * self.share(9));
        // Little of it under the creature: there is the ground.
        Vec3::new(turn(1), 0.5 * turn(3) + 0.3, turn(5)) * wide * 0.57
    }
}

/// Places each beside its creature, turned to where it goes.
pub(super) fn fly_about(
    time: Res<'_, Time>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    creatures: Query<
        '_,
        '_,
        (&Transform, &CreatureMoves, Option<&CreatureAnimator>),
        (With<CreatureInWorld>, Without<Member>),
    >,
    mut members: Query<
        '_,
        '_,
        (
            &Member,
            &ChildOf,
            &mut Transform,
            &mut CreatureMoves,
            &mut Visibility,
        ),
    >,
) {
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    // An hour at a time: the sine of a large number moves by jumps.
    let t = time.elapsed_secs_wrapped();
    for (member, of, mut place, mut moves, mut seen) in &mut members {
        let Ok((creature, does, animator)) = creatures.get(of.parent()) else {
            continue;
        };
        let act = does.act.as_ref().map(|act| act.as_str());
        let near = creature.translation.distance_squared(eye) <= SEEN_WITHIN * SEEN_WITHIN;
        let wanted = if near && act != Some("hide") {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        seen.set_if_neq(wanted);
        if wanted == Visibility::Hidden {
            continue;
        }
        let out = if act == Some("sleep") { HUDDLED } else { 1.0 };
        let swims = animator
            .is_some_and(|animator| matches!(animator.does(), BodySlot::Swim | BodySlot::Tread));
        let slow = if swims { IN_SHOAL } else { 1.0 };
        let (at, next) = (
            member.place(t * slow) * out,
            member.place((t + AHEAD) * slow) * out,
        );
        let own = (next - at) / AHEAD;
        let way = heads(creature.rotation, own, swims);
        // The creature turns, they do not turn with it.
        let level = creature.rotation.inverse();
        place.translation = level * at;
        place.rotation = level * Quat::from_rotation_y(facing_yaw(way.x, way.z));
        let mut state = does.state;
        state.movement.on_ground = false;
        if !swims {
            state.movement.prev_buttons |= MoveInput::FLY;
        }
        *moves = CreatureMoves {
            state,
            body: does.body,
            act: None,
            faces: None,
        };
    }
}

/// Where one goes that moves by `own` in a second beside a creature turned by `turned`: its own way, or in a shoal the
/// way of the creature, even while that one stays where it is, and a little of its own.
fn heads(turned: Quat, own: Vec3, in_shoal: bool) -> Vec3 {
    if in_shoal {
        turned * Vec3::NEG_Z + own * OWN_WAY
    } else {
        own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_stay_near_and_none_follows_another() {
        let within = 1.5;
        let members: Vec<Member> = (0..8).map(|seed| Member { seed, within }).collect();
        for tick in 0..2000 {
            let t = tick as f32 / 20.0;
            for member in &members {
                let at = member.place(t);
                assert!(at.length() <= within, "{member:?} at {at}");
                assert!(at.y > -0.35 * within, "{member:?} at {at}");
                let step = at.distance(member.place(t + 0.05));
                assert!(step < 0.2, "{member:?} jumps {step}");
            }
        }
        for (one, other) in members.iter().zip(&members[1..]) {
            let apart = (0..100).map(|t| one.place(t as f32).distance(other.place(t as f32)));
            assert!(apart.sum::<f32>() / 100.0 > 0.2, "{one:?} {other:?}");
        }
    }

    /// Those of a shoal all go about the way of the creature; in the air some go against it.
    #[test]
    fn a_shoal_goes_one_way() {
        let turned = Quat::from_rotation_y(1.0);
        let ahead = turned * Vec3::NEG_Z;
        let least = |slow: f32, in_shoal: bool| {
            let mut least = 1.0_f32;
            for (seed, t) in (0..8).flat_map(|seed| (0..500).map(move |t| (seed, t as f32 / 5.0))) {
                let member = Member { seed, within: 2.2 };
                let own = (member.place((t + AHEAD) * slow) - member.place(t * slow)) / AHEAD;
                least = least.min(heads(turned, own, in_shoal).normalize_or_zero().dot(ahead));
            }
            least
        };
        let (shoal, air) = (least(IN_SHOAL, true), least(1.0, false));
        assert!(shoal > 0.5, "{shoal}");
        assert!(air < -0.5, "{air}");
    }
}
