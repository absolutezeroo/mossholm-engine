//! What a creature plays (ADR 0095): the clips of its own model, picked from its simulated body as a player's
//! are ([`next_anim`]), without the layers of a player: no arm, no look, no emote. Its gaits go on with the
//! distance it travels. A movement its model has no clip for plays its neighbour's.

use std::sync::Arc;

use bevy::prelude::*;
use game_content::animations::BodySlot;
use game_sim::{
    Blocks, Bodies, BodyState, PlayerState, Posture, SimVel, VoxelWorld, fluid_contact,
};

use super::clips::Pose;
use super::fades::Fades;
use super::part::{PartBone, PartClips, hold};
use super::{AnimationSettings, Gait, InFluid, Motion, fade, next_anim, playback_speed};

/// On a creature drawn: its body in this frame.
#[derive(Component, Clone, Copy, Debug)]
pub struct CreatureMoves {
    pub state: PlayerState,
    pub body: BodyState,
}

/// On a creature whose model moves: what it plays, and the nodes it moves.
#[derive(Component)]
pub struct CreatureAnimator {
    clips: Arc<PartClips>,
    /// In the order of [`PartClips::bones`]; `None`: the model spawned without it.
    bones: Vec<Option<Entity>>,
    /// What its body does, whose clip may be that of another movement.
    does: BodySlot,
    fades: Fades,
    pose: Pose,
}

impl CreatureAnimator {
    /// Standing still.
    pub fn new(clips: Arc<PartClips>, bones: Vec<Option<Entity>>) -> Self {
        let first = clips.slots.owner(BodySlot::Idle);
        Self {
            clips,
            bones,
            does: BodySlot::Idle,
            fades: Fades::new(first),
            pose: Pose::default(),
        }
    }

    /// Goes on by `seconds` in `motion`.
    fn advance(&mut self, seconds: f32, motion: Motion, settings: &AnimationSettings) {
        let PartClips { skeleton, slots } = &*self.clips;
        // One that plays the clip of another movement has no end of its own to wait for.
        let done = slots.owner(self.does) != self.does || self.fades.done(slots);
        self.does = next_anim(self.does, done, motion, settings);
        // Two movements that share a clip are one: it goes on.
        let next = slots.owner(self.does);
        if self.fades.current() != next {
            self.fades.start(next, fade(next, slots, settings), slots);
        }
        self.fades.set_speed(playback_speed(next, motion, settings));
        self.fades.advance(seconds, motion.speed * seconds, slots);
        self.pose.rest(skeleton);
        self.fades.lay(slots, &mut self.pose);
    }
}

/// Poses each creature drawn after what its body does.
pub fn animate_creatures(
    time: Res<'_, Time>,
    settings: Res<'_, AnimationSettings>,
    (world, blocks, bodies): (
        Option<Res<'_, VoxelWorld>>,
        Option<Res<'_, Blocks>>,
        Res<'_, Bodies>,
    ),
    mut creatures: Query<'_, '_, (&CreatureMoves, &mut CreatureAnimator)>,
    mut bones: Query<'_, '_, &mut Transform, With<PartBone>>,
) {
    let mut own = settings.clone();
    for (moves, mut animator) in &mut creatures {
        let CreatureMoves { state, body } = moves;
        let lying = body.posture == Posture::Swimming;
        let body = &bodies.of(Some(body));
        // On the ground it walks, whatever it stands in: only a body off it asks.
        let fluid = (!state.movement.on_ground)
            .then(|| {
                let (world, blocks) = (world.as_deref()?, blocks.as_deref()?);
                fluid_contact(world, &blocks.0, body.aabb(state.pos)).flatten()
            })
            .flatten()
            .map(|contact| InFluid::new(&contact, body, lying));
        let gait = Gait::of(body);
        let motion = Motion {
            lying,
            ..Motion::from_sim(SimVel(state.vel), state.movement, gait, fluid)
        };
        // The slow ones walk at a speed at which a player stands still.
        own.idle_max_speed = settings.idle_max_speed.min(gait.walk / 4.0);
        animator.advance(time.delta_secs(), motion, &own);
        hold(&animator.bones, &animator.pose, &mut bones);
    }
}

#[cfg(test)]
mod tests;
