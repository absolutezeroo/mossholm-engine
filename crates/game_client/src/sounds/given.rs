//! What blocks make by themselves around the camera ([`Makers`]): now and then, drawn by lot among the
//! cells that hold one ([`Cells`]), or all the time, all those that say the same heard as one from the
//! nearest.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::sounds::{BlockVoice, Sound, Sounding};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockPos, LocalPos};

use super::looks::Looks;
use super::voices::{GoesOn, Play, Plays};
use crate::cells::Cells;
use crate::coords::{block_at, block_min};
use crate::particles::Dice;
use crate::particles::given::met;

/// The most cells drawn in a frame.
const MOST_DRAWN: f32 = 256.0;
/// How often what goes on is looked at again, in seconds, and about how many cells are looked at then:
/// spread evenly over all of them.
const AGAIN_S: f32 = 0.2;
const MOST_LOOKED_AT: usize = 8192;

/// What goes on: the nearest of those that make it.
#[derive(Clone, Debug)]
struct Nearest {
    sound: Arc<Sound>,
    at: Vec3,
    /// How loud all of them are together.
    loud: f32,
}

/// The blocks around that make sounds.
#[derive(Resource, Default)]
pub(super) struct Makers {
    table: BTreeMap<BlockId, Vec<BlockVoice>>,
    around: Cells,
    going_on: BTreeMap<String, Nearest>,
    since_s: f32,
    dice: Dice,
}

fn middle(pos: BlockPos) -> Vec3 {
    block_min(pos) + Vec3::splat(0.5)
}

impl Makers {
    fn follow(&mut self, eye: BlockPos, world: &VoxelWorld) {
        let table = &self.table;
        (self.around).follow(eye, world, |block| table.contains_key(&block));
    }

    /// Draws by lot what starts in `seconds`.
    fn draw(&mut self, seconds: f32, eye: Vec3, world: &VoxelWorld, mut start: impl FnMut(Play)) {
        let now_and_then = || {
            (self.around.iter()).flat_map(|(chunk, block, cells)| {
                let voices = self.table.get(&block).into_iter().flatten();
                voices.filter_map(move |voice| match voice.how {
                    Sounding::NowAndThen { per_s } => Some((chunk, cells, voice, per_s)),
                    Sounding::GoesOn { .. } => None,
                })
            })
        };
        let wanted = |cells: &[LocalPos], per_s: f32| cells.len() as f32 * per_s * seconds;
        let total: f32 = now_and_then()
            .map(|(_, cells, _, per_s)| wanted(cells, per_s))
            .sum();
        let share = (MOST_DRAWN / total.max(1.0)).min(1.0);
        for (chunk, cells, voice, per_s) in now_and_then() {
            for _ in 0..self.dice.whole(wanted(cells, per_s) * share) {
                let Some(&local) = cells.get(self.dice.below(cells.len())) else {
                    continue;
                };
                let pos = chunk.block(local);
                let near = middle(pos).distance(eye) < voice.sound.heard_from;
                if near && voice.needs.iter().all(|need| met(need, pos, world)) {
                    start(Play::at(&voice.sound, middle(pos)));
                }
            }
        }
    }

    /// Finds the nearest of all that goes on.
    fn look(&mut self, eye: Vec3) {
        let mut found: BTreeMap<String, (Nearest, f32, f32)> = BTreeMap::new();
        let going_on = || {
            (self.around.iter()).flat_map(|(chunk, block, cells)| {
                let voices = self.table.get(&block).into_iter().flatten();
                voices.filter_map(move |voice| match voice.how {
                    Sounding::GoesOn { whole } => Some((chunk, cells, voice, whole)),
                    Sounding::NowAndThen { .. } => None,
                })
            })
        };
        let all: usize = going_on().map(|(_, cells, ..)| cells.len()).sum();
        // One of a few when there are very many: the nearest is then as near as another.
        let each = all.div_ceil(MOST_LOOKED_AT).max(1);
        for (chunk, cells, voice, whole) in going_on() {
            // How many each one looked at stands for.
            let stands = cells.len() as f32 / cells.len().div_ceil(each).max(1) as f32;
            let (mut nearest, mut count) = (None::<(Vec3, f32)>, 0.0);
            for &local in cells.iter().step_by(each) {
                let at = middle(chunk.block(local));
                let far = at.distance(eye);
                if far >= voice.sound.heard_from {
                    continue;
                }
                if nearest.is_none_or(|(_, nearest)| far < nearest) {
                    nearest = Some((at, far));
                }
                // Those far off count for less, as they are heard.
                count += (1.0 - far / voice.sound.heard_from) * stands / whole.max(1.0);
            }
            let Some((at, far)) = nearest else {
                continue;
            };
            let one = found.entry(voice.sound.name.clone()).or_insert_with(|| {
                let sound = Arc::clone(&voice.sound);
                let nearest = Nearest {
                    sound,
                    at,
                    loud: 0.0,
                };
                (nearest, far, 0.0)
            });
            if far < one.1 {
                (one.0.at, one.1) = (at, far);
            }
            one.2 += count;
        }
        self.going_on = (found.into_iter())
            .map(|(name, (nearest, _, count))| {
                // One alone is heard, many are louder, up to what its file says.
                let loud = 0.35 + 0.65 * count.clamp(0.0, 1.0).sqrt();
                (name, Nearest { loud, ..nearest })
            })
            .collect();
    }
}

pub(super) fn make(
    time: Res<'_, Time>,
    (world, blocks, looks): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Looks>),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    (mut makers, mut plays): (ResMut<'_, Makers>, ResMut<'_, Plays>),
) {
    // The world's own registry, or files read again.
    if blocks.is_changed() || looks.is_changed() {
        makers.table = looks.0.voices(&blocks.0);
        makers.around.clear();
        makers.going_on.clear();
    }
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    if makers.table.is_empty() {
        return;
    }
    makers.follow(block_at(eye), &world);
    let seconds = time.delta_secs().min(0.1);
    makers.draw(seconds, eye, &world, |play| plays.push(play));
    makers.since_s += time.delta_secs();
    if makers.since_s >= AGAIN_S {
        makers.since_s = 0.0;
        makers.look(eye);
    }
    for (name, one) in &makers.going_on {
        let told = GoesOn {
            sound: Arc::clone(&one.sound),
            at: Some(one.at),
            loud: one.loud,
            under: false,
        };
        plays.goes_on(format!("block {name}"), told);
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::ChunkStorage;

    use super::*;
    use crate::particles::tests::{BLOCK, registry};
    use crate::sounds::tests::{Said, load};

    fn makers(block: &str) -> Makers {
        let looks = load(&Said {
            sounds: &[("hum", r#"(files: ["hum"], heard_from: 10)"#)],
            blocks: &[("block", block)],
            ..Said::default()
        });
        Makers {
            table: looks.voices(&registry()),
            ..default()
        }
    }

    fn world(blocks: &[BlockPos]) -> VoxelWorld {
        let mut world = VoxelWorld::default();
        world.insert_chunk(blocks[0].chunk(), ChunkStorage::Uniform(BlockId::AIR));
        for &pos in blocks {
            world.set_block(pos, BLOCK);
        }
        world
    }

    const EYE: Vec3 = Vec3::new(4.5, 4.5, 4.5);

    #[test]
    fn those_that_say_the_same_are_one_from_the_nearest() {
        let mut makers =
            makers(r#"(textures: all("x"), sounds: (goes_on: [(sound: "hum", whole: 4)]))"#);
        let near = BlockPos::new(6, 4, 4);
        let alone = world(&[near]);
        for _ in 0..30 {
            makers.follow(block_at(EYE), &alone);
        }
        makers.look(EYE);
        let one = makers.going_on["t:hum"].clone();
        assert_eq!(one.at, middle(near));
        let many: Vec<BlockPos> = (4..9).map(|z| BlockPos::new(6, 4, z)).collect();
        let many = world(&many);
        for _ in 0..30 {
            makers.follow(block_at(EYE), &many);
        }
        makers.look(EYE);
        assert_eq!(makers.going_on.len(), 1);
        assert!(makers.going_on["t:hum"].loud > one.loud);
        // Out of what it is heard from: none.
        makers.look(EYE + Vec3::X * 40.0);
        assert!(makers.going_on.is_empty());
    }

    #[test]
    fn now_and_then_as_often_as_it_says() {
        let mut makers =
            makers(r#"(textures: all("x"), sounds: (given_off: [(sound: "hum", per_s: 2.0)]))"#);
        let world = world(&[BlockPos::new(6, 4, 4)]);
        for _ in 0..30 {
            makers.follow(block_at(EYE), &world);
        }
        let mut count = 0;
        for _ in 0..1000 {
            makers.draw(0.1, EYE, &world, |_| count += 1);
        }
        assert!((150..250).contains(&count), "{count} for 200");
        makers.draw(10.0, EYE + Vec3::X * 40.0, &world, |_| panic!("too far"));
    }
}
