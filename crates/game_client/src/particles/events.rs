//! What happens, as particles ([`Happened`]): blocks broken, placed and struck, walked on, fallen on and
//! got into. The server tells nothing of these, which the client sees anyway; what a rule or a command has
//! start, it does ([`ParticlesTold`]).

use bevy::prelude::*;
use game_content::particles::BlockEvent;
use game_protocol::StartsAt;
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Face};

use super::Starts;
use super::looks::Looks;
use super::pool::{Place, Start};
use crate::coords::{block_min, sub_block_to_vec3};
use crate::happened::Happened;
use crate::happened::blocks::BlockDid;
use crate::happened::players::Did;
use crate::net::ParticlesTold;
use crate::particle_options::ParticleSettings;

/// The space `block` fills when it stands at `pos`: around its boxes, its whole cell without any.
pub(crate) fn space_of(blocks: &BlockRegistry, block: BlockId, pos: BlockPos) -> (Vec3, Vec3) {
    let corner = block_min(pos);
    let boxes = blocks.selection(block).boxes();
    let bounds = boxes.iter().map(|one| (one.min, one.max));
    let Some((low, high)) = bounds.reduce(|(low, high), (other_low, other_high)| {
        let axes = [0, 1, 2];
        (
            axes.map(|axis| low[axis].min(other_low[axis])),
            axes.map(|axis| high[axis].max(other_high[axis])),
        )
    }) else {
        return (corner, corner + Vec3::ONE);
    };
    let at = |sixteenths: [u8; 3]| corner + Vec3::from_array(sixteenths.map(f32::from)) / 16.0;
    (at(low), at(high))
}

/// Starts what the server told, in the block there, or its whole cell where there is none.
pub(super) fn server_told(
    mut told: ResMut<'_, ParticlesTold>,
    (blocks, world, looks): (Res<'_, Blocks>, Res<'_, VoxelWorld>, Res<'_, Looks>),
    mut starts: ResMut<'_, Starts>,
) {
    for one in told.take() {
        let Some(effect) = looks.particles.effects.get(one.effect.as_str()) else {
            debug!(
                effect = one.effect.as_str(),
                "the server started particles no pack here has"
            );
            continue;
        };
        let (place, block) = match one.at {
            StartsAt::Point(at) => (Place::point(sub_block_to_vec3(at)), None),
            StartsAt::Block(pos) => {
                let block = world.block(pos).filter(|&block| block != BlockId::AIR);
                let (low, high) = space_of(&blocks.0, block.unwrap_or(BlockId::AIR), pos);
                (Place::space(low, high), block)
            }
        };
        starts.push(Start::new(effect, place, block));
    }
}

pub(super) fn blocks_changed(
    happened: Res<'_, Happened>,
    blocks: Res<'_, Blocks>,
    looks: Res<'_, Looks>,
    mut starts: ResMut<'_, Starts>,
) {
    for one in &happened.blocks {
        let event = match one.did {
            BlockDid::Broken => BlockEvent::Broken,
            BlockDid::Placed => BlockEvent::Placed,
            // It is seen going, or standing there as before.
            BlockDid::Changed(_) | BlockDid::Moved { .. } => continue,
        };
        let (low, high) = space_of(&blocks.0, one.block, one.pos);
        for effect in looks.particles.of_state(&blocks.0, one.block, event) {
            starts.push(Start::new(effect, Place::space(low, high), Some(one.block)));
        }
    }
}

pub(super) fn players_move(
    happened: Res<'_, Happened>,
    (settings, looks, blocks): (Res<'_, ParticleSettings>, Res<'_, Looks>, Res<'_, Blocks>),
    mut starts: ResMut<'_, Starts>,
) {
    for one in &happened.players {
        let (event, amount) = match one.did {
            Did::Steps { sneaks: false } => (BlockEvent::Stepped, 1.0),
            Did::Lands(speed) => {
                let amount = (speed / settings.landing_speed.max(1.0)).min(4.0);
                (BlockEvent::Landed, amount)
            }
            Did::Enters(speed) => (BlockEvent::Entered, (speed / 6.0).clamp(0.25, 3.0)),
            Did::Strikes(hit) => {
                let (low, high) = space_of(&blocks.0, one.block, hit.block);
                let place = struck(low, high, hit.face, one.at);
                for effect in (looks.particles).of_state(&blocks.0, one.block, BlockEvent::Struck) {
                    starts.push(Start::new(effect, place, Some(one.block)));
                }
                continue;
            }
            Did::Steps { sneaks: true }
            | Did::Jumps
            | Did::Climbs
            | Did::Leaves
            | Did::Swims
            | Did::Head(_) => continue,
        };
        let flat = Vec3::new(one.half, 0.0, one.half);
        let place = Place {
            face: Some(Face::PosY),
            ..Place::space(
                one.at - flat + Vec3::Y * 0.03,
                one.at + flat + Vec3::Y * 0.03,
            )
        };
        for effect in looks.particles.of_state(&blocks.0, one.block, event) {
            starts.push(Start {
                carried: one.speed,
                amount,
                ..Start::new(effect, place, Some(one.block))
            });
        }
    }
}

/// Around `point` on `face` of the space from `low` to `high`; that whole space from inside.
fn struck(low: Vec3, high: Vec3, face: Option<Face>, point: Vec3) -> Place {
    let Some(face) = face else {
        return Place::space(low, high);
    };
    let around = Vec3::splat(0.2);
    let whole = Place::on(low, high, face);
    Place {
        low: (point - around).max(whole.low).min(whole.high),
        high: (point + around).min(whole.high).max(whole.low),
        ..whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the face that is struck, not past its edges.
    #[test]
    fn a_strike_is_where_the_block_is_hit() {
        let place = struck(
            Vec3::ZERO,
            Vec3::ONE,
            Some(Face::PosX),
            Vec3::new(1.0, 0.95, 0.5),
        );
        assert!(
            place.low.x >= 1.0 && place.low.x == place.high.x,
            "{place:?}"
        );
        assert_eq!((place.low.y, place.high.y), (0.75, 1.0));
        assert_eq!(place.face, Some(Face::PosX));
        let inside = struck(Vec3::ZERO, Vec3::ONE, None, Vec3::splat(0.5));
        assert_eq!((inside.low, inside.high), (Vec3::ZERO, Vec3::ONE));
    }
}
