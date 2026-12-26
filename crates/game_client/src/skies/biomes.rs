//! The biomes around the player ([`BiomeMaps`], ADR 0019): one map for each column of chunks held, as
//! the server names them in each of its chunks. A biome is its number among those the world's sky
//! lists, 0 for any other.
//!
//! [`BiomeShares`] is how much of the land near the player each is. It changes evenly with every step:
//! the columns counted are always the same ones, each for as much as it is near. It then follows over
//! some time, so that flying over a border, or being taken past it, makes no jump either.

use std::collections::HashMap;

use bevy::prelude::*;
use game_content::skies::looks::changes::Blend;
use game_protocol::ChunkBiomes;
use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos};

/// The biome of each column of the chunks held: a kilobyte at most for each column of chunks, and
/// the client holds only as many chunks as the view it was granted.
#[derive(Resource, Default, Debug)]
pub struct BiomeMaps {
    /// By the X and Z of a column of chunks.
    columns: HashMap<(i32, i32), Held>,
}

#[derive(Debug)]
struct Held {
    map: Map,
    /// The chunks held of the column, a bit each: a world is 32 chunks high.
    chunks: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Map {
    Uniform(u8),
    /// Row by row (`x + 32 z`).
    Columns(Box<[u8]>),
}

/// The bit of a chunk among those of its column.
fn bit(pos: ChunkPos) -> u32 {
    1 << pos.y.rem_euclid(32)
}

impl BiomeMaps {
    /// The chunk at `pos` is held, with `biomes`: those of its whole column, the last told.
    pub(crate) fn hold(&mut self, pos: ChunkPos, biomes: &ChunkBiomes) {
        let same = |map: &Map| matches!((map, biomes), (Map::Uniform(a), ChunkBiomes::Uniform(b)) if a == b);
        let known = self.columns.remove(&(pos.x, pos.z));
        let chunks = known.as_ref().map_or(0, |held| held.chunks) | bit(pos);
        let map = match known {
            Some(held) if same(&held.map) => held.map,
            _ => match biomes {
                ChunkBiomes::Uniform(biome) => Map::Uniform(*biome),
                ChunkBiomes::Runs(_) => Map::Columns(biomes.columns().into()),
            },
        };
        self.columns.insert((pos.x, pos.z), Held { map, chunks });
    }

    /// The chunk at `pos` is held no more.
    pub(crate) fn forget(&mut self, pos: ChunkPos) {
        let column = (pos.x, pos.z);
        if let Some(held) = self.columns.get_mut(&column) {
            held.chunks &= !bit(pos);
            if held.chunks == 0 {
                self.columns.remove(&column);
            }
        }
    }

    /// The biome of the block column `(x, z)`; `None` where no chunk is held.
    #[must_use]
    pub fn at(&self, x: i32, z: i32) -> Option<u8> {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        Some(match &self.columns.get(&(chunk.x, chunk.z))?.map {
            Map::Uniform(biome) => *biome,
            Map::Columns(biomes) => {
                let layer = (CHUNK_SIZE * CHUNK_SIZE) as usize;
                *biomes.get(local.index() % layer)?
            }
        })
    }
}

impl BiomeMaps {
    /// How much each biome counts for within `reach` blocks of `(x, z)`, the nearer the more: 1 in all,
    /// or nothing where no chunk is held.
    fn around(&self, x: f32, z: f32, reach: f32) -> Vec<(u8, f32)> {
        if !(x.is_finite() && z.is_finite()) {
            return Vec::new();
        }
        let mut found: Vec<(u8, f32)> = Vec::new();
        // The columns whose X and Z are multiples of `step`: some hundred, whatever the reach.
        let step = ((reach / 6.0) as i32).max(1);
        let steps = |from: f32| {
            let first = ((from - reach) / step as f32).ceil() as i32;
            let last = ((from + reach) / step as f32).floor() as i32;
            (first..=last).map(move |index| index.saturating_mul(step))
        };
        for at_x in steps(x) {
            for at_z in steps(z) {
                let far = (at_x as f32 - x).hypot(at_z as f32 - z);
                let counts = 1.0 - far / reach;
                if counts > 0.0
                    && let Some(biome) = self.at(at_x, at_z)
                {
                    add(&mut found, biome, counts);
                }
            }
        }
        if found.is_empty()
            && let Some(biome) = self.at(x.floor() as i32, z.floor() as i32)
        {
            found.push((biome, 1.0));
        }
        let whole: f32 = found.iter().map(|(_, counts)| counts).sum();
        for (_, counts) in &mut found {
            *counts /= whole;
        }
        found
    }
}

fn add(shares: &mut Vec<(u8, f32)>, biome: u8, share: f32) {
    match shares.iter_mut().find(|(other, _)| *other == biome) {
        Some((_, sum)) => *sum += share,
        None => shares.push((biome, share)),
    }
}

/// How much of the land around the player each biome is, followed over time.
#[derive(Resource, Default, Debug)]
pub struct BiomeShares(Vec<(u8, f32)>);

/// Under it, a biome left behind is forgotten.
const LEAST_SHARE: f32 = 0.002;

impl BiomeShares {
    /// Each biome and its share: 1 in all, but for what is forgotten; nothing before the first chunk.
    pub fn iter(&self) -> impl Iterator<Item = (u8, f32)> {
        self.0.iter().copied()
    }

    /// Goes toward `target`, `spent_s` later, two thirds of the way in `seconds`. The first ones are
    /// taken at once; where nothing is known, they stay.
    fn follow(&mut self, target: Vec<(u8, f32)>, spent_s: f32, seconds: f32) {
        if target.is_empty() {
            return;
        }
        if self.0.is_empty() || seconds <= 0.0 {
            self.0 = target;
            return;
        }
        let share = 1.0 - (-spent_s.max(0.0) / seconds).exp();
        for (biome, held) in &mut self.0 {
            let there = target.iter().find(|(other, _)| other == biome);
            *held += (there.map_or(0.0, |(_, share)| *share) - *held) * share;
        }
        for (biome, there) in &target {
            if self.0.iter().all(|(other, _)| other != biome) {
                self.0.push((*biome, there * share));
            }
        }
        let near = |biome: u8| target.iter().any(|(other, _)| *other == biome);
        self.0
            .retain(|&(biome, held)| held >= LEAST_SHARE || near(biome));
    }
}

/// Follows the biomes around the camera, as the world's look blends them.
pub(super) fn follow_biomes(
    maps: Res<'_, BiomeMaps>,
    look: Res<'_, BlendNow>,
    time: Res<'_, Time<Real>>,
    eyes: Query<'_, '_, &Transform, With<DistanceFog>>,
    mut shares: ResMut<'_, BiomeShares>,
) {
    let Some(eye) = eyes.iter().next() else {
        return;
    };
    let Blend { blocks, seconds } = look.0;
    let near = maps.around(eye.translation.x, eye.translation.z, blocks);
    shares.follow(near, time.delta_secs(), seconds);
}

/// How the look shown blends its biomes. Written by `skies::now`.
#[derive(Resource, Default, Debug)]
pub(super) struct BlendNow(pub Blend);

#[cfg(test)]
pub(super) mod tests {
    use game_protocol::BIOME_COLUMNS;

    use super::*;

    /// Shares as they are said.
    pub fn shares(list: &[(u8, f32)]) -> BiomeShares {
        BiomeShares(list.to_vec())
    }

    fn split_at(row: usize) -> ChunkBiomes {
        ChunkBiomes::of(&std::array::from_fn::<_, BIOME_COLUMNS, _>(|at| {
            u8::from(at / 32 >= row) + 1
        }))
    }

    #[test]
    fn a_column_tells_its_biome_while_one_of_its_chunks_is_held() {
        let mut maps = BiomeMaps::default();
        let (low, high) = (ChunkPos::new(-1, -16, 2), ChunkPos::new(-1, 15, 2));
        assert_eq!(maps.at(-1, 64), None);
        maps.hold(low, &split_at(10));
        maps.hold(high, &split_at(10));
        maps.hold(high, &split_at(10));
        // The chunk (-1, 2): x -32 to -1, z 64 to 95.
        assert_eq!(maps.at(-32, 64), Some(1));
        assert_eq!(maps.at(-1, 73), Some(1));
        assert_eq!(maps.at(-1, 74), Some(2));
        assert_eq!(maps.at(0, 74), None);
        maps.forget(high);
        assert_eq!(maps.at(-1, 74), Some(2), "the low one is held");
        // Not held: nothing to forget.
        maps.forget(ChunkPos::new(-1, 3, 2));
        maps.forget(low);
        assert_eq!(maps.at(-1, 74), None);
        assert!(maps.columns.is_empty());
    }

    /// Chunks all around, biome 1 west of X = 0 and 2 from there on.
    fn two_lands() -> BiomeMaps {
        let mut maps = BiomeMaps::default();
        for (x, z) in (-8..8).flat_map(|x| (-8..8).map(move |z| (x, z))) {
            let biome = if x < 0 { 1 } else { 2 };
            maps.hold(ChunkPos::new(x, 2, z), &ChunkBiomes::Uniform(biome));
        }
        maps
    }

    fn share(shares: &[(u8, f32)], biome: u8) -> f32 {
        let found = shares.iter().find(|(other, _)| *other == biome);
        found.map_or(0.0, |(_, share)| *share)
    }

    /// Walking over a border, one land gives way to the other a little at each step, and the two are
    /// always the whole.
    #[test]
    fn a_border_is_crossed_little_by_little() {
        let maps = two_lands();
        let mut last = 0.0;
        for step in 0..=1200 {
            let x = step as f32 * 0.05 - 30.0;
            let shares = maps.around(x, 3.3, 24.0);
            let two = share(&shares, 2);
            assert!((share(&shares, 1) + two - 1.0).abs() < 1e-4, "at {x}");
            assert!(
                (last - 1e-4..last + 0.01).contains(&two),
                "{last} then {two} at {x}"
            );
            last = two;
        }
        assert_eq!(maps.around(-30.0, 3.3, 24.0), [(1, 1.0)]);
        assert!((last - 1.0).abs() < 1e-4);
    }

    /// A single column of another land counts for next to nothing.
    #[test]
    fn a_speck_of_another_land_does_not_flicker() {
        let mut maps = two_lands();
        let mut speck = [2; BIOME_COLUMNS];
        speck[0] = 7;
        maps.hold(ChunkPos::new(1, 2, 0), &ChunkBiomes::of(&speck));
        for x in 0..64 {
            assert!(share(&maps.around(x as f32, 0.0, 24.0), 7) < 0.05, "at {x}");
        }
    }

    #[test]
    fn only_what_is_held_counts() {
        let maps = two_lands();
        assert!(BiomeMaps::default().around(0.0, 0.0, 24.0).is_empty());
        assert!(maps.around(f32::NAN, 0.0, 24.0).is_empty());
        assert!(maps.around(1e30, 0.0, 24.0).is_empty());
        // At the edge of what is held, the rest is not counted for anything.
        assert_eq!(maps.around(255.0, 0.0, 24.0), [(2, 1.0)]);
        // No reach: the column one is in.
        assert_eq!(maps.around(-0.5, 0.0, 0.0), [(1, 1.0)]);
    }

    /// Taken far away at once, the other land comes over some time; the first one is there at once.
    #[test]
    fn a_change_takes_its_time() {
        let mut shares = BiomeShares::default();
        shares.follow(vec![(1, 1.0)], 0.016, 1.5);
        assert_eq!(shares.0, [(1, 1.0)]);
        let mut last = 0.0;
        for _ in 0..600 {
            shares.follow(vec![(2, 1.0)], 0.016, 1.5);
            let two = share(&shares.0, 2);
            assert!(last <= two && two - last < 0.02);
            last = two;
        }
        assert!(last > 0.99);
        assert_eq!(shares.0.len(), 1, "the first is forgotten: {shares:?}");
        // Nothing known, as when the chunks are late: as it was.
        shares.follow(Vec::new(), 1.0, 1.5);
        assert_eq!(shares.0.len(), 1);
        shares.follow(vec![(3, 1.0)], 0.0, 0.0);
        assert_eq!(shares.0, [(3, 1.0)]);
    }

    #[test]
    fn the_last_map_told_is_the_columns() {
        let mut maps = BiomeMaps::default();
        let pos = ChunkPos::new(0, 0, 0);
        maps.hold(pos, &split_at(1));
        maps.hold(pos, &ChunkBiomes::Uniform(9));
        assert_eq!(maps.at(31, 31), Some(9));
        maps.hold(ChunkPos::new(0, 1, 0), &split_at(31));
        assert_eq!((maps.at(31, 30), maps.at(31, 31)), (Some(1), Some(2)));
    }
}
