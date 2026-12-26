//! How a place changes what is heard (ADR 0084): what each block takes of a sound and gives back
//! ([`Walls`]), the walk of a line through cells ([`march`]), what is between a sound and the ear
//! ([`walls`]), the air around the ear ([`room`]) and what comes back ([`echo`]). All of it only reads the
//! blocks the client holds, and none of it changes the game.

pub mod echo;
pub mod room;
pub mod walls;

use bevy::prelude::*;
use game_content::sounds::Sounds;
use game_sim::VoxelWorld;
use game_voxel::shape::{Box16, GRID, Shape};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell};

use crate::coords::block_at;

/// A block covers a side when it leaves less than this share of it free.
const COVERS: f32 = 0.9;
/// One that takes less than this lets the air's way through: a sound is not led around it.
const SHUTS: f32 = 0.5;
/// How much of a thin thing counts, seen from the side it covers: a panel takes half of what its whole
/// block would.
const THIN: f32 = 0.5;

/// What a cell does to a sound.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wall {
    /// How much it takes of one that goes along X, Y and Z through all of it: 1 as a block of rock.
    stops: [f32; 3],
    /// Whether the air's way is shut along each axis, a bit each.
    shuts: u8,
    /// How much it gives back of one that hits it, 0 to 1.
    pub echoes: f32,
}

impl Wall {
    pub const OPEN: Self = Self {
        stops: [0.0; 3],
        shuts: 0,
        echoes: 0.0,
    };

    /// Something shaped as `shape` that takes `muffles` of a sound and gives `echoes` back.
    fn of(shape: &Shape, muffles: f32, echoes: f32) -> Self {
        let boxes = shape.boxes();
        if boxes.is_empty() {
            return Self::OPEN;
        }
        let volume = (boxes.iter())
            .map(|one| {
                let sides = [0, 1, 2].map(|axis| {
                    f32::from(one.max[axis].min(GRID) - one.min[axis].min(GRID)) / f32::from(GRID)
                });
                sides.iter().product::<f32>()
            })
            .sum::<f32>()
            .min(1.0);
        let mut wall = Self {
            echoes,
            ..Self::OPEN
        };
        for axis in 0..3 {
            let covered = covered(boxes, axis);
            wall.stops[axis] = muffles * covered * volume.max(THIN);
            if covered >= COVERS && muffles >= SHUTS {
                wall.shuts |= 1 << axis;
            }
        }
        wall
    }

    /// A fluid that fills its cell: nothing goes around it, and it is no wall.
    fn of_fluid(muffles: f32) -> Self {
        Self {
            stops: [muffles; 3],
            ..Self::OPEN
        }
    }

    /// The two in one cell.
    fn and(self, other: Self) -> Self {
        Self {
            stops: [0, 1, 2].map(|axis| self.stops[axis] + other.stops[axis]),
            shuts: self.shuts | other.shuts,
            echoes: self.echoes.max(other.echoes),
        }
    }

    pub fn shut(self, axis: usize) -> bool {
        self.shuts & (1 << axis) != 0
    }

    /// How much it takes of a sound that goes along `way`, over a whole block.
    fn along(self, way: Vec3) -> f32 {
        let share = way * way;
        self.stops[0] * share.x + self.stops[1] * share.y + self.stops[2] * share.z
    }

    /// Whether a sound that enters it along `axis` comes back.
    fn turns(self, axis: usize) -> bool {
        self.stops[axis] >= 0.3 && self.echoes > 0.0
    }
}

/// How much of a side of the cell `boxes` cover, seen along `axis`.
fn covered(boxes: &[Box16], axis: usize) -> f32 {
    let (across, up) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut rows = [0_u16; GRID as usize];
    for one in boxes {
        let bits = (one.min[across]..one.max[across].min(GRID)).fold(0, |row, bit| row | 1 << bit);
        for row in one.min[up]..one.max[up].min(GRID) {
            if let Some(row) = rows.get_mut(usize::from(row)) {
                *row |= bits;
            }
        }
    }
    let count: u32 = rows.iter().map(|row| row.count_ones()).sum();
    count as f32 / (f32::from(GRID) * f32::from(GRID))
}

/// What every state of a world's blocks does to a sound, by its id.
#[derive(Default, Debug)]
pub struct Walls(Vec<Wall>);

impl Walls {
    pub fn new(blocks: &BlockRegistry, sounds: &Sounds) -> Self {
        let walls = blocks.ids().map(|id| {
            let (muffles, echoes) = sounds.walls_of(blocks, id);
            if id == BlockId::AIR {
                Wall::OPEN
            } else if blocks.fluid(id).is_some() {
                Wall::of_fluid(muffles)
            } else {
                Wall::of(blocks.collision(id), muffles, echoes)
            }
        });
        Self(walls.collect())
    }

    fn one(&self, id: BlockId) -> Wall {
        (self.0.get(usize::from(id.0)))
            .copied()
            .unwrap_or(Wall::OPEN)
    }

    /// A cell and the fluid in it.
    pub fn cell(&self, cell: Cell, fluid: BlockId) -> Wall {
        if cell == Cell::default() && fluid == BlockId::AIR {
            return Wall::OPEN;
        }
        (cell.parts().chain([fluid])).fold(Wall::OPEN, |wall, part| wall.and(self.one(part)))
    }

    /// The cell `pos` of `world`; open where nothing is held: what is not known takes nothing.
    pub fn at(&self, world: &VoxelWorld, pos: BlockPos) -> Wall {
        world.cell(pos).map_or(Wall::OPEN, |cell| {
            self.cell(cell, world.fluid(pos).unwrap_or(BlockId::AIR))
        })
    }
}

/// A cell a line goes through.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Step {
    pub pos: BlockPos,
    /// The axis it came in along, and whether it goes up it; `None` for the first.
    pub came: Option<(usize, bool)>,
    /// From how far to how far along the line, in blocks.
    pub begins: f32,
    pub ends: f32,
}

/// The most cells of a line.
const MOST_STEPS: usize = 1024;

/// Every cell of the line from `from` along `way`, of length 1, over `far` blocks, until `visit` says to
/// stop (`false`).
pub fn march(from: Vec3, way: Vec3, far: f32, mut visit: impl FnMut(Step) -> bool) {
    if !(from.is_finite() && way.is_finite() && far.is_finite()) || way == Vec3::ZERO {
        return;
    }
    let mut pos = block_at(from);
    let corner = [pos.x, pos.y, pos.z];
    // How far the next side of the cell is along the line, on each axis, and from one to the next.
    let mut next = [f32::INFINITY; 3];
    let mut each = [f32::INFINITY; 3];
    for axis in 0..3 {
        if way[axis] != 0.0 {
            let side = corner[axis] as f32 + if way[axis] > 0.0 { 1.0 } else { 0.0 };
            next[axis] = ((side - from[axis]) / way[axis]).max(0.0);
            each[axis] = way[axis].abs().recip();
        }
    }
    let (mut came, mut begins) = (None, 0.0);
    for _ in 0..MOST_STEPS {
        let axis = (0..3).fold(0, |least, axis| {
            if next[axis] < next[least] {
                axis
            } else {
                least
            }
        });
        let ends = next[axis].min(far);
        let step = Step {
            pos,
            came,
            begins,
            ends,
        };
        if !visit(step) || ends >= far {
            return;
        }
        let up = way[axis] > 0.0;
        let one = if up { 1 } else { -1 };
        match axis {
            0 => pos.x += one,
            1 => pos.y += one,
            _ => pos.z += one,
        }
        (came, begins) = (Some((axis, up)), ends);
        next[axis] += each[axis];
    }
}

/// How much is taken of a sound on the line between two points: the cells they are in do not count, one is
/// in or on them.
pub fn between(from: Vec3, to: Vec3, wall_at: &impl Fn(BlockPos) -> Wall) -> f32 {
    /// Past it nothing more is heard.
    const ALL: f32 = 12.0;
    let line = to - from;
    let far = line.length();
    let Some(way) = line.try_normalize() else {
        return 0.0;
    };
    let last = block_at(to);
    let mut taken = 0.0;
    march(from, way, far, |step| {
        if step.came.is_some() && step.pos != last {
            taken += wall_at(step.pos).along(way) * (step.ends - step.begins).min(1.0);
        }
        taken < ALL
    });
    taken.min(ALL)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A whole block of rock.
    pub fn rock() -> Wall {
        Wall::of(&Shape::full(), 1.0, 0.9)
    }

    fn of_box(min: [u8; 3], max: [u8; 3]) -> Wall {
        let shape = Shape::collision(vec![Box16 { min, max }]).unwrap();
        Wall::of(&shape, 1.0, 0.5)
    }

    #[test]
    fn a_line_goes_through_every_cell_on_its_way() {
        let line = |from: Vec3, way: Vec3, far| {
            let mut cells = Vec::new();
            march(from, way.normalize(), far, |step| {
                cells.push((step.pos.x, step.pos.y, step.pos.z));
                true
            });
            cells
        };
        assert_eq!(
            line(Vec3::splat(0.5), Vec3::X, 2.0),
            [(0, 0, 0), (1, 0, 0), (2, 0, 0)]
        );
        assert_eq!(
            line(Vec3::splat(0.5), Vec3::NEG_Y, 1.2),
            [(0, 0, 0), (0, -1, 0)]
        );
        // One axis at a time.
        let slanted = line(Vec3::new(0.5, 0.5, 0.4), Vec3::new(1.0, 0.0, -1.0), 2.0);
        for pair in slanted.windows(2) {
            let ((ax, _, az), (bx, _, bz)) = (pair[0], pair[1]);
            assert_eq!((ax - bx).abs() + (az - bz).abs(), 1, "{slanted:?}");
        }
        // No number, no way: nothing, and it ends.
        assert!(line(Vec3::splat(f32::NAN), Vec3::X, 2.0).is_empty());
        let mut count = 0;
        march(Vec3::ZERO, Vec3::X, 1e9, |_| {
            count += 1;
            true
        });
        assert_eq!(count, MOST_STEPS);
    }

    /// A panel shuts the way through it, not along it; a post shuts none.
    #[test]
    fn a_shape_takes_what_it_covers() {
        let panel = of_box([0, 0, 0], [3, 16, 16]);
        assert!(panel.shut(0) && !panel.shut(1) && !panel.shut(2));
        assert!((panel.along(Vec3::X) - 0.5).abs() < 1e-6);
        assert!(panel.along(Vec3::Z) < 0.15);
        let post = of_box([6, 0, 6], [10, 16, 10]);
        assert_eq!(post.shuts & 0b101, 0);
        assert!(post.along(Vec3::X) < 0.2);
        assert_eq!(rock().along(Vec3::new(0.6, 0.0, 0.8)), 1.0);
        // One that takes little is no wall for the air.
        let light = Wall::of(&Shape::full(), 0.12, 0.1);
        assert_eq!(light.shuts, 0);
    }

    #[test]
    fn what_is_between_counts_block_by_block() {
        let wall = |pos: BlockPos| {
            if (2..4).contains(&pos.x) {
                rock()
            } else {
                Wall::OPEN
            }
        };
        let from = Vec3::new(0.5, 0.5, 0.5);
        assert!((between(from, Vec3::new(8.5, 0.5, 0.5), &wall) - 2.0).abs() < 1e-4);
        assert_eq!(between(from, Vec3::new(1.5, 0.5, 0.5), &wall), 0.0);
        // The block that makes the sound does not muffle it, nor the one the ear is in.
        assert_eq!(between(from, Vec3::new(2.5, 0.5, 0.5), &wall), 0.0);
        assert_eq!(between(from, from, &wall), 0.0);
    }
}
