//! What a field does to a stack that lies in the world, through its whole step: it is drawn and held, pushed
//! and borne, and it always comes to rest.

use std::sync::LazyLock;

use game_content::blocks::load_engine_pack;
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::motion::LyingMotion;
use game_voxel::{BlockId, BlockRegistry, ChunkStorage};
use proptest::prelude::*;

use super::*;
use crate::physics::collision::overlaps_solid;
use crate::physics::lying::{LyingBody, step_lying};

const U: i32 = SUB_BLOCK_UNITS;

static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    let open = |field: &str| format!("(color: (1, 1, 1), solid: false, components: [{field}])");
    let whole = |field: &str| format!("(color: (1, 1, 1), components: [{field}])");
    let draws = "field(mode: attract, reach: 6, strength: 8)";
    let far = "field(mode: attract, reach: 16, strength: 30, falloff: none, max_speed: 20)";
    let away = "field(mode: repel, reach: 4, strength: 40)";
    let files = [
        (
            "air.ron",
            "(solid: false, opaque: false, color: (0, 0, 0))".to_owned(),
        ),
        ("stone.ron", "(color: (1, 1, 1))".to_owned()),
        ("draws.ron", open(draws)),
        ("draws_whole.ron", whole(draws)),
        ("far.ron", open(far)),
        ("far_whole.ron", whole(far)),
        ("away.ron", open(away)),
        ("away_whole.ron", whole(away)),
    ];
    let files = files.map(|(name, text)| (name.to_owned(), text));
    load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
});

fn id(name: &str) -> BlockId {
    REGISTRY.id_of(&format!("mossholm:{name}")).unwrap()
}

/// Two chunks a side around the origin over a floor whose top is y = 0, with `blocks`.
fn world(blocks: &[(BlockPos, &str)]) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.follow_fields(&REGISTRY);
    for z in -1..=0 {
        for x in -1..=0 {
            world.insert_chunk(ChunkPos::new(x, 0, z), ChunkStorage::default());
            world.insert_chunk(ChunkPos::new(x, -1, z), ChunkStorage::Uniform(id("stone")));
        }
    }
    for &(pos, name) in blocks {
        world.set_block(pos, id(name)).unwrap();
    }
    world
}

fn at(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

/// One that lies on the bottom of `cell`, in its middle.
fn lies(cell: BlockPos) -> LyingBody {
    let corner = SubBlockPos::from_block(cell);
    LyingBody::still(SubBlockPos::new(
        corner.x + U / 2,
        corner.y,
        corner.z + U / 2,
    ))
}

fn step(world: &VoxelWorld, body: &LyingBody) -> LyingBody {
    step_lying(world, &REGISTRY, body, &LyingMotion::DEFAULT).expect("a loaded world")
}

/// `body` once it rests, and after how many ticks.
fn settle(world: &VoxelWorld, mut body: LyingBody) -> (LyingBody, usize) {
    for ticks in 0..8_000 {
        let next = step(world, &body);
        if next == body {
            return (body, ticks);
        }
        body = next;
    }
    panic!("never at rest: {body:?}");
}

/// How far `body` is from the middle of `cell`.
fn from_middle(body: &LyingBody, cell: BlockPos) -> i64 {
    let field = Field {
        repels: false,
        reach: MAX_FIELD_REACH,
        strength: 2000,
        fades: true,
        max_speed: 1000,
    };
    within_field(cell, &field, body.middle()).unwrap().1.isqrt()
}

#[test]
fn what_is_drawn_leaves_the_floor_and_stays_in_the_middle() {
    let core = at(0, 3, 0);
    let world = world(&[(core, "draws")]);
    let (body, ticks) = settle(&world, lies(at(3, 0, 1)));
    assert_eq!(from_middle(&body, core), 0, "{body:?}");
    assert!(!body.grounded);
    assert!(ticks < 200, "{ticks} ticks");
    // Out of its reach nothing moves.
    let far = lies(at(9, 0, 1));
    assert_eq!(settle(&world, far).0.at, far.at);
}

#[test]
fn one_drawn_by_a_whole_block_rests_against_it() {
    let core = at(0, 3, 0);
    let world = world(&[(core, "draws_whole")]);
    let (body, _) = settle(&world, lies(at(3, 0, 1)));
    let away = from_middle(&body, core);
    assert!((i64::from(U / 2)..i64::from(U)).contains(&away), "{away}");
    assert!(!overlaps_solid(&world, &REGISTRY, body.aabb()));
}

#[test]
fn once_the_field_is_gone_what_it_held_falls() {
    let core = at(0, 3, 0);
    let mut world = world(&[(core, "draws")]);
    let (held, _) = settle(&world, lies(at(2, 0, 0)));
    world.set_block(core, BlockId::AIR);
    assert_ne!(step(&world, &held), held);
    let (body, _) = settle(&world, held);
    assert_eq!(body.at.y, 0);
    assert!(body.grounded);
}

#[test]
fn a_wall_stops_the_stack_and_not_the_field() {
    let mut blocks = vec![(at(0, 0, 0), "draws")];
    for y in 0..8 {
        for z in -8..8 {
            blocks.push((at(2, y, z), "stone"));
        }
    }
    let world = world(&blocks);
    let (body, _) = settle(&world, lies(at(4, 0, 0)));
    // Against it, on the side it came from.
    assert_eq!(body.cell().x, 3);
    assert_eq!(body.aabb().min.x, 3 * U);
}

#[test]
fn a_block_that_repels_bears_what_falls_on_it() {
    let core = at(0, 0, 0);
    let world = world(&[(core, "away_whole")]);
    let (body, _) = settle(&world, lies(at(0, 7, 0)));
    assert!(!body.grounded);
    assert!((U..3 * U).contains(&body.at.y), "{body:?}");
    // Beside it, what lies on the floor goes off.
    let beside = lies(at(1, 0, 0));
    let (body, _) = settle(&world, beside);
    assert!(body.at.x > beside.at.x + U / 2, "{body:?}");
    assert!(body.grounded);
}

/// At the very middle there is no way out to choose from: up, the same on both sides.
#[test]
fn what_is_in_the_middle_of_one_that_repels_goes_up() {
    let world = world(&[(at(0, 2, 0), "away")]);
    let middle = SubBlockPos::new(U / 2, 2 * U + U / 2, U / 2);
    let Some(Drawn::Pulled { by, weightless, .. }) = drawn_at(&world, middle) else {
        panic!("nothing acts");
    };
    assert!((by.x, by.z) == (0, 0) && by.y > 0 && !weightless);
}

#[test]
fn two_that_undo_each_other_leave_it_between_them() {
    let world = world(&[(at(-3, 0, 0), "draws"), (at(3, 0, 0), "draws")]);
    let start = lies(at(0, 0, 0));
    let (body, _) = settle(&world, start);
    assert_eq!((body.at.x, body.at.z), (start.at.x, start.at.z));
}

/// Its part alone is bounded: what already goes faster is not slowed.
#[test]
fn a_field_adds_nothing_past_its_speed() {
    let pulled = Drawn::Pulled {
        by: SubBlockPos::new(300, 0, 0),
        most: 500,
        weightless: true,
    };
    let after = |x: i32| pulled.moves(SubBlockPos::new(x, 40, 0));
    assert_eq!(after(0), SubBlockPos::new(300, 40, 0));
    assert_eq!(after(400), SubBlockPos::new(500, 40, 0));
    assert_eq!(after(900), SubBlockPos::new(900, 40, 0));
    assert_eq!(after(-900), SubBlockPos::new(-600, 40, 0));
    let nothing = Drawn::Pulled {
        by: SubBlockPos::default(),
        most: 500,
        weightless: true,
    };
    assert_eq!(
        nothing.moves(SubBlockPos::new(1, 2, 3)),
        SubBlockPos::new(1, 2, 3)
    );
}

/// A chunk that is not loaded holds no field; the stack is not frozen for it.
#[test]
fn a_field_that_is_not_loaded_does_nothing() {
    let core = at(-1, 0, 5);
    let mut world = world(&[(core, "draws")]);
    let body = lies(at(3, 0, 5));
    assert!(drawn_at(&world, body.middle()).is_some());
    world.remove_chunk(core.chunk());
    assert_eq!(drawn_at(&world, body.middle()), None);
    assert_eq!(settle(&world, body).0.at, body.at);
}

/// All of them act, whatever the order they were set in.
#[test]
fn all_act_whatever_the_order_they_came_in() {
    let mut blocks: Vec<_> = (0..12).map(|x| (at(x - 6, 5, 3), "far")).collect();
    let point = SubBlockPos::new(U / 3, U / 5, U / 7);
    let one = drawn_at(&world(&blocks), point);
    blocks.reverse();
    assert_eq!(drawn_at(&world(&blocks), point), one);
    assert!(one.is_some());
    // The farthest too: failed before, only the eight nearest did.
    let (farthest, _) = blocks.split_first().unwrap();
    assert_eq!(*farthest, (at(5, 5, 3), "far"));
    assert_ne!(drawn_at(&world(&blocks[1..]), point), one);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever fields and walls are around it, a stack comes to rest outside every block (a stack that never
    /// did would be stepped for ever), and the same way twice.
    #[test]
    fn it_always_comes_to_rest_outside_blocks(
        blocks in proptest::collection::vec((-3_i32..3, 0_i32..4, -3_i32..3, 0_usize..7), 1..14),
        yaw in any::<u16>(), pitch in any::<i8>(),
        x in 0..U, z in 0..U,
    ) {
        let names = [
            "stone", "draws", "draws_whole", "far", "far_whole", "away", "away_whole",
        ];
        let blocks: Vec<_> = blocks
            .into_iter()
            .map(|(x, y, z, kind)| (at(x, y, z), names[kind]))
            .collect();
        let world = world(&blocks);
        let start = LyingBody::thrown(SubBlockPos::new(x, 6 * U, z), yaw, pitch);
        let (body, _) = settle(&world, start);
        prop_assert!(!overlaps_solid(&world, &REGISTRY, body.aabb()));
        prop_assert_eq!(body, settle(&world, start).0);
    }
}
