//! The ordinary player's movement, pinned (INV-05, ADR 0055): scripted inputs through every
//! movement rule, against the trajectories recorded in `golden/movement_rules.txt` before
//! bodies became data. A change that moves the player by one unit, in one tick, fails here,
//! where two runs of the same build would agree with each other.
//!
//! The blocks are this file's own, so the shipped packs may change without touching it.
//!
//! When it fails, the trajectories of this build are written beside the test binaries (the
//! message says where). The recorded file is only replaced by a human, after reading why the
//! movement changed (INV-15).
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test]: the values are small and known"
)]

use std::fmt::Write as _;
use std::sync::LazyLock;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::MoveInput;
use game_sim::{
    AirMotion, BodyMotion, ClimbMotion, FLY_SPEED_MAX, FallMotion, Feels, FlyMotion, JumpMotion,
    Modes, MoveAbilities, MoveState, PlayerState, SwimMotion, VoxelWorld, WalkMotion, step_player,
};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos,
};

const GOLDEN: &str = include_str!("golden/movement_rules.txt");

const U: i32 = SUB_BLOCK_UNITS;
const NONE: u8 = 0;
const F: u8 = MoveInput::FORWARD;
const B: u8 = MoveInput::BACK;
const L: u8 = MoveInput::LEFT;
const R: u8 = MoveInput::RIGHT;
const JUMP: u8 = MoveInput::JUMP;
const SPRINT: u8 = MoveInput::SPRINT;
const SNEAK: u8 = MoveInput::SNEAK;
const FLY: u8 = MoveInput::FLY;

/// The loaded cells on each axis: chunks -1 and 0.
const LOADED: std::ops::Range<i32> = -32..32;

static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    const WATER: &str = "(color: (1, 1, 1), solid: false, opaque: false, breakable: false, \
        placeable: false, components: [fluid(spread: (delay_ms: 250, drain_delay_ms: 100, \
        drop_off: 1, slope_search: 4), motion: (half_life_ms: 155, sprint_half_life_ms: 329, \
        swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5, current: 1.4), contact: (breathable: \
        false, damage: 0, resets_fall: true))])";
    let mut files: Vec<(String, String)> = [
        ("air", "(solid: false, opaque: false, color: (0, 0, 0))"),
        ("stone", "(color: (1, 1, 1))"),
        (
            "half",
            "(color: (1, 1, 1), opaque: false, components: [half_cell, shape(collision: \
             boxes([(0, 0, 0, 16, 8, 16)]))])",
        ),
        (
            "ice",
            "(color: (1, 1, 1), components: [surface(slip: 980)])",
        ),
        (
            "mud",
            "(color: (1, 1, 1), components: [surface(speed: 400, jump: 500, sprint: false)])",
        ),
        (
            "drum",
            "(color: (1, 1, 1), components: [surface(bounce: 80, sneak_bounce: 30, bounce_max: \
             4.0)])",
        ),
        (
            "vine",
            "(color: (1, 1, 1), solid: false, opaque: false, components: [climbable()])",
        ),
        (
            "slope",
            "(color: (1, 1, 1), components: [orientable(family: horizontal), shape(collision: \
             ramp(from: 0, to: 16))])",
        ),
        (
            "web",
            "(color: (1, 1, 1), solid: false, opaque: false, components: [drag(speed: 200, fall: \
             1, rise: 1, jump: 0, sprint: false)])",
        ),
        (
            "belt",
            "(color: (1, 1, 1), components: [orientable(family: horizontal), carries(speed: 2)])",
        ),
        (
            "draft",
            "(color: (1, 1, 1), solid: false, opaque: false, components: [lift(speed: 5, \
             time_ms: 1000)])",
        ),
        (
            "wind",
            "(color: (1, 1, 1), solid: false, opaque: false, components: [lift(speed: 3, \
             direction: right, time_ms: 400)])",
        ),
        ("water", WATER),
    ]
    .iter()
    .map(|(name, text)| (format!("{name}.ron"), (*text).to_owned()))
    .collect();
    files.sort();
    game_content::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
});

/// The default state of `name`.
fn id(name: &str) -> BlockId {
    let name = format!("mossholm:{name}");
    REGISTRY
        .id_of(&name)
        .or_else(|| REGISTRY.default_state(REGISTRY.type_of(&name)?))
        .unwrap_or_else(|| panic!("no {name}"))
}

/// The water state of `level` that does not fall.
fn water(level: u8) -> BlockId {
    REGISTRY
        .ids()
        .find(|&id| {
            REGISTRY
                .fluid(id)
                .is_some_and(|state| state.level == level && !state.falling)
        })
        .unwrap_or_else(|| panic!("no water of level {level}"))
}

/// The loaded chunks with a floor of `floor` whose top is y = 0.
fn floor_of(floor: &str) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    fill(&mut world, LOADED, -1..0, LOADED, floor);
    world
}

fn fill(
    world: &mut VoxelWorld,
    x: std::ops::Range<i32>,
    y: std::ops::Range<i32>,
    z: std::ops::Range<i32>,
    block: &str,
) {
    let block = id(block);
    for z in z {
        for y in y.clone() {
            for x in x.clone() {
                world.set_block(BlockPos::new(x, y, z), block);
            }
        }
    }
}

/// A script's segment: an input held for some ticks.
type Held = (u32, MoveInput);

fn keys(ticks: u32, buttons: u8) -> Held {
    turned(ticks, 0, buttons)
}

fn turned(ticks: u32, yaw: u16, buttons: u8) -> Held {
    let input = MoveInput {
        yaw,
        buttons,
        ..MoveInput::default()
    };
    (ticks, input)
}

/// `buttons` while flying at `level`, with `modes`.
fn flown(ticks: u32, buttons: u8, level: i8, modes: u8) -> Held {
    let input = MoveInput {
        buttons: buttons | FLY,
        fly_speed: level,
        modes,
        ..MoveInput::default()
    };
    (ticks, input)
}

/// A player at the middle of the cell column (0, 0), `y` units up.
fn at(y: i32, on_ground: bool) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(U / 2, y, U / 2),
        movement: MoveState {
            on_ground,
            coyote_ticks: if on_ground {
                BodyMotion::DEFAULT.jump.coyote_ticks
            } else {
                0
            },
            ..MoveState::default()
        },
        ..PlayerState::default()
    }
}

fn flier(y: i32, max_fly_speed: i8, noclip: bool) -> PlayerState {
    PlayerState {
        abilities: MoveAbilities {
            fly: true,
            max_fly_speed,
            noclip,
            inert: false,
            aloft: false,
        },
        ..at(y, false)
    }
}

struct Scenario {
    name: String,
    world: VoxelWorld,
    start: PlayerState,
    script: Vec<Held>,
    /// One tick in this many is written; every tick is in the digest.
    every: u32,
}

impl Scenario {
    fn new(name: &str, world: VoxelWorld, start: PlayerState, script: Vec<Held>) -> Self {
        Self {
            name: name.to_owned(),
            world,
            start,
            script,
            every: 5,
        }
    }

    /// The state of the engine's own body after each tick.
    fn run(&self) -> Vec<PlayerState> {
        self.run_as(&BodyMotion::DEFAULT)
    }

    /// The state of `body` after each tick.
    fn run_as(&self, body: &BodyMotion) -> Vec<PlayerState> {
        let mut state = self.start;
        let mut states = Vec::new();
        for (ticks, input) in &self.script {
            for _ in 0..*ticks {
                step_player(&mut state, body, *input, &self.world, &REGISTRY);
                states.push(state);
            }
        }
        states
    }
}

/// Every number of a state that a tick may change.
fn numbers(state: &PlayerState) -> [i32; 11] {
    let movement = state.movement;
    [
        state.pos.x,
        state.pos.y,
        state.pos.z,
        state.vel.x,
        state.vel.y,
        state.vel.z,
        i32::from(movement.on_ground),
        i32::from(movement.coyote_ticks),
        i32::from(movement.jump_buffer_ticks),
        i32::from(movement.prev_buttons),
        i32::from(movement.prev_modes),
    ]
}

/// The scenarios' trajectories as the recorded file holds them.
fn record(scenarios: &[Scenario]) -> String {
    let mut text = String::new();
    for scenario in scenarios {
        let states = scenario.run();
        // FNV-1a over every tick.
        let mut digest = 0xcbf2_9ce4_8422_2325_u64;
        writeln!(text, "{}", scenario.name).unwrap();
        for (tick, state) in (1_u32..).zip(&states) {
            let numbers = numbers(state);
            for byte in numbers.iter().flat_map(|number| number.to_le_bytes()) {
                digest = (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
            if tick % scenario.every == 0 {
                let numbers = numbers.map(|number| number.to_string()).join(" ");
                writeln!(text, "  {tick}: {numbers}").unwrap();
            }
        }
        writeln!(text, "  {} ticks, digest {digest:016x}", states.len()).unwrap();
    }
    text
}

fn walking() -> Vec<Scenario> {
    let mut turning = Vec::new();
    for turn in 0..14_u16 {
        turning.push(turned(5, turn.wrapping_mul(0x1b31), F | SPRINT));
    }
    let mut corridor = floor_of("stone");
    fill(&mut corridor, LOADED, 0..3, -6..-5, "stone");
    let mut low = floor_of("stone");
    fill(&mut low, LOADED, 2..3, LOADED, "stone");
    // Up a half block, a block, down a half block, down to the floor, then a wall.
    let mut steps = floor_of("stone");
    fill(&mut steps, LOADED, 0..1, -4..-3, "half");
    fill(&mut steps, LOADED, 0..1, -7..-4, "stone");
    fill(&mut steps, LOADED, 0..1, -9..-7, "half");
    fill(&mut steps, LOADED, 0..2, -14..-13, "stone");
    let mut far = at(0, true);
    far.pos.z = -29 * U;
    vec![
        Scenario::new(
            "walk, stop, back, sideways, diagonal",
            floor_of("stone"),
            at(0, true),
            vec![
                keys(20, F),
                keys(15, NONE),
                keys(12, B),
                keys(12, L),
                keys(12, F | R),
                keys(10, F | B | L),
                keys(10, NONE),
            ],
        ),
        Scenario::new(
            "sprint and sneak",
            floor_of("stone"),
            at(0, true),
            vec![
                keys(20, F | SPRINT),
                keys(20, F | SNEAK),
                keys(10, B | SPRINT | SNEAK),
                keys(20, B | L | SPRINT),
                keys(10, NONE),
            ],
        ),
        Scenario::new(
            "sprint while turning",
            floor_of("stone"),
            at(0, true),
            turning,
        ),
        Scenario::new(
            "slide along a wall",
            corridor,
            at(0, true),
            vec![turned(60, 0x1400, F | SPRINT), turned(20, 0x1400, F | JUMP)],
        ),
        Scenario::new(
            "steps up and down, then a wall",
            steps.clone(),
            at(0, true),
            vec![keys(110, F)],
        ),
        Scenario::new(
            "steps sneaking, then jumping",
            steps,
            at(0, true),
            vec![
                keys(110, F | SNEAK),
                keys(12, F | JUMP),
                keys(12, F | SPRINT),
                keys(30, F | SPRINT | JUMP),
            ],
        ),
        Scenario::new(
            "jumps, held, released, sprinting",
            floor_of("stone"),
            at(0, true),
            vec![
                keys(2, JUMP),
                keys(24, NONE),
                keys(40, JUMP),
                keys(5, F | SPRINT),
                keys(20, F | SPRINT | JUMP),
                keys(3, F | SPRINT),
                keys(20, B | JUMP),
            ],
        ),
        Scenario::new(
            "jump under a ceiling",
            low,
            at(0, true),
            vec![
                keys(12, JUMP),
                keys(3, NONE),
                keys(12, F | JUMP),
                keys(5, NONE),
            ],
        ),
        Scenario::new(
            "into an unloaded chunk and back",
            floor_of("stone"),
            far,
            vec![keys(30, F | SPRINT), keys(15, B)],
        ),
    ]
}

/// JUMP pressed at each tick around the edge of a drop, and around a landing: some presses
/// still jump, the later or earlier ones do not.
fn jump_timings() -> Vec<Scenario> {
    let mut drop = floor_of("stone");
    fill(&mut drop, LOADED, 0..4, -2..32, "stone");
    let at_the_edge = (16..=26).map(|tick| {
        Scenario::new(
            &format!("jump {tick} ticks into a walk off an edge"),
            drop.clone(),
            at(4 * U, true),
            vec![keys(tick, F), keys(2, F | JUMP), keys(40 - tick, F)],
        )
    });
    let before_landing = (10..=20).map(|tick| {
        Scenario::new(
            &format!("jump again {tick} ticks after a jump"),
            floor_of("stone"),
            at(0, true),
            vec![keys(1, JUMP), keys(tick, NONE), keys(20, JUMP)],
        )
    });
    at_the_edge.chain(before_landing).collect()
}

fn on_blocks() -> Vec<Scenario> {
    let mut climb = floor_of("stone");
    fill(&mut climb, LOADED, 0..6, -2..-1, "stone");
    fill(&mut climb, 0..1, 0..6, -1..0, "vine");
    let mut web = floor_of("stone");
    fill(&mut web, LOADED, 0..3, -6..-2, "web");
    let mut draft = floor_of("stone");
    fill(&mut draft, LOADED, 0..8, -4..4, "draft");
    let mut wind = floor_of("stone");
    fill(&mut wind, LOADED, 0..4, -20..4, "wind");
    vec![
        Scenario::new(
            "slippery floor",
            floor_of("ice"),
            at(0, true),
            vec![
                keys(40, F | SPRINT),
                keys(30, NONE),
                keys(20, B),
                keys(15, B | JUMP),
                keys(20, SNEAK | R),
            ],
        ),
        Scenario::new(
            "slow floor",
            floor_of("mud"),
            at(0, true),
            vec![
                keys(20, F | SPRINT),
                keys(15, F | JUMP),
                keys(10, F | SNEAK),
            ],
        ),
        Scenario::new(
            "bouncing floor",
            floor_of("drum"),
            at(6 * U, false),
            vec![keys(90, NONE), keys(30, F | JUMP), keys(60, F)],
        ),
        Scenario::new(
            "bouncing floor while sneaking",
            floor_of("drum"),
            at(6 * U, false),
            vec![keys(70, SNEAK)],
        ),
        Scenario::new(
            "climb",
            climb,
            at(0, true),
            vec![
                keys(45, F),
                keys(8, NONE),
                keys(8, SNEAK),
                keys(25, JUMP),
                keys(8, L),
                keys(30, NONE),
            ],
        ),
        Scenario::new(
            "slowed inside blocks",
            web,
            at(0, true),
            vec![
                keys(60, F | SPRINT),
                keys(15, F | JUMP),
                keys(15, NONE),
                keys(20, B | L),
            ],
        ),
        Scenario::new(
            "carrying floor",
            floor_of("belt"),
            at(0, true),
            vec![
                keys(15, NONE),
                keys(15, F),
                keys(15, B | SPRINT),
                keys(10, R | SNEAK),
                keys(12, JUMP),
                keys(12, NONE),
            ],
        ),
        Scenario::new(
            "updraft",
            draft,
            at(0, true),
            vec![keys(50, NONE), keys(20, SNEAK), keys(30, F), keys(30, NONE)],
        ),
        Scenario::new(
            "side wind",
            wind,
            at(0, true),
            vec![keys(20, NONE), keys(20, F), keys(20, L), keys(20, R | JUMP)],
        ),
    ]
}

/// On ramps: up to a floor three blocks higher and back down, across, and jumping up.
fn on_slopes() -> Vec<Scenario> {
    let mut hill = floor_of("stone");
    let slope = REGISTRY.id_of("mossholm:slope[facing=south]").unwrap();
    for step in 0..3 {
        fill(&mut hill, LOADED, step..step + 1, -20..-2 - step, "stone");
        for x in LOADED {
            hill.set_block(BlockPos::new(x, step, -2 - step), slope);
        }
    }
    let up = |name, script| Scenario::new(name, hill.clone(), at(0, true), script);
    vec![
        up(
            "up a slope and back down",
            vec![
                keys(40, F),
                keys(20, NONE),
                keys(40, F | SPRINT),
                keys(130, B),
            ],
        ),
        up(
            "across a slope",
            vec![
                turned(50, 1 << 13, F),
                turned(40, 1 << 15, F | SNEAK),
                turned(40, 5 << 13, F),
            ],
        ),
        up(
            "jumping up a slope",
            vec![keys(70, F | SPRINT | JUMP), keys(20, F)],
        ),
    ]
}

fn in_fluids() -> Vec<Scenario> {
    // A pool 10 deep whose surface is under y = 0, and a bank at z = -6.
    let mut pool = floor_of("air");
    fill(&mut pool, LOADED, -11..-10, LOADED, "stone");
    fill(&mut pool, LOADED, -11..0, -32..-6, "stone");
    let mut stream = floor_of("stone");
    let mut shallow = floor_of("stone");
    for z in LOADED {
        for x in LOADED {
            if z >= -6 {
                for y in -10..0 {
                    pool.set_fluid(BlockPos::new(x, y, z), water(0));
                }
            }
            shallow.set_fluid(BlockPos::new(x, 0, z), water(6));
            let level = u8::try_from(x.rem_euclid(8)).unwrap();
            stream.set_fluid(BlockPos::new(x, 0, z), water(level));
        }
    }
    vec![
        Scenario::new(
            "swim, sprint, rise, sink",
            pool.clone(),
            at(-5 * U, false),
            vec![
                keys(20, NONE),
                keys(15, F),
                keys(15, B | SPRINT),
                keys(30, JUMP),
                keys(25, SNEAK),
                keys(15, R | JUMP | SNEAK),
                keys(20, NONE),
            ],
        ),
        Scenario::new(
            "out of a pool over its bank",
            pool,
            at(-2 * U, false),
            vec![keys(90, F | JUMP), keys(20, F), keys(10, NONE)],
        ),
        Scenario::new(
            "wade and jump",
            shallow,
            at(0, true),
            vec![keys(15, F), keys(20, F | JUMP), keys(20, F | SPRINT)],
        ),
        Scenario::new(
            "carried by a current",
            stream,
            at(0, true),
            vec![keys(30, NONE), keys(20, L), keys(20, F), keys(20, JUMP)],
        ),
    ]
}

fn flying() -> Vec<Scenario> {
    let mut walled = floor_of("stone");
    fill(&mut walled, LOADED, 0..12, -8..-4, "stone");
    let noclip = MoveInput::NOCLIP;
    vec![
        Scenario::new(
            "fly up, along, sprinting, down, land",
            floor_of("stone"),
            flier(0, 0, false),
            vec![
                flown(20, JUMP, 0, 0),
                flown(15, F, 0, 0),
                flown(12, B | SPRINT, 0, 0),
                flown(15, NONE, 0, 0),
                flown(10, L | R | JUMP | SNEAK, 0, 0),
                flown(45, SNEAK, 0, 0),
                keys(10, F),
            ],
        ),
        Scenario::new(
            "fly speed levels",
            floor_of("stone"),
            flier(8 * U, 3, false),
            vec![
                flown(20, F, -4, 0),
                flown(20, B, -1, 0),
                flown(8, F | JUMP, 2, 0),
                // Asks for more than it is granted.
                flown(6, B | SPRINT, 6, 0),
                flown(10, SNEAK, 3, 0),
                flown(10, NONE, 0, 0),
                keys(40, NONE),
            ],
        ),
        Scenario::new(
            "the fastest flight, into unloaded chunks",
            floor_of("stone"),
            flier(4 * U, FLY_SPEED_MAX, false),
            vec![
                flown(3, F | R | JUMP | SPRINT, 6, 0),
                flown(12, B | L | SPRINT, 6, 0),
            ],
        ),
        Scenario::new(
            "through a wall and released inside it",
            walled,
            flier(2 * U, 0, true),
            vec![
                flown(20, F, 0, noclip),
                keys(10, NONE),
                keys(15, F | SPRINT),
                flown(20, F, 0, noclip),
                keys(20, NONE),
            ],
        ),
        Scenario::new(
            "flying asked without the ability",
            floor_of("stone"),
            at(0, true),
            vec![flown(10, F | JUMP, 3, noclip), flown(20, SNEAK, 0, noclip)],
        ),
    ]
}

/// Inputs drawn from a seed over a world of every block: the combinations no script thought of.
fn wandering() -> Vec<Scenario> {
    // A linear congruential generator (Knuth's MMIX constants); its high bits are used.
    let mut seed = 1_u64;
    let mut draw = move |below: u32| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        u32::try_from(seed >> 33).unwrap() % below
    };
    let mut world = floor_of("stone");
    let floors = ["stone", "stone", "ice", "mud", "drum", "belt"];
    let covers = [
        "stone", "half", "half", "vine", "web", "draft", "wind", "water",
    ];
    // Patches of two cells: a body stays a few ticks on each, and goes over many.
    for z in -16..16 {
        for x in -16..16 {
            let patch = |from: i32| from * 2..from * 2 + 2;
            let floor = floors[draw(6) as usize];
            fill(&mut world, patch(x), -1..0, patch(z), floor);
            // The start stays free.
            if draw(3) == 0 && (x, z) != (0, 0) {
                let height = i32::try_from(1 + draw(2)).unwrap();
                match covers[draw(8) as usize] {
                    "water" => {
                        for z in patch(z) {
                            for x in patch(x) {
                                world.set_fluid(BlockPos::new(x, 0, z), water(0));
                            }
                        }
                    }
                    // A half on a half would be a cell of two parts.
                    "half" => fill(&mut world, patch(x), 0..1, patch(z), "half"),
                    cover => fill(&mut world, patch(x), 0..height, patch(z), cover),
                }
            }
        }
    }
    // Nothing leaves the loaded chunks on foot.
    for edge in [-32..-31, 31..32] {
        fill(&mut world, edge.clone(), 0..12, LOADED, "stone");
        fill(&mut world, LOADED, 0..12, edge, "stone");
    }
    let mut script = |segments: u32, mask: u8, modes: u8| -> Vec<Held> {
        // Turned a little at a time: a new direction each time would go round in circles.
        let mut yaw = 0_u16;
        (0..segments)
            .map(|_| {
                // Forward more often than not, or the walk goes nowhere.
                let often = if draw(4) == 0 { NONE } else { F };
                yaw = yaw
                    .wrapping_add(u16::try_from(draw(0x5000)).unwrap())
                    .wrapping_sub(0x2800);
                let input = MoveInput {
                    yaw,
                    buttons: (u8::try_from(draw(256)).unwrap() | often) & mask,
                    fly_speed: i8::try_from(draw(5)).unwrap() - 3,
                    modes: u8::try_from(draw(2)).unwrap() * modes,
                    pitch: 0,
                };
                (1 + draw(12), input)
            })
            .collect()
    };
    let walker = script(600, !FLY & !B, 0);
    let any = script(600, !B, MoveInput::NOCLIP);
    [("walker", walker, false), ("anything", any, true)]
        .into_iter()
        .map(|(name, script, abilities)| Scenario {
            every: 50,
            ..Scenario::new(
                &format!("wandering over every block: {name}"),
                world.clone(),
                if abilities {
                    flier(0, 1, true)
                } else {
                    at(0, true)
                },
                script,
            )
        })
        .collect()
}

fn scenarios() -> Vec<Scenario> {
    let mut all = walking();
    all.extend(jump_timings());
    all.extend(on_blocks());
    all.extend(in_fluids());
    all.extend(flying());
    all.extend(wandering());
    all.extend(on_slopes());
    all
}

#[test]
fn the_ordinary_player_moves_as_recorded() {
    let actual = record(&scenarios());
    // By lines: a checkout may turn the file's line ends.
    if GOLDEN.lines().eq(actual.lines()) {
        return;
    }
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("movement_rules.txt");
    std::fs::write(&path, &actual).unwrap();
    let mut scenario = "";
    for (expected, line) in GOLDEN.lines().zip(actual.lines()) {
        if !line.starts_with(' ') {
            scenario = line;
        }
        assert_eq!(
            expected,
            line,
            "\"{scenario}\" no longer moves as recorded (tick: position, velocity, grounded, \
             coyote, buffer, buttons, modes); this build's trajectories are in {}",
            path.display()
        );
    }
    panic!(
        "the recorded file and this build do not hold the same scenarios; this build's \
         trajectories are in {}",
        path.display()
    );
}

/// Each value of a body moves it: changed alone, it changes a trajectory. One that did not would
/// be a constant the simulation still reads somewhere in its place.
#[test]
fn every_value_of_a_body_moves_it() {
    // Every field named: a new one does not compile until it has its change below.
    let BodyMotion {
        half_width: _,
        height: _,
        // What it sees and touches, not how it moves: tested where they are read.
        eyes: _,
        reach: _,
        // The engine's body has none: tested where one is taken (`player/tests/posture.rs`).
        postures: _,
        walk:
            WalkMotion {
                momentum: _,
                accel: _,
                sprint_accel: _,
                sneak_accel: _,
                sprint_speed: _,
                stop_momentum: _,
                backward: _,
                sideways: _,
                step_height: _,
                step_down: _,
                edge_guard: _,
            },
        air:
            AirMotion {
                momentum: _,
                accel: _,
                sprint_accel: _,
                sneak_accel: _,
            },
        jump:
            JumpMotion {
                velocity: _,
                release: _,
                coyote_ticks: _,
                buffer_ticks: _,
                sprint_boost: _,
            },
        fall:
            FallMotion {
                gravity: _,
                falling: _,
                max_speed: _,
            },
        swim:
            SwimMotion {
                speed: _,
                sprint: _,
                rise: _,
                current: _,
                sink: _,
                wade_depth: _,
                ledge_reach: _,
                ledge_kick: _,
            },
        climb:
            ClimbMotion {
                up: _,
                down: _,
                sideways: _,
                // Of a speed that is 0 on the block climbed here (`player/tests/modes.rs`).
                sneak_down: _,
            },
        feels:
            Feels {
                slip: _,
                bounce: _,
                drag: _,
                carries: _,
                lift: _,
            },
        // The engine's body does not: tested where one does (`player/tests/cling.rs`).
        cling: _,
        // One bit each, below.
        can: _,
        // The engine's body is lent none: tested where it is (`player/tests/glide.rs`).
        lent: _,
        glide: _,
        fly:
            FlyMotion {
                momentum: _,
                accel: _,
                sprint_accel: _,
                vertical_accel: _,
            },
    } = BodyMotion::DEFAULT;
    let changes: [(&str, fn(&mut BodyMotion)); 53] = [
        ("half_width", |body| body.half_width /= 2),
        ("height", |body| body.height -= U),
        ("walk.momentum", |body| body.walk.momentum -= 1000),
        ("walk.accel", |body| body.walk.accel += 20),
        ("walk.sprint_accel", |body| body.walk.sprint_accel += 20),
        ("walk.sneak_accel", |body| body.walk.sneak_accel += 20),
        ("walk.sprint_speed", |body| body.walk.sprint_speed /= 2),
        ("walk.stop_momentum", |body| body.walk.stop_momentum -= 1000),
        ("walk.backward", |body| body.walk.backward /= 2),
        ("walk.sideways", |body| body.walk.sideways /= 2),
        ("walk.step_down", |body| body.walk.step_down = 0),
        ("walk.edge_guard", |body| {
            body.walk.edge_guard = game_content::bodies::EdgeGuard::Always;
        }),
        ("walk.step_height", |body| body.walk.step_height = 0),
        ("air.momentum", |body| body.air.momentum -= 1000),
        ("air.accel", |body| body.air.accel += 10),
        ("air.sprint_accel", |body| body.air.sprint_accel += 10),
        ("air.sneak_accel", |body| body.air.sneak_accel -= 10),
        ("jump.sprint_boost", |body| body.jump.sprint_boost = 200),
        ("jump.velocity", |body| body.jump.velocity += 100),
        ("jump.release", |body| body.jump.release = 0),
        ("jump.coyote_ticks", |body| body.jump.coyote_ticks += 1),
        ("jump.buffer_ticks", |body| body.jump.buffer_ticks += 1),
        ("fall.gravity", |body| body.fall.gravity += 10),
        ("fall.falling", |body| body.fall.falling *= 2),
        ("fall.max_speed", |body| body.fall.max_speed = U / 4),
        ("swim.speed", |body| body.swim.speed = 500),
        ("swim.sprint", |body| body.swim.sprint = 500),
        ("swim.rise", |body| body.swim.rise = 500),
        ("swim.current", |body| body.swim.current = 0),
        ("swim.sink", |body| body.swim.sink = -500),
        ("climb.up", |body| body.climb.up = 500),
        ("climb.down", |body| body.climb.down = 500),
        ("climb.sideways", |body| body.climb.sideways = 500),
        ("feels.slip", |body| body.feels.slip = 0),
        ("feels.bounce", |body| body.feels.bounce = 0),
        ("feels.drag", |body| body.feels.drag = 0),
        ("feels.carries", |body| body.feels.carries = 0),
        ("feels.lift", |body| body.feels.lift = 0),
        ("can.walk", |body| {
            body.can = Modes::ALL.without(Modes::WALK);
        }),
        ("can.sprint", |body| {
            body.can = Modes::ALL.without(Modes::SPRINT);
        }),
        ("can.sneak", |body| {
            body.can = Modes::ALL.without(Modes::SNEAK);
        }),
        ("can.jump", |body| {
            body.can = Modes::ALL.without(Modes::JUMP);
        }),
        ("can.climb", |body| {
            body.can = Modes::ALL.without(Modes::CLIMB);
        }),
        ("can.swim", |body| {
            body.can = Modes::ALL.without(Modes::SWIM);
        }),
        ("can.fly", |body| body.can = Modes::ALL.without(Modes::FLY)),
        ("can.noclip", |body| {
            body.can = Modes::ALL.without(Modes::NOCLIP);
        }),
        ("swim.wade_depth", |body| body.swim.wade_depth = 0),
        ("swim.ledge_reach", |body| body.swim.ledge_reach = 0),
        ("swim.ledge_kick", |body| body.swim.ledge_kick += 100),
        ("fly.momentum", |body| body.fly.momentum -= 1000),
        ("fly.accel", |body| body.fly.accel += 10),
        ("fly.sprint_accel", |body| body.fly.sprint_accel += 10),
        ("fly.vertical_accel", |body| body.fly.vertical_accel += 10),
    ];
    let scenarios: Vec<_> = scenarios()
        .into_iter()
        .map(|scenario| (scenario.run(), scenario))
        .collect();
    // Not the keys and the modes a state remembers: they may differ and move nothing.
    let moves = |states: &[PlayerState]| -> Vec<_> {
        states.iter().map(|state| (state.pos, state.vel)).collect()
    };
    for (value, change) in changes {
        let mut body = BodyMotion::DEFAULT;
        change(&mut body);
        assert!(
            scenarios
                .iter()
                .any(|(ordinary, scenario)| moves(&scenario.run_as(&body)) != moves(ordinary)),
            "{value} moves nothing"
        );
    }
}

/// What the scenarios are named after does happen in them: a script that stopped short of its
/// ledge would pin nothing.
#[test]
fn the_scenarios_reach_what_they_name() {
    let scenarios = scenarios();
    let run = |name: &str| {
        scenarios
            .iter()
            .find(|scenario| scenario.name == name)
            .unwrap_or_else(|| panic!("no scenario {name}"))
            .run()
    };
    let highest = |states: &[PlayerState]| states.iter().map(|s| s.pos.y).max().unwrap();
    let last = |states: &[PlayerState]| *states.last().unwrap();

    let steps = run("steps up and down, then a wall");
    assert_eq!(highest(&steps), U, "up onto the block without a jump");
    assert_eq!(last(&steps).pos.y, 0, "and down again");
    assert_eq!(last(&steps).vel.z, 0, "against the wall");

    // Presses in time still jump, too early or too late ones do not.
    let named = |part: &'static str| {
        scenarios
            .iter()
            .filter(move |scenario| scenario.name.contains(part))
            .map(Scenario::run)
    };
    let edge: Vec<bool> = named("a walk off an edge")
        .map(|states| highest(&states) > 5 * U)
        .collect();
    assert!(edge.contains(&true) && edge.contains(&false), "{edge:?}");
    let again: Vec<bool> = named("jump again")
        .map(|states| {
            let landed = states.iter().position(|s| s.movement.on_ground);
            landed.is_some_and(|landed| states[landed..].iter().any(|s| s.pos.y > U / 2))
        })
        .collect();
    assert!(again.contains(&true) && again.contains(&false), "{again:?}");

    assert!(highest(&run("climb")) > 4 * U);
    assert!(highest(&run("updraft")) > 3 * U);
    let bounces = run("bouncing floor");
    assert!(
        bounces
            .windows(2)
            .any(|pair| pair[0].vel.y < 0 && pair[1].vel.y > 1000)
    );
    for name in ["up a slope and back down", "jumping up a slope"] {
        assert_eq!(highest(&run(name)) / U, 3, "{name}: on what it leads to");
    }
    assert_eq!(last(&run("up a slope and back down")).pos.y, 0);
    let across = run("across a slope");
    assert!(
        across.iter().any(|state| state.pos.y % U != 0),
        "on the slope"
    );
    let bank = run("out of a pool over its bank");
    assert_eq!(last(&bank).pos.y, 0, "on the bank");
    assert!(last(&bank).pos.z < -6 * U);
    let inside = run("through a wall and released inside it");
    assert!(inside.iter().any(|state| state.movement.noclipping()));
    assert!(last(&inside).pos.z < -8 * U, "out on the far side");
    let far = run("into an unloaded chunk and back");
    assert!(far.iter().any(|state| state.vel == SubBlockPos::default()));
    // On foot, over or through every block of its world.
    let walker = named("walker").next().unwrap();
    let wandered = |one: &&Scenario| one.name.contains("walker");
    let world = &scenarios.iter().find(wandered).unwrap().world;
    for name in [
        "stone", "ice", "mud", "drum", "belt", "half", "vine", "web", "draft", "wind", "water",
    ] {
        let kind = REGISTRY.block_type(id(name));
        let is = |block: Option<BlockId>| block.map(|id| REGISTRY.block_type(id)) == Some(kind);
        let met = walker.iter().any(|state| {
            let feet = state.pos.block();
            let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
            is(world.block(feet)) || is(world.fluid(feet)) || is(world.block(below))
        });
        assert!(met, "the walker never meets {name}");
    }
}
