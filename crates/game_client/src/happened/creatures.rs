//! What the creatures around do with the ground and the fluids they are in, told as what players do: a herd is
//! heard, and raises what it walks on.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_protocol::CreatureId;
use game_sim::{Blocks, Bodies, SimPos, SimVel, VoxelWorld};

use super::Happened;
use super::players::Followed;
use crate::creatures::Creatures;
use crate::creatures::looks::Looks;
use crate::net::players::smoothing::Body;
use crate::particles::options::ParticleSettings;

/// How far from the camera a creature is looked at, in blocks.
const CREATURES_WITHIN: f32 = 32.0;

pub(super) fn watch(
    (time, settings): (Res<'_, Time>, Res<'_, ParticleSettings>),
    (world, blocks, bodies): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Bodies>),
    (creatures, looks): (Res<'_, Creatures>, Res<'_, Looks>),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut followed: Local<'_, HashMap<CreatureId, Followed>>,
    mut happened: ResMut<'_, Happened>,
) {
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let mut before = std::mem::take(&mut *followed);
    for (id, creature, feet) in creatures.drawn() {
        if feet.distance_squared(eye) > CREATURES_WITHIN * CREATURES_WITHIN {
            continue;
        }
        let look = looks.0.get(creature.kind.as_str());
        let steps = look.map(|look| look.steps).unwrap_or_default();
        let settings = ParticleSettings {
            step_blocks: steps.each,
            ..settings.clone()
        };
        let state = &creature.state;
        let held = creature.held();
        let now = Body {
            pos: SimPos(state.pos),
            vel: SimVel(state.vel),
            movement: state.movement,
            held: Some(held),
        };
        let body = bodies.of(Some(&held));
        let mut one = before.remove(&id).unwrap_or_default();
        let did = one.watch(
            (&now, &body),
            (&world, &blocks.0),
            (time.delta_secs(), &settings),
        );
        // A small one has a higher step.
        let size = look.map_or(1.0, |look| look.size(creature.own));
        for mut did in did {
            did.heard = (steps.loud, steps.pitch / size);
            happened.players.push(did);
        }
        followed.insert(id, one);
    }
}
