//! What a body is not capable of, and how much of the blocks it feels (ADR 0055, bodies step 7):
//! each switch closes its own mode and leaves the others.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{
    BlockRegistry,
    motion::{Drag, Lift},
    surface::Climb,
};

use super::*;
use crate::physics::body::{ClimbMotion, Feels, JumpMotion};
use crate::physics::motion::Moving;

const OWN: BodyMotion = BodyMotion::DEFAULT;
const FORWARD: u8 = MoveInput::FORWARD;
const JUMP: u8 = MoveInput::JUMP;
const SNEAK: u8 = MoveInput::SNEAK;

fn without(mode: Modes) -> BodyMotion {
    BodyMotion {
        can: Modes::ALL.without(mode),
        ..OWN
    }
}

fn run_in(
    (world, registry): (&VoxelWorld, &BlockRegistry),
    body: &BodyMotion,
    mut state: PlayerState,
    buttons: u8,
    ticks: u32,
) -> PlayerState {
    for _ in 0..ticks {
        super::super::step_player(&mut state, body, input(0, buttons), world, registry);
    }
    state
}

fn run(body: &BodyMotion, state: PlayerState, buttons: u8, ticks: u32) -> PlayerState {
    run_in(
        (&floor_world(), test_registry()),
        body,
        state,
        buttons,
        ticks,
    )
}

#[test]
fn a_mode_taken_away_is_the_only_one() {
    let every = [
        Modes::WALK,
        Modes::SPRINT,
        Modes::SNEAK,
        Modes::JUMP,
        Modes::CLIMB,
        Modes::SWIM,
        Modes::FLY,
        Modes::NOCLIP,
        Modes::GLIDE,
        Modes::CLING,
    ];
    for taken in every {
        let left = Modes::ALL.without(taken);
        for mode in every {
            assert_eq!(left.has(mode), mode != taken);
        }
    }
}

#[test]
fn a_body_does_not_do_what_it_cannot() {
    let z = |body: &BodyMotion, buttons| run(body, standing(), buttons, 20).pos.z;
    let sprint = FORWARD | MoveInput::SPRINT;
    assert_eq!(z(&without(Modes::WALK), FORWARD), 0);
    assert_eq!(z(&without(Modes::SPRINT), sprint), z(&OWN, FORWARD));
    assert_eq!(z(&without(Modes::SNEAK), FORWARD | SNEAK), z(&OWN, FORWARD));
    assert_eq!(z(&without(Modes::JUMP), FORWARD), z(&OWN, FORWARD));
    let jumped = |body: &BodyMotion| run(body, standing(), JUMP, 3).pos.y;
    assert_eq!(jumped(&without(Modes::JUMP)), 0);
    assert_eq!(jumped(&without(Modes::WALK)), jumped(&OWN));
    // It still jumps, but does not steer.
    let leap = run(&without(Modes::WALK), standing(), FORWARD | JUMP, 5);
    assert!(leap.pos.y > 0 && leap.pos.z == 0);
}

/// The right to fly is not enough, and is asked too; a flier that cannot sneak still goes down.
#[test]
fn a_body_that_cannot_fly_falls_whatever_its_player_may() {
    let mut start = can_fly(standing());
    start.pos.y = 10 * U;
    start.movement = MoveState::default();
    let fall = |body: &BodyMotion, buttons| run(body, start, MoveInput::FLY | buttons, 10);
    assert_eq!(fall(&OWN, NONE).pos.y, 10 * U);
    let grounded = fall(&without(Modes::FLY), NONE);
    assert!(grounded.pos.y < 10 * U && !grounded.movement.flying());
    let down = fall(&OWN, SNEAK);
    assert!(down.pos.y < 10 * U);
    assert_eq!(fall(&without(Modes::SNEAK), SNEAK), down);

    start.abilities.noclip = true;
    let noclip = MoveInput {
        modes: MoveInput::NOCLIP,
        ..input(0, MoveInput::FLY)
    };
    for (body, through) in [(OWN, true), (without(Modes::NOCLIP), false)] {
        let mut state = start;
        super::super::step_player(&mut state, &body, noclip, &floor_world(), test_registry());
        assert_eq!(state.movement.noclipping(), through);
        assert!(state.movement.flying());
    }
}

/// Stone, a climbable, and a fluid four blocks deep over x < 0.
fn climb_and_fluid() -> (VoxelWorld, BlockRegistry) {
    const FLUID: &str = "(color: (1, 1, 1), solid: false, opaque: false, breakable: false, \
        placeable: false, components: [fluid(spread: (delay_ms: 250, drain_delay_ms: 100, \
        drop_off: 1, slope_search: 4), motion: (half_life_ms: 155, sprint_half_life_ms: 329, \
        swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5, current: 1.4), contact: (breathable: \
        false, damage: 0, resets_fall: true))])";
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "vine.ron",
                "(color: (1, 1, 1), solid: false, opaque: false, components: \
                 [climbable(sneak_down: 2)])",
            ),
            ("water.ron", FLUID),
        ],
    )
    .unwrap();
    let id = |name: &str| {
        registry
            .id_of(name)
            .or_else(|| registry.default_state(registry.type_of(name)?))
            .unwrap()
    };
    let (stone, vine) = (id("mossholm:stone"), id("mossholm:vine"));
    let source = registry
        .ids()
        .find(|&id| registry.fluid(id).is_some_and(|state| state.is_source()))
        .unwrap();
    let mut world = floor_world();
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), stone);
            for y in 0..4 {
                if x < 0 {
                    world.set_fluid(BlockPos::new(x, y, z), source);
                }
            }
        }
    }
    for y in 0..10 {
        world.set_block(BlockPos::new(5, y, 0), vine);
    }
    (world, registry)
}

/// In a fluid it sinks and is left there; on its feet in a shallow one it walks.
#[test]
fn a_body_that_cannot_swim_sinks() {
    let (world, registry) = climb_and_fluid();
    let place = (&world, &registry);
    let mut start = standing();
    start.pos = SubBlockPos::new(-10 * U, U, 0);
    start.movement = MoveState::default();
    let sinks = without(Modes::SWIM);
    let up = |body: &BodyMotion| run_in(place, body, start, JUMP | FORWARD, 20).pos;
    assert!(up(&OWN).y > start.pos.y && up(&OWN).z < 0);
    assert!(up(&sinks).y < start.pos.y && up(&sinks).z == 0);
    // Deep enough to wade the whole of it: on the bottom, it is on its feet.
    let mut wades = sinks;
    wades.swim.wade_depth = 5 * U;
    start.pos.y = 0;
    start.movement = standing().movement;
    assert!(run_in(place, &wades, start, FORWARD, 20).pos.z < -U / 2);
    assert_eq!(run_in(place, &sinks, start, FORWARD, 20).pos.z, 0);
}

/// The shares of the fluid's speeds; a body that floats rises by itself, and one that floats more
/// than it can swim down never rises for trying.
#[test]
fn a_body_swims_by_its_shares() {
    let (world, registry) = climb_and_fluid();
    let mut start = standing();
    start.pos = SubBlockPos::new(-10 * U, 3 * U / 2, 0);
    start.movement = MoveState::default();
    let vel = |change: fn(&mut BodyMotion), buttons| {
        let mut body = OWN;
        change(&mut body);
        run_in((&world, &registry), &body, start, buttons, 12).vel
    };
    let half = vel(|body| body.swim.speed = 500, FORWARD).z;
    let whole = vel(|_| {}, FORWARD).z;
    assert!((2 * half - whole).abs() <= 8, "{half} of {whole}");
    assert!(vel(|_| {}, NONE).y < 0);
    assert!(vel(|body| body.swim.sink = -1000, NONE).y > 0);
    let floats = |body: &mut BodyMotion| {
        body.swim.sink = -1000;
        body.swim.rise = 100;
    };
    assert_eq!(vel(floats, SNEAK).y, 0);
}

#[test]
fn a_body_climbs_by_its_shares_or_not_at_all() {
    let (world, registry) = climb_and_fluid();
    let mut start = standing();
    start.pos = SubBlockPos::new(5 * U + U / 2, 4 * U, U / 2);
    start.movement = MoveState::default();
    let went = |body: &BodyMotion, buttons| {
        run_in((&world, &registry), body, start, buttons, 10).pos.y - start.pos.y
    };
    let twice = BodyMotion {
        climb: ClimbMotion {
            up: 2000,
            down: 2000,
            sideways: 2000,
            sneak_down: 2000,
        },
        ..OWN
    };
    for buttons in [JUMP, SNEAK] {
        let (own, fast) = (went(&OWN, buttons), went(&twice, buttons));
        assert!(own != 0 && (fast - 2 * own).abs() <= 10, "{fast} for {own}");
    }
    assert!(went(&OWN, JUMP) > 0);
    // Falls through it, faster than one sliding down.
    assert!(went(&without(Modes::CLIMB), JUMP) < went(&OWN, NONE));
}

/// At 0 a block does nothing, at a half half of its difference with nothing.
#[test]
fn a_body_feels_a_share_of_the_blocks() {
    let feels = |share| Feels {
        slip: share,
        bounce: share,
        drag: share,
        carries: share,
        lift: share,
    };
    let surface = Surface {
        slip: 900,
        bounce: 80,
        sneak_bounce: 40,
        speed: 500,
        ..Surface::DEFAULT
    };
    assert_eq!(feels(1000), Feels::ALL);
    assert_eq!(Feels::ALL.surface(surface), surface);
    let half = feels(500).surface(surface);
    assert_eq!((half.slip, half.bounce, half.sneak_bounce), (750, 40, 20));
    let none = feels(0).surface(surface);
    // What it walks through by itself stays.
    let expected = Surface {
        speed: 500,
        ..Surface::DEFAULT
    };
    assert_eq!(none, expected);

    let lift = Lift {
        toward: game_voxel::Face::PosY,
        speed: 4000,
        time_ms: 100,
        reach: 0,
        fades: false,
        floats: true,
        sneaking: true,
    };
    let moving = Moving {
        drag: Some(Drag {
            speed: 200,
            jump: 0,
            sprint: false,
            ..Drag::NONE
        }),
        carry: Some(Carry {
            toward: game_voxel::Face::PosX,
            speed: 2000,
            walking: true,
            sneaking: true,
        }),
        lifts: [Some(lift); 6],
    };
    assert_eq!(Feels::ALL.moving(moving), moving);
    assert_eq!(feels(0).moving(moving), Moving::default());
    let half = feels(500).moving(moving);
    let drag = half.drag.unwrap();
    assert_eq!((drag.speed, drag.jump, drag.sprint), (600, 500, false));
    assert_eq!(half.carry.unwrap().speed, 1000);
    assert_eq!(half.lifts[0].unwrap().speed, 2000);
    let climb = OWN.climb.of(Climb::DEFAULT);
    assert_eq!(climb, Climb::DEFAULT);
}

/// Letting go early stops a jump short, later less, and holding it to the top changes nothing. It
/// stays short if the key comes back.
#[test]
fn letting_go_cuts_a_jump_short() {
    let world = floor_world();
    let short = BodyMotion {
        jump: JumpMotion {
            release: 200,
            ..OWN.jump
        },
        ..OWN
    };
    let top = |body: &BodyMotion, held: u32| {
        let mut state = standing();
        let mut top = 0;
        for tick in 0..40 {
            let buttons = if tick < held || tick > held + 1 {
                JUMP
            } else {
                NONE
            };
            super::super::step_player(&mut state, body, input(0, buttons), &world, test_registry());
            top = top.max(state.pos.y);
            if state.movement.on_ground {
                break;
            }
            assert!(body.jump.release < body.jump.velocity || !state.movement.jumping);
        }
        top
    };
    let whole = top(&OWN, 40);
    assert_eq!(top(&OWN, 1), whole);
    assert_eq!(top(&short, 40), whole);
    let tops: Vec<i32> = (1..5).map(|held| top(&short, held)).collect();
    assert!(tops.is_sorted_by(|a, b| a < b), "{tops:?}");
    assert!(
        tops[0] < whole / 2 && tops[3] < whole,
        "{tops:?} of {whole}"
    );
}

/// What the jump did not give is not cut: a rebound faster than it, a rise that carries it on.
#[test]
fn letting_go_cuts_nothing_but_the_jump() {
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "draft.ron",
                "(color: (1, 1, 1), solid: false, opaque: false, components: [lift(speed: 5, \
                 time_ms: 1000)])",
            ),
            (
                "drum.ron",
                "(color: (1, 1, 1), components: [surface(bounce: 100)])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let id = |name: &str| registry.id_of(name).unwrap();
    let mut short = OWN;
    short.jump.release = 200;

    let mut world = floor_world();
    world.set_block(BlockPos::new(0, -1, 0), id("mossholm:drum"));
    let bounce = |body: &BodyMotion| {
        let mut state = standing();
        state.pos = SubBlockPos::new(U / 2, 8 * U, U / 2);
        state.movement = MoveState::default();
        let mut ticks = 0;
        while state.vel.y <= 0 {
            state = run_in((&world, &registry), body, state, NONE, 1);
            ticks += 1;
            assert!(ticks < 100, "it never bounces");
        }
        assert!(state.vel.y > OWN.jump.velocity);
        // Pressed for the one tick a jump still fires after a rebound.
        let pressed = run_in((&world, &registry), body, state, JUMP, 1);
        assert_eq!(pressed.vel.y, state.vel.y);
        run_in((&world, &registry), body, pressed, NONE, 5)
    };
    assert_eq!(bounce(&short), bounce(&OWN));

    for y in 0..20 {
        world.set_block(BlockPos::new(3, y, 0), id("mossholm:draft"));
    }
    world.set_block(BlockPos::new(3, -1, 0), id("mossholm:stone"));
    let carried = |body: &BodyMotion| {
        let mut state = standing();
        state.pos = SubBlockPos::new(3 * U + U / 2, 0, U / 2);
        let held = run_in((&world, &registry), body, state, JUMP, 12);
        assert!(held.vel.y > short.jump.release);
        run_in((&world, &registry), body, held, NONE, 5).pos
    };
    assert_eq!(carried(&short), carried(&OWN));
}

/// The rights are asked of the server, the modes of the body: only what both allow is left.
#[test]
fn abilities_are_held_within_the_body() {
    let every = MoveAbilities {
        fly: true,
        max_fly_speed: 3,
        noclip: true,
        inert: false,
        aloft: false,
    };
    assert_eq!(every.within(&OWN), every);
    let grounded = every.within(&without(Modes::FLY));
    assert!(!grounded.fly && grounded.noclip);
    assert!(!every.within(&without(Modes::NOCLIP)).noclip);
    let inert = MoveAbilities {
        inert: true,
        ..every
    };
    let left = MoveAbilities {
        fly: false,
        noclip: false,
        ..inert
    };
    assert_eq!(inert.within(&OWN), left, "it does nothing by itself");
    let none = MoveAbilities::default();
    assert_eq!(none.within(&OWN), none);
}

/// An inert body falls and stands as any, and nothing its player asks moves it.
#[test]
fn an_inert_body_does_nothing_its_player_asks() {
    let buttons = MoveInput::FORWARD | MoveInput::SPRINT | MoveInput::JUMP | MoveInput::FLY;
    let mut held = standing();
    held.abilities = MoveAbilities {
        fly: true,
        max_fly_speed: 3,
        noclip: true,
        inert: true,
        aloft: false,
    };
    let left_alone = run(&OWN, held, NONE, 20);
    let asked = run(&OWN, held, buttons, 20);
    assert_eq!(asked.pos, left_alone.pos);
    assert!(asked.movement.on_ground && !asked.movement.flying());
}
