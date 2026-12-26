//! What blocks give off by themselves around the camera ([`Givers`]): the cells of the blocks that give
//! some are listed a chunk at a time, again when the chunk changed, and each frame a few of them are
//! drawn by lot. Whether something is over or under one is looked at then, not before: a change of the
//! blocks around costs nothing.

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::particles::{Given, Need};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, Face, LocalPos};

use super::Starts;
use super::dice::Dice;
use super::events::space_of;
use super::looks::Looks;
use super::pool::{Place, Start};
use crate::coords::{block_at, block_min};

/// The chunks looked at around the camera's, each way: 32 blocks at least.
const CHUNKS: i32 = 1;
/// The most cells drawn in a frame.
const MOST_DRAWN: f32 = 2048.0;

/// The cells of a layer of a chunk that hold a block of the table, by block.
#[derive(Default, Debug)]
struct Layer {
    /// What was read. Weak: what writes the chunk then makes another one of it, for the cost of a small
    /// allocation, and it is seen here that it is not the same.
    read: Option<Weak<ChunkStorage>>,
    cells: Vec<(BlockId, Vec<LocalPos>)>,
}

impl Layer {
    fn follows(&self, now: Option<&Arc<ChunkStorage>>) -> bool {
        match (&self.read, now) {
            (None, None) => true,
            (Some(read), Some(now)) => std::ptr::eq(read.as_ptr(), Arc::as_ptr(now)),
            _ => false,
        }
    }

    fn read(&mut self, now: Option<&Arc<ChunkStorage>>, table: &BTreeMap<BlockId, Vec<Given>>) {
        self.read = now.map(Arc::downgrade);
        self.cells.clear();
        let Some(now) = now else {
            return;
        };
        let known = now.palette();
        if known.is_some_and(|known| !known.iter().any(|block| table.contains_key(block))) {
            return;
        }
        let mut cells: BTreeMap<BlockId, Vec<LocalPos>> = BTreeMap::new();
        for local in LocalPos::all() {
            let block = now.get(local);
            if table.contains_key(&block) {
                cells.entry(block).or_default().push(local);
            }
        }
        self.cells = cells.into_iter().collect();
    }
}

/// The blocks around that give something off.
#[derive(Resource, Default)]
pub(super) struct Givers {
    table: BTreeMap<BlockId, Vec<Given>>,
    /// The blocks, then the fluids.
    chunks: HashMap<ChunkPos, [Layer; 2]>,
    /// The place around the camera looked at first: after the last one read, so that a chunk that
    /// changes every frame does not keep the others waiting.
    next: i32,
    dice: Dice,
}

impl Givers {
    /// Lists the chunks around `eye` again, one that changed at most.
    fn follow(&mut self, eye: BlockPos, world: &VoxelWorld) {
        let center = eye.chunk();
        let near = |pos: &ChunkPos| {
            [pos.x - center.x, pos.y - center.y, pos.z - center.z]
                .iter()
                .all(|away| away.abs() <= CHUNKS)
        };
        self.chunks.retain(|pos, _| near(pos));
        let side = 2 * CHUNKS + 1;
        let places = side * side * side;
        for step in 0..places {
            let place = (self.next + step) % places;
            let [x, y, z] = [place / (side * side), place / side % side, place % side];
            let away = [x, y, z].map(|axis| axis - CHUNKS);
            let pos = ChunkPos::new(center.x + away[0], center.y + away[1], center.z + away[2]);
            let now = [world.shared_chunk(pos), world.fluid_layer(pos)];
            let held = self.chunks.entry(pos).or_default();
            let mut read = false;
            for (layer, now) in held.iter_mut().zip(now) {
                if !layer.follows(now) {
                    layer.read(now, &self.table);
                    read = true;
                }
            }
            if read {
                self.next = (place + 1) % places;
                return;
            }
        }
    }

    /// Draws by lot what starts in `seconds`.
    fn draw(
        &mut self,
        seconds: f32,
        eye: Vec3,
        world: &VoxelWorld,
        blocks: &BlockRegistry,
        mut start: impl FnMut(Start),
    ) {
        let cells = || {
            let layers = self.chunks.iter().flat_map(|(&pos, layers)| {
                let cells = layers.iter().flat_map(|layer| &layer.cells);
                cells.map(move |(block, cells)| (pos, *block, cells))
            });
            layers.flat_map(|(pos, block, cells)| {
                let given = self.table.get(&block).into_iter().flatten();
                given.map(move |given| (pos, block, cells, given))
            })
        };
        let wanted = |cells: &[LocalPos], given: &Given| cells.len() as f32 * given.per_s * seconds;
        let total: f32 = cells().map(|(.., cells, given)| wanted(cells, given)).sum();
        let share = (MOST_DRAWN / total.max(1.0)).min(1.0);
        for (chunk, block, cells, given) in cells() {
            for _ in 0..self.dice.whole(wanted(cells, given) * share) {
                let Some(&local) = cells.get(self.dice.below(cells.len())) else {
                    continue;
                };
                let pos = chunk.block(local);
                let away = block_min(pos) + Vec3::splat(0.5);
                if away.distance(eye) > given.effect.seen_from {
                    continue;
                }
                if let Some(place) = place(given, block, pos, world, blocks, &mut self.dice) {
                    start(Start::new(&given.effect, place, Some(block)));
                }
            }
        }
    }
}

/// Where `block` at `pos` gives it off now; `None` when something it needs is not there.
fn place(
    given: &Given,
    block: BlockId,
    pos: BlockPos,
    world: &VoxelWorld,
    blocks: &BlockRegistry,
    dice: &mut Dice,
) -> Option<Place> {
    let face = given.faces.get(dice.below(given.faces.len())).copied();
    if let Some(face) = face.filter(|_| given.open) {
        let cell = world.cell(face.neighbor(pos))?;
        let kind = blocks.block_type(block);
        let shut =
            |part: BlockId| !blocks.collision(part).is_empty() || blocks.block_type(part) == kind;
        if cell.parts().any(shut) {
            return None;
        }
    }
    if !given.needs.iter().all(|need| met(need, pos, world)) {
        return None;
    }
    let (low, mut high) = space_of(blocks, block, pos);
    if let Some(fluid) = blocks.fluid(block) {
        high.y = low.y + f32::from(fluid.surface()) / 16.0;
    }
    let place = match face {
        Some(face) => Place::on(low, high, face),
        None => Place::space(low, high),
    };
    Some(match given.point {
        Some(point) => {
            let at = block_min(pos) + Vec3::from_array(point);
            Place {
                low: at,
                high: at,
                ..place
            }
        }
        None => place,
    })
}

fn met(need: &Need, pos: BlockPos, world: &VoxelWorld) -> bool {
    let is_one = |pos: BlockPos| {
        let parts = world.cell(pos).into_iter().flat_map(|cell| cell.parts());
        parts
            .chain(world.fluid(pos))
            .any(|part| need.of.contains(&part))
    };
    need.faces.iter().any(|&face: &Face| {
        let mut at = pos;
        (0..need.within).any(|_| {
            at = face.neighbor(at);
            is_one(at)
        })
    })
}

pub(super) fn give(
    (time, blocks, world): (Res<'_, Time>, Res<'_, Blocks>, Res<'_, VoxelWorld>),
    looks: Res<'_, Looks>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut givers: ResMut<'_, Givers>,
    mut starts: ResMut<'_, Starts>,
) {
    if looks.is_changed() || blocks.is_changed() {
        givers.table = looks.particles.given_off(&blocks.0);
        givers.chunks.clear();
    }
    if givers.table.is_empty() {
        return;
    }
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    givers.follow(block_at(eye), &world);
    let seconds = time.delta_secs().min(0.1);
    givers.draw(seconds, eye, &world, &blocks.0, |start| starts.push(start));
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use game_content::particles::Effect;

    use super::*;
    use crate::particles::tests::{BLOCK, FLUID, OTHER, plain, registry};

    const UNDER: BlockPos = BlockPos::new(4, 4, 4);

    /// A world of one chunk with `BLOCK` at [`UNDER`].
    fn world() -> VoxelWorld {
        let mut world = VoxelWorld::default();
        world.insert_chunk(UNDER.chunk(), ChunkStorage::Uniform(BlockId::AIR));
        world.set_block(UNDER, BLOCK);
        world
    }

    fn given(effect: &Arc<Effect>) -> Given {
        Given {
            effect: effect.clone(),
            per_s: 20.0,
            faces: &[Face::NegY],
            point: None,
            open: true,
            needs: Vec::new(),
        }
    }

    fn placed(given: &Given, world: &VoxelWorld) -> Option<Place> {
        place(given, BLOCK, UNDER, world, &registry(), &mut Dice::new(1))
    }

    /// It falls from under a block only where the cell below lets it.
    #[test]
    fn it_needs_the_way_free() {
        let given = given(&plain());
        let mut world = world();
        let place = placed(&given, &world).unwrap();
        assert!(
            place.low.y < 4.0 && place.high.y == place.low.y,
            "{place:?}"
        );
        assert_eq!((place.low.x, place.high.x), (4.0, 5.0));
        world.set_block(BlockPos::new(4, 3, 4), OTHER);
        assert_eq!(placed(&given, &world), None);
        let shut = Given {
            open: false,
            ..given
        };
        assert!(placed(&shut, &world).is_some());
    }

    /// What seeps: a fluid over the block, or over the one that is over it.
    #[test]
    fn it_needs_what_is_around_as_far_as_it_says() {
        let given = Given {
            needs: vec![Need {
                faces: &[Face::PosY],
                of: Arc::new(BTreeSet::from([FLUID])),
                within: 2,
            }],
            ..given(&plain())
        };
        let mut world = world();
        assert_eq!(placed(&given, &world), None);
        world.set_fluid(BlockPos::new(4, 7, 4), FLUID);
        assert_eq!(placed(&given, &world), None, "three blocks away");
        world.set_block(BlockPos::new(4, 5, 4), OTHER);
        world.set_fluid(BlockPos::new(4, 6, 4), FLUID);
        assert!(placed(&given, &world).is_some());
    }

    #[test]
    fn a_point_is_where_the_file_says() {
        let given = Given {
            point: Some([0.5, 0.75, 0.25]),
            ..given(&plain())
        };
        let place = placed(&given, &world()).unwrap();
        assert_eq!(place.low, Vec3::new(4.5, 4.75, 4.25));
        assert_eq!(place.high, place.low);
    }

    /// A chunk is listed again once it changed, whatever the way it was written.
    #[test]
    fn the_lists_follow_the_blocks() {
        let mut world = world();
        let mut givers = Givers {
            table: BTreeMap::from([(BLOCK, vec![given(&plain())])]),
            ..default()
        };
        let count = |givers: &mut Givers, world: &VoxelWorld| {
            for _ in 0..30 {
                givers.follow(UNDER, world);
            }
            let layers = givers.chunks.values().flatten();
            let cells = layers.flat_map(|layer| &layer.cells);
            cells.map(|(_, cells)| cells.len()).sum::<usize>()
        };
        assert_eq!(count(&mut givers, &world), 1);
        world.set_block(BlockPos::new(9, 9, 9), BLOCK);
        assert_eq!(count(&mut givers, &world), 2);
        world.set_block(UNDER, BlockId::AIR);
        assert_eq!(count(&mut givers, &world), 1);
        world.remove_chunk(UNDER.chunk());
        assert_eq!(count(&mut givers, &world), 0);
    }

    /// As many as the file says on average, from each block there is.
    #[test]
    fn it_gives_as_often_as_it_says() {
        let world = world();
        let mut givers = Givers {
            table: BTreeMap::from([(BLOCK, vec![given(&plain())])]),
            ..default()
        };
        for _ in 0..30 {
            givers.follow(UNDER, &world);
        }
        let mut count = 0;
        let eye = Vec3::splat(4.5);
        for _ in 0..1000 {
            givers.draw(0.01, eye, &world, &registry(), |_| count += 1);
        }
        assert!((150..250).contains(&count), "{count} for 200");
        let far = Vec3::splat(400.0);
        givers.draw(10.0, far, &world, &registry(), |_| panic!("too far"));
    }
}
