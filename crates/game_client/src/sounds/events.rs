//! What happens, as sounds ([`Happened`]): blocks broken, placed, changed, pushed and fallen, and what
//! players do on them. The server tells nothing of these, which the client sees anyway; what a rule or a
//! command has start, it does ([`SoundsTold`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::sounds::{Sound, SoundEvent};
use game_protocol::StartsAt;
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockRegistry};

use super::looks::Looks;
use super::voices::{Play, Plays};
use crate::coords::{block_min, sub_block_to_vec3};
use crate::happened::Happened;
use crate::happened::blocks::BlockDid;
use crate::happened::players::{Did, PlayerDid};
use crate::net::SoundsTold;
use crate::particles::events::space_of;
use crate::particles::options::ParticleSettings;
use crate::terrain::fall::columns::drop_time;
use crate::terrain::fall::{FallSettings, StructureFell};

/// How loud a step is when its feet are careful, at a walk, and at a run; and how fast each goes, in
/// blocks a second.
const SNEAKS: f32 = 0.25;
const WALKS: (f32, f32) = (0.75, 4.3);
const RUNS: (f32, f32) = (1.15, 7.0);
/// How much of a step what is gone through is heard.
const THROUGH: f32 = 0.6;
/// The most kinds of block a structure is heard by as it comes down.
const MOST_KINDS: usize = 3;

/// Starts what the server told, in the middle of the block there.
pub(super) fn server_told(
    mut told: ResMut<'_, SoundsTold>,
    (blocks, world, looks): (Res<'_, Blocks>, Res<'_, VoxelWorld>, Res<'_, Looks>),
    mut plays: ResMut<'_, Plays>,
) {
    for one in told.take() {
        let Some(sound) = looks.0.sounds.get(one.sound.as_str()) else {
            debug!(
                sound = one.sound.as_str(),
                "the server started a sound no pack here has"
            );
            continue;
        };
        let at = match one.at {
            StartsAt::Point(at) => sub_block_to_vec3(at),
            StartsAt::Block(pos) => {
                let block = world.block(pos).unwrap_or(BlockId::AIR);
                let (low, high) = space_of(&blocks.0, block, pos);
                low.midpoint(high)
            }
        };
        plays.push(Play {
            from_server: true,
            ..Play::at(sound, at)
        });
    }
}

pub(super) fn blocks_changed(
    happened: Res<'_, Happened>,
    (blocks, looks, falls): (Res<'_, Blocks>, Res<'_, Looks>, Res<'_, FallSettings>),
    mut plays: ResMut<'_, Plays>,
) {
    for one in &happened.blocks {
        let sounds = &looks.0;
        let of = |event| sounds.of_state(&blocks.0, one.block, event);
        let (found, delay_s) = match one.did {
            BlockDid::Broken => (of(SoundEvent::Broken), 0.0),
            BlockDid::Placed => (of(SoundEvent::Placed), 0.0),
            BlockDid::Changed(was) => (sounds.of_change(&blocks.0, was, one.block), 0.0),
            BlockDid::Moved { down: 0 } => (of(SoundEvent::Pushed), 0.0),
            // Heard when it is seen getting there.
            BlockDid::Moved { down } => {
                let falls = drop_time(down, &falls).as_secs_f32();
                (of(SoundEvent::Landed), falls)
            }
        };
        let (low, high) = space_of(&blocks.0, one.block, one.pos);
        for sound in found {
            plays.push(Play {
                delay_s,
                ..Play::at(sound, low.midpoint(high))
            });
        }
    }
}

/// A structure cracks where it was cut, then crashes where it comes down.
pub(super) fn structures_fell(
    mut fell: MessageReader<'_, '_, StructureFell>,
    (blocks, looks, falls): (Res<'_, Blocks>, Res<'_, Looks>, Res<'_, FallSettings>),
    mut plays: ResMut<'_, Plays>,
) {
    for one in fell.read() {
        let cut = block_min(one.cut) + Vec3::splat(0.5);
        let mut kinds: BTreeMap<BlockId, u32> = BTreeMap::new();
        for (_, cell) in &one.cells {
            for part in cell.parts().filter(|&part| part != BlockId::AIR) {
                *kinds.entry(part).or_default() += 1;
            }
        }
        // The most there are first.
        let mut kinds: Vec<(u32, BlockId)> = kinds
            .into_iter()
            .map(|(block, count)| (count, block))
            .collect();
        kinds.sort_unstable_by_key(|&(count, block)| (std::cmp::Reverse(count), block));
        let high = (one.cells.iter()).map(|(pos, _)| pos.y - one.cut.y).max();
        let toward = Vec3::from_array(one.toward.offset().map(|axis| axis as f32));
        // Its middle once it lies there.
        let lies = cut + toward * (high.unwrap_or(0).max(0) as f32 / 2.0);
        let mut heard: Vec<Arc<Sound>> = Vec::new();
        let mut once = |sound: &Arc<Sound>, at, loud, delay_s| {
            let known = heard.iter().any(|other| Arc::ptr_eq(other, sound));
            if !known {
                heard.push(Arc::clone(sound));
                plays.push(Play {
                    delay_s,
                    ..Play::at(sound, at).loud(loud)
                });
            }
        };
        for &(count, block) in kinds.iter().take(MOST_KINDS) {
            let loud = (0.6 + count as f32 / 40.0).min(1.5);
            for sound in looks.0.of_state(&blocks.0, block, SoundEvent::Cracked) {
                once(sound, cut, loud.min(1.0), 0.0);
            }
            for sound in looks.0.of_state(&blocks.0, block, SoundEvent::Crashed) {
                once(sound, lies, loud, falls.fall_ms as f32 / 1000.0);
            }
        }
    }
}

/// How loud a step at `speed` is.
fn step_at(speed: f32) -> f32 {
    let share = (speed - WALKS.1) / (RUNS.1 - WALKS.1);
    (WALKS.0 + (RUNS.0 - WALKS.0) * share).clamp(0.45, RUNS.0)
}

/// What `one` starts, on what, and how loud.
fn heard_of(one: &PlayerDid, lands_at: f32) -> Vec<(BlockId, SoundEvent, f32)> {
    let on = |event, loud| vec![(one.block, event, loud)];
    // In a fluid the feet stir it, and what is under it is not heard.
    let feet = |event, loud: f32| {
        if let Some(fluid) = one.fluid {
            return vec![(fluid, SoundEvent::Stepped, loud)];
        }
        let through = one
            .through
            .map(|thin| (thin, SoundEvent::Stepped, loud * THROUGH));
        [(one.block, event, loud)]
            .into_iter()
            .chain(through)
            .collect()
    };
    match one.did {
        Did::Steps { sneaks: true } => feet(SoundEvent::Stepped, SNEAKS),
        Did::Steps { sneaks: false } => feet(SoundEvent::Stepped, step_at(one.speed.xz().length())),
        Did::Jumps => feet(SoundEvent::Jumped, 0.6),
        Did::Lands(speed) => {
            let hard = (speed / lands_at.max(1.0)).sqrt();
            feet(SoundEvent::Landed, hard.clamp(0.7, 1.8))
        }
        Did::Climbs => on(SoundEvent::Climbed, 0.7),
        Did::Enters(speed) => on(SoundEvent::Entered, (speed / 9.0).clamp(0.2, 1.5)),
        Did::Leaves => on(SoundEvent::Left, 0.6),
        Did::Swims => on(SoundEvent::Swum, 0.8),
        Did::Strikes(_) => on(SoundEvent::Struck, 1.0),
        // The ambiences of the fluid come and go.
        Did::Head(_) => Vec::new(),
    }
}

pub(super) fn players_do(
    happened: Res<'_, Happened>,
    (blocks, looks): (Res<'_, Blocks>, Res<'_, Looks>),
    settings: Res<'_, ParticleSettings>,
    mut plays: ResMut<'_, Plays>,
) {
    for one in &happened.players {
        for (block, event, loud) in heard_of(one, settings.landing_speed) {
            start(&looks, &blocks.0, block, event, one.at, loud, &mut plays);
        }
    }
}

fn start(
    looks: &Looks,
    blocks: &BlockRegistry,
    block: BlockId,
    event: SoundEvent,
    at: Vec3,
    loud: f32,
    plays: &mut Plays,
) {
    for sound in looks.0.of_state(blocks, block, event) {
        plays.push(Play::at(sound, at).loud(loud));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::tests::{BLOCK, FLUID, OTHER};

    fn does(did: Did) -> PlayerDid {
        PlayerDid {
            did,
            block: BLOCK,
            through: None,
            fluid: None,
            at: Vec3::ZERO,
            half: 0.3,
            speed: Vec3::X * 4.3,
        }
    }

    #[test]
    fn feet_are_heard_on_what_they_are_in() {
        let step = does(Did::Steps { sneaks: false });
        assert_eq!(
            heard_of(&step, 7.0),
            [(BLOCK, SoundEvent::Stepped, WALKS.0)]
        );
        let through = PlayerDid {
            through: Some(OTHER),
            ..step
        };
        let heard = heard_of(&through, 7.0);
        assert_eq!(heard[1].0, OTHER);
        assert!(heard[1].2 < heard[0].2);
        let wet = PlayerDid {
            fluid: Some(FLUID),
            ..through
        };
        assert_eq!(heard_of(&wet, 7.0), [(FLUID, SoundEvent::Stepped, WALKS.0)]);
    }

    #[test]
    fn the_faster_the_louder() {
        let loud = |did, speed: f32| {
            let one = PlayerDid {
                speed: Vec3::X * speed,
                ..does(did)
            };
            heard_of(&one, 7.0)[0].2
        };
        let step = Did::Steps { sneaks: false };
        assert!(loud(step, 7.0) > loud(step, 4.3));
        assert!(loud(step, 0.5) > loud(Did::Steps { sneaks: true }, 0.5));
        assert_eq!(loud(step, 90.0), RUNS.0);
        assert!(loud(Did::Lands(30.0), 0.0) > loud(Did::Lands(8.0), 0.0));
        assert!(heard_of(&does(Did::Head(true)), 7.0).is_empty());
    }
}
