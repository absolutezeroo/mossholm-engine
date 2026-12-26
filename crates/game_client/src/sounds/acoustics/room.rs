//! The air around the ear ([`Room`]): filled from cell to cell on a background thread until it meets walls,
//! at most [`REACH`] blocks away. It says how open to the sky the place is, how large it is, what blocks
//! are around, and the way a sound has from each cell to the ear, around what is between them.

use std::collections::VecDeque;
use std::sync::Arc;

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_sim::VoxelWorld;
use game_voxel::light::{ChunkLight, SKY};
use game_voxel::{BlockId, BlockPos, Cell, ChunkPos, ChunkStorage, Face};

use super::{Wall, Walls, between};
use crate::coords::{block_at, block_min};
use crate::particles::Dice;
use crate::terrain::light::TerrainLight;

/// How far the air is followed, in blocks each way.
pub const REACH: i32 = 16;
/// The cells a side of what is looked at.
const SIDE: i32 = 2 * REACH + 1;
/// The steps from the ear over which the sky is looked for.
const SHELLS: usize = 12;
/// The cells of air around that make a place as large as they get.
const LARGE: f32 = 9000.0;
/// What is between a corner and the ear when it is in sight.
const IN_SIGHT: f32 = 0.3;

/// A chunk as it is held.
type Chunk = (
    Arc<ChunkStorage>,
    Option<Arc<ChunkStorage>>,
    Option<Arc<ChunkStorage>>,
    Option<Arc<ChunkLight>>,
);

/// The chunks around a cell, shared with the thread that reads them.
pub struct Held {
    first: ChunkPos,
    chunks: Vec<Option<Chunk>>,
}

impl Held {
    /// Those within [`REACH`] blocks of `ear`: three a side at most.
    pub fn around(ear: BlockPos, world: &VoxelWorld, light: Option<&TerrainLight>) -> Self {
        let center = ear.chunk();
        let first = ChunkPos::new(center.x - 1, center.y - 1, center.z - 1);
        let places = (0..27).map(|place| {
            ChunkPos::new(
                first.x + place % 3,
                first.y + place / 3 % 3,
                first.z + place / 9,
            )
        });
        let held = places.map(|pos| {
            Some((
                world.shared_chunk(pos)?.clone(),
                world.second_layer(pos).cloned(),
                world.fluid_layer(pos).cloned(),
                light.and_then(|light| light.shared_chunk(pos)).cloned(),
            ))
        });
        Self {
            first,
            chunks: held.collect(),
        }
    }

    /// What is at `pos`, the fluid in it, and the light of the sky there; `None` where nothing is held.
    fn at(&self, pos: BlockPos) -> Option<(Cell, BlockId, u8)> {
        let (chunk, local) = pos.split();
        let away = [
            chunk.x - self.first.x,
            chunk.y - self.first.y,
            chunk.z - self.first.z,
        ];
        if away.iter().any(|away| !(0..3).contains(away)) {
            return None;
        }
        let place = usize::try_from(away[0] + 3 * away[1] + 9 * away[2]).ok()?;
        let (blocks, seconds, fluids, light) = self.chunks.get(place)?.as_ref()?;
        let layer = |layer: &Option<Arc<ChunkStorage>>| {
            layer
                .as_ref()
                .map_or(BlockId::AIR, |layer| layer.get(local))
        };
        let cell = Cell {
            first: blocks.get(local),
            second: layer(seconds),
        };
        let sky = light.as_ref().map_or(0, |light| light.get(local)[SKY]);
        Some((cell, layer(fluids), sky))
    }
}

/// The air around the ear (module doc).
#[derive(Debug)]
pub struct Room {
    pub ear: BlockPos,
    /// The side of each cell the air came in by, plus 1, on its way from the ear; 0 for none.
    from: Vec<u8>,
    /// How many cells away from the ear, along the air's way.
    steps: Vec<u8>,
    reached: Vec<u16>,
    /// How open to the sky it is: 0 shut in, 1 on open land.
    pub open: f32,
    /// How large it is, 0 to 1.
    pub size: f32,
    /// How many of each state stand around the air, or lie in it.
    pub around: HashMap<BlockId, u32>,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            ear: BlockPos::new(0, 0, 0),
            from: Vec::new(),
            steps: Vec::new(),
            reached: Vec::new(),
            open: 0.0,
            size: 0.0,
            around: HashMap::default(),
        }
    }
}

/// How open to the sky a cell with that light of it is: what is right under a roof's edge is a little.
fn open_to_the_sky(sky: u8) -> f32 {
    match sky {
        15.. => 1.0,
        14 => 0.5,
        13 => 0.25,
        _ => 0.0,
    }
}

impl Room {
    /// The place of a cell in the lists.
    fn index(&self, pos: BlockPos) -> Option<usize> {
        let away = [
            pos.x - self.ear.x + REACH,
            pos.y - self.ear.y + REACH,
            pos.z - self.ear.z + REACH,
        ];
        if away.iter().any(|away| !(0..SIDE).contains(away)) {
            return None;
        }
        usize::try_from(away[0] + SIDE * (away[1] + SIDE * away[2])).ok()
    }

    fn cell_of(&self, index: u16) -> BlockPos {
        let index = i32::from(index);
        BlockPos::new(
            self.ear.x - REACH + index % SIDE,
            self.ear.y - REACH + index / SIDE % SIDE,
            self.ear.z - REACH + index / (SIDE * SIDE),
        )
    }

    /// Follows the air from `ear`.
    pub fn fill(ear: BlockPos, held: &Held, walls: &Walls) -> Self {
        let cells = (SIDE * SIDE * SIDE) as usize;
        let mut room = Self {
            ear,
            from: vec![0; cells],
            steps: vec![0; cells],
            ..Self::default()
        };
        // Each cell is read once, whatever the sides it is come to by.
        let mut read: Vec<Option<(Wall, bool, u8)>> = vec![None; cells];
        let mut look = |pos: BlockPos, index: usize, around: &mut HashMap<BlockId, u32>| {
            let slot = read.get_mut(index)?;
            if slot.is_none() {
                let (cell, fluid, sky) = held.at(pos)?;
                for part in cell.parts().chain([fluid]) {
                    if part != BlockId::AIR {
                        *around.entry(part).or_default() += 1;
                    }
                }
                *slot = Some((walls.cell(cell, fluid), fluid != BlockId::AIR, sky));
            }
            *slot
        };
        let Some(start) = room.index(ear) else {
            return room;
        };
        let Some((first, wet, _)) = look(ear, start, &mut room.around) else {
            return room;
        };
        let mut waiting = VecDeque::from([(ear, first, 0_u8)]);
        let mut open = [0.0_f32; SHELLS];
        // Its own: never come back to.
        room.from[start] = 7;
        while let Some((pos, wall, steps)) = waiting.pop_front() {
            if let Some(index) = room.index(pos) {
                room.reached.push(u16::try_from(index).unwrap_or(u16::MAX));
                let sky = look(pos, index, &mut room.around).map_or(0, |(.., sky)| sky);
                if let Some(open) = open.get_mut(usize::from(steps)) {
                    *open += open_to_the_sky(sky);
                }
            }
            for (side, &face) in Face::ALL.iter().enumerate() {
                let next = face.neighbor(pos);
                let Some(index) = room.index(next) else {
                    continue;
                };
                let Some((there, fluid, _)) = look(next, index, &mut room.around) else {
                    continue;
                };
                let axis = face
                    .offset()
                    .iter()
                    .position(|&part| part != 0)
                    .unwrap_or(0);
                let known = room.from.get(index).is_none_or(|&from| from != 0);
                // The surface of a fluid is where the air ends, from both sides.
                if known || wall.shut(axis) || there.shut(axis) || fluid != wet {
                    continue;
                }
                room.from[index] = side as u8 + 1;
                room.steps[index] = steps.saturating_add(1);
                waiting.push_back((next, there, steps.saturating_add(1)));
            }
        }
        let shells = open.iter().enumerate().skip(1).map(|(steps, open)| {
            // As many as there are on flat open land, the ear just over it.
            let steps = steps as f32;
            (open / (2.0 * steps * steps + 2.0 * steps + 1.0)).min(1.0)
        });
        room.open = shells.sum::<f32>() / (SHELLS - 1) as f32;
        room.size = (room.reached.len() as f32 / LARGE).cbrt().min(1.0);
        room
    }

    /// Whether the air goes from the ear to `pos`.
    fn reaches(&self, pos: BlockPos) -> Option<usize> {
        let index = self.index(pos)?;
        (*self.from.get(index)? != 0).then_some(index)
    }

    /// The way the air has from `at` to `ear`, when something is between them: the last corner in sight
    /// of the ear, and how long the way is. `None` when the air does not get there.
    pub fn way_around(
        &self,
        at: Vec3,
        ear: Vec3,
        wall_at: &impl Fn(BlockPos) -> Wall,
    ) -> Option<(Vec3, f32)> {
        let cell = block_at(at);
        // What makes the sound may fill its cell: then from the nearest beside it.
        let starts = [cell]
            .into_iter()
            .chain(Face::ALL.map(|face| face.neighbor(cell)));
        let near = starts.filter_map(|pos| Some((pos, self.reaches(pos)?)));
        let (mut pos, mut index) =
            near.min_by_key(|(_, index)| self.steps.get(*index).copied().unwrap_or(u8::MAX))?;
        let steps = f32::from(self.steps.get(index).copied().unwrap_or(0));
        let middle = |pos: BlockPos| block_min(pos) + Vec3::splat(0.5);
        while between(middle(pos), ear, wall_at) > IN_SIGHT {
            let side = usize::from(self.from.get(index).copied()?.checked_sub(1)?);
            let back = Face::ALL.get(side)?.offset();
            // Back toward the ear: against the way the air came.
            pos = BlockPos::new(pos.x - back[0], pos.y - back[1], pos.z - back[2]);
            index = self.reaches(pos)?;
        }
        let corner = middle(pos);
        // The cells are counted along the axes: nothing is as short, few things as long.
        let long = (ear.distance(corner) + corner.distance(at)).max(steps * 0.6);
        Some((corner, long))
    }

    /// A place the air goes to, from `low` to `high` blocks from the ear; `None` when a few tries find
    /// none.
    pub fn any(&self, low: f32, high: f32, dice: &mut Dice) -> Option<Vec3> {
        let ear = block_min(self.ear) + Vec3::splat(0.5);
        (0..24).find_map(|_| {
            let index = *self.reached.get(dice.below(self.reached.len()))?;
            let at = block_min(self.cell_of(index)) + Vec3::splat(0.5);
            (low..=high).contains(&at.distance(ear)).then_some(at)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::rock;
    use super::*;
    use crate::particles::tests::{BLOCK, OTHER, registry};
    use game_content::sounds::Sounds;

    const EAR: BlockPos = BlockPos::new(8, 8, 8);

    /// Chunks of `block` around the ear.
    fn world(block: BlockId) -> VoxelWorld {
        let mut world = VoxelWorld::default();
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::Uniform(block));
                }
            }
        }
        world
    }

    fn dig(world: &mut VoxelWorld, low: [i32; 3], high: [i32; 3]) {
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    world.set_block(BlockPos::new(x, y, z), BlockId::AIR);
                }
            }
        }
    }

    fn fill(world: &VoxelWorld) -> Room {
        let walls = Walls::new(&registry(), &Sounds::default());
        Room::fill(EAR, &Held::around(EAR, world, None), &walls)
    }

    #[test]
    fn a_shut_room_is_as_large_as_it_is() {
        let mut held = world(BLOCK);
        dig(&mut held, [6, 8, 6], [10, 10, 10]);
        held.set_block(BlockPos::new(5, 8, 8), OTHER);
        let room = fill(&held);
        assert_eq!(room.reached.len(), 75);
        // Its four walls, its floor and its ceiling.
        assert_eq!(room.around.get(&BLOCK), Some(&(2 * 25 + 4 * 15 - 1)));
        assert_eq!(room.around.get(&OTHER), Some(&1));
        assert_eq!(room.open, 0.0);
        assert!(room.size > 0.1 && room.size < 0.3, "{}", room.size);
        let whole = fill(&world(BlockId::AIR));
        assert_eq!(whole.reached.len(), (SIDE * SIDE * SIDE) as usize);
        assert_eq!(whole.size, 1.0);
    }

    /// From the opening, not through the wall.
    #[test]
    fn a_sound_comes_by_the_opening() {
        let mut held = world(BLOCK);
        dig(&mut held, [6, 8, 6], [10, 10, 10]);
        // A corridor that leaves by +X and turns to +Z, a room at its end.
        dig(&mut held, [11, 8, 8], [14, 9, 8]);
        dig(&mut held, [14, 8, 8], [14, 9, 18]);
        let room = fill(&held);
        let wall = |pos| match held.block(pos) {
            Some(BlockId::AIR) => Wall::OPEN,
            _ => rock(),
        };
        let ear = block_min(EAR) + Vec3::splat(0.5);
        let at = Vec3::new(14.5, 8.5, 17.5);
        assert!(between(at, ear, &wall) > 3.0);
        let (corner, long) = room.way_around(at, ear, &wall).unwrap();
        assert!((corner.x - 14.5).abs() < 0.1 && corner.z < 10.0, "{corner}");
        assert!((14.0..18.0).contains(&long), "{long}");
        // Where no air goes.
        assert_eq!(room.way_around(Vec3::new(8.5, 20.5, 8.5), ear, &wall), None);
        // Too far to know.
        assert_eq!(room.way_around(Vec3::splat(400.0), ear, &wall), None);
    }

    #[test]
    fn a_place_drawn_is_one_the_air_goes_to() {
        let mut held = world(BLOCK);
        dig(&mut held, [6, 8, 6], [10, 10, 10]);
        let (room, mut dice) = (fill(&held), Dice::new(3));
        for _ in 0..50 {
            let at = room.any(1.0, 3.0, &mut dice).unwrap();
            assert_eq!(held.block(block_at(at)), Some(BlockId::AIR));
        }
        assert_eq!(room.any(9.0, 12.0, &mut dice), None);
        assert_eq!(Room::default().any(0.0, 9.0, &mut dice), None);
    }
}
