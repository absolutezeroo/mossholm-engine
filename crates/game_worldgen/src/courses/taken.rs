//! What fluid is where, for what is laid after it: whether a place is far enough from all of it.

use std::collections::BTreeMap;

use game_voxel::WORLD_HALF_EXTENT;

use super::{Courses, segment::away};

/// Side of a square of the index, in blocks.
const CELL: i32 = 128;
/// The system of what belongs to none: a system is all the courses that leave by one mouth.
pub(super) const ALONE: u32 = super::Pool::ALONE;

/// Each body in every square it touches.
pub(super) struct Taken {
    bodies: Vec<Body>,
    cells: BTreeMap<(i32, i32), Vec<u32>>,
}

struct Body {
    from: (i32, i32),
    to: (i32, i32),
    /// How far its edge is from the line between the two.
    half: f32,
    /// Where its system leaves ([`systems`]), or [`ALONE`].
    system: u32,
}

/// The system of the reach that begins at each node: the node its last reach begins at.
pub(super) fn systems(courses: &Courses) -> BTreeMap<u32, u32> {
    let mut systems = BTreeMap::new();
    // From the sea up: what is below is known.
    for reach in courses.reaches() {
        let below = systems.get(&reach.to.node).copied();
        systems.insert(reach.from.node, below.unwrap_or(reach.from.node));
    }
    systems
}

/// The squares from `(x0, z0)` to `(x1, z1)`, `far` blocks wider.
fn cells((x0, z0): (i32, i32), (x1, z1): (i32, i32), far: f32) -> impl Iterator<Item = (i32, i32)> {
    let far = far.ceil() as i32 + 1;
    let span =
        move |a: i32, b: i32| (a.min(b) - far).div_euclid(CELL)..=(a.max(b) + far).div_euclid(CELL);
    span(z0, z1).flat_map(move |row| span(x0, x1).map(move |column| (column, row)))
}

impl Taken {
    /// Everything `courses` holds but its hollows ([`Courses::floods`]).
    pub(super) fn of(courses: &Courses) -> Self {
        let mut taken = Self {
            bodies: Vec::new(),
            cells: BTreeMap::new(),
        };
        let systems = systems(courses);
        let system = |node: u32| systems.get(&node).copied().unwrap_or(ALONE);
        for reach in courses.reaches() {
            let half = 0.5 * reach.from.width.max(reach.to.width);
            let (from, to) = (&reach.from, &reach.to);
            taken.add((from.x, from.z), (to.x, to.z), half, system(from.node));
        }
        for pool in courses.pools().iter().chain(courses.lone_pools()) {
            let middle = (pool.x, pool.z);
            taken.add(middle, middle, pool.radius, system(pool.node));
        }
        for fan in courses.fans() {
            for (from, to) in fan.lines() {
                taken.add(from, to, fan.half(), system(fan.node));
            }
        }
        taken
    }

    pub(super) fn add(&mut self, from: (i32, i32), to: (i32, i32), half: f32, system: u32) {
        let body = self.bodies.len() as u32;
        self.bodies.push(Body {
            from,
            to,
            half,
            system,
        });
        for cell in cells(from, to, half) {
            self.cells.entry(cell).or_default().push(body);
        }
    }

    /// Whether everything but what is of `system` is at least `far` blocks from `middle`, in the world.
    pub(super) fn is_clear(&self, middle: (i32, i32), far: f32, system: u32) -> bool {
        let border = WORLD_HALF_EXTENT - far.ceil() as i32 - 1;
        if middle.0.abs() >= border || middle.1.abs() >= border {
            return false;
        }
        // One that is nearer touches a square that `far` around the middle touches too.
        let near = cells(middle, middle, far).filter_map(|cell| self.cells.get(&cell));
        !near.flatten().any(|&body| {
            self.bodies.get(body as usize).is_some_and(|body| {
                (body.system == ALONE || body.system != system)
                    && away(middle, body.from, body.to) < far + body.half
            })
        })
    }
}
