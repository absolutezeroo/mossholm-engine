//! The scripted legs `tests/golden_trajectory.rs` pins and `benches/step_player.rs` measures: for
//! each way a body moves, a small world, a start and an input per tick. Included with `#[path]`:
//! a file directly in `tests/` would be built as a test of its own.
//!
//! The blocks are written here, not read from the game's pack: no change of the content moves a
//! golden.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::MoveInput;
use game_sim::{
    BodyMotion, FLY_SPEED_MAX, Modes, MoveAbilities, PlayerState, VoxelWorld, step_player,
};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos,
};

/// Ticks of a leg: 20 seconds.
pub const TICKS: u32 = 600;

/// A leg's world is this far from the origin on every axis, in blocks: the chunks `-1..=0`.
pub const HALF_WIDTH: i32 = 32;

/// How a leg's body moves, and through what.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Leg {
    /// Walking, sprinting, sneaking and jumping on even ground.
    Flat,
    /// The same among halves, stairs, thin covers, posts and full blocks.
    Shapes,
    /// The same on floors that slide, bounce, slow and carry.
    Surfaces,
    /// The same through blocks that hold, lift and can be climbed.
    Passages,
    /// Swimming in a fluid with a current, and climbing out of it on ledges.
    Fluid,
    /// Flying at several speeds in the world of [`Self::Shapes`], part of the time through it.
    Flight,
    /// Gliding down to the ground of [`Self::Flat`], letting itself fall now and then.
    Glide,
}

impl Leg {
    pub const ALL: [Self; 7] = [
        Self::Flat,
        Self::Shapes,
        Self::Surfaces,
        Self::Passages,
        Self::Fluid,
        Self::Flight,
        Self::Glide,
    ];

    /// The leg's world, of the blocks of [`registry`].
    pub fn world(self, registry: &BlockRegistry) -> VoxelWorld {
        let block = |name: &str| block(registry, name);
        let stone = block("stone");
        let scattered = ["slab", "stairs", "cover", "post", "stone"].map(block);
        let floors = ["stone", "ice", "drum", "mud", "belt"].map(block);
        let (web, draught, vine) = (block("web"), block("draught"), block("vine"));
        let levels: [BlockId; 8] = std::array::from_fn(|level| {
            block(&format!("water[fluid_falling=false,fluid_level={level}]"))
        });

        let mut world = VoxelWorld::default();
        for y in -1..=0 {
            for z in -1..=0 {
                for x in -1..=0 {
                    world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
                }
            }
        }
        for z in -HALF_WIDTH..HALF_WIDTH {
            for x in -HALF_WIDTH..HALF_WIDTH {
                let at = |y: i32| BlockPos::new(x, y, z);
                // One of eleven, never the same in two cells side by side.
                let spot = (x * 7 + z * 13).rem_euclid(11) as usize;
                // One of five, by squares of 3 x 3 cells.
                let patch = (x.div_euclid(3) + 2 * z.div_euclid(3)).rem_euclid(5) as usize;
                match self {
                    Self::Flat | Self::Glide => {
                        world.set_block(at(-1), stone);
                    }
                    Self::Shapes | Self::Flight => {
                        world.set_block(at(-1), stone);
                        if let Some(&shape) = scattered.get(spot) {
                            world.set_block(at(0), shape);
                        }
                    }
                    Self::Surfaces => {
                        world.set_block(at(-1), floors[patch]);
                    }
                    Self::Passages => {
                        world.set_block(at(-1), stone);
                        let (passage, height) = match patch {
                            0 => (web, 2),
                            1 => (draught, 5),
                            2 => (vine, 4),
                            _ => (BlockId::AIR, 0),
                        };
                        for y in 0..height {
                            world.set_block(at(y), passage);
                        }
                    }
                    Self::Fluid => {
                        world.set_block(at(-9), stone);
                        // Its surface falls from x = 8 to x = 0 and 16, and so on.
                        let surface = (x.rem_euclid(16) - 8).unsigned_abs().min(7) as usize;
                        for y in -8..0 {
                            if z.rem_euclid(9) == 0 {
                                world.set_block(at(y), stone);
                            } else {
                                let level = if y == -1 { surface } else { 0 };
                                world.set_fluid(at(y), levels[level]);
                            }
                        }
                    }
                }
            }
        }
        world
    }

    /// The input of tick `tick`: a walk in circles. A turn and the times a button is held have
    /// different lengths, so the circles stay around the start.
    pub fn input(self, tick: u32) -> MoveInput {
        let phase = |ticks: u32, of: u32| tick / ticks % of;
        let mut buttons = MoveInput::FORWARD;
        if phase(40, 2) == 1 {
            buttons |= MoveInput::LEFT;
        }
        let (mut yaw_per_tick, mut fly_speed, mut modes) = (546, 0, 0);
        match self {
            Self::Flat | Self::Shapes | Self::Surfaces | Self::Passages => {
                if tick % 23 < 3 {
                    buttons |= MoveInput::JUMP;
                }
                buttons |= match phase(50, 4) {
                    1 => MoveInput::SPRINT,
                    3 => MoveInput::SNEAK,
                    _ => 0,
                };
            }
            Self::Fluid => {
                buttons |= match phase(35, 4) {
                    1 => MoveInput::SPRINT,
                    3 => MoveInput::SNEAK,
                    _ => MoveInput::JUMP,
                };
            }
            Self::Glide => {
                yaw_per_tick = 1638;
                buttons |= match tick % 150 {
                    0..130 => MoveInput::JUMP,
                    130..140 => 0,
                    _ => MoveInput::SNEAK,
                };
            }
            Self::Flight => {
                yaw_per_tick = 1638;
                buttons |= MoveInput::FLY;
                buttons |= match phase(20, 2) {
                    0 => MoveInput::SNEAK,
                    _ => MoveInput::JUMP,
                };
                if phase(40, 4) == 2 {
                    buttons |= MoveInput::SPRINT;
                }
                fly_speed = match phase(80, 4) {
                    0 => 0,
                    1 => 2,
                    2 => -3,
                    _ => 1,
                };
                if (tick + 20) / 80 % 4 == 1 {
                    modes = MoveInput::NOCLIP;
                }
            }
        }
        MoveInput {
            yaw: (tick * yaw_per_tick % 65_536) as u16,
            buttons,
            fly_speed,
            modes,
            pitch: 0,
        }
    }

    /// The body that goes through it: the engine's own, which may glide in [`Self::Glide`].
    pub fn body(self) -> BodyMotion {
        let lent = if self == Self::Glide {
            Modes::GLIDE
        } else {
            Modes::NONE
        };
        BodyMotion {
            lent,
            ..BodyMotion::DEFAULT
        }
    }

    /// The state before each tick of the leg, then the one after the last: `TICKS + 1` of them.
    pub fn states(self, world: &VoxelWorld, registry: &BlockRegistry) -> Vec<PlayerState> {
        let flies = self == Self::Flight;
        let half = SUB_BLOCK_UNITS / 2;
        let height = if self == Self::Glide { 28 } else { 3 };
        let body = self.body();
        let mut state = PlayerState {
            pos: SubBlockPos::new(half, height * SUB_BLOCK_UNITS, 4 * SUB_BLOCK_UNITS + half),
            abilities: MoveAbilities {
                fly: flies,
                max_fly_speed: FLY_SPEED_MAX,
                noclip: flies,
                inert: false,
                aloft: false,
            },
            ..PlayerState::default()
        };
        let mut states = vec![state];
        for tick in 0..TICKS {
            step_player(&mut state, &body, self.input(tick), world, registry);
            states.push(state);
        }
        states
    }
}

/// The blocks of the legs.
#[expect(clippy::expect_used, reason = "a fixture: nothing runs without it")]
pub fn registry() -> BlockRegistry {
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "belt.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), carries(speed: 2)])",
            ),
            (
                "cover.ron",
                "(color: (1, 1, 1), opaque: false, components: [shape(collision: boxes([(0, 0, 0, \
                 16, 1, 16)]))])",
            ),
            (
                "draught.ron",
                "(color: (1, 1, 1), solid: false, opaque: false, components: [lift(speed: 5, \
                 time_ms: 1000)])",
            ),
            (
                "drum.ron",
                "(color: (1, 1, 1), components: [surface(bounce: 100)])",
            ),
            (
                "ice.ron",
                "(color: (1, 1, 1), components: [surface(slip: 980)])",
            ),
            (
                "mud.ron",
                "(color: (1, 1, 1), components: [surface(speed: 400, jump: 0)])",
            ),
            (
                "post.ron",
                "(color: (1, 1, 1), opaque: false, components: [shape(collision: boxes([(6, 0, 6, \
                 10, 24, 10)]), selection: boxes([(6, 0, 6, 10, 16, 10)]))])",
            ),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, \
                 8, 16)]))])",
            ),
            (
                "stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), half, corners, \
                 shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "vine.ron",
                "(color: (1, 1, 1), solid: false, opaque: false, components: [climbable()])",
            ),
            (
                "water.ron",
                "(color: (1, 1, 1), solid: false, opaque: false, placeable: false, components: \
                 [fluid(spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: \
                 4), motion: (half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: \
                 4.0, rise: 3.5, sink: 0.5, current: 1.4), contact: (breathable: false, damage: \
                 0, resets_fall: true))])",
            ),
            (
                "web.ron",
                "(color: (1, 1, 1), solid: false, opaque: false, components: [drag(speed: 200, \
                 fall: 1, rise: 1, jump: 0, sprint: false)])",
            ),
        ],
    )
    .expect("the legs' blocks load")
}

/// The id of the state `name` names, a type's default state for its bare name.
#[expect(clippy::expect_used, reason = "a fixture: nothing runs without it")]
fn block(registry: &BlockRegistry, name: &str) -> BlockId {
    registry
        .resolve_name(&format!("mossholm:{name}"))
        .and_then(|key| registry.id_of(&key))
        .expect("the legs name their own blocks")
}
