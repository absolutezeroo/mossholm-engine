//! Placement of a joining player on a small hand-built world: free where saved, lifted out of
//! blocks placed since, stuck past the rise allowed, unknown while a chunk is missing, outside
//! the world, and at a spawn point built over.

use crate::realm::{MainState as _, RealmBlocks, open_realm};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, WORLD_MAX_Y};

use super::*;

const U: i32 = SUB_BLOCK_UNITS;
const BODY: BodyMotion = BodyMotion::DEFAULT;

/// The core blocks; stone is solid.
fn registry() -> (BlockRegistry, BlockId) {
    let registry = game_content::test_support::shipped_registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    (registry, stone)
}

/// Chunks (0, 0, 0) and (0, 1, 0), all air, with stone in column (4, 4) from y = 0 up to
/// `stone_top` (exclusive): blocks placed where a player was saved.
fn world(stone: BlockId, stone_top: i32) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in 0..2 {
        world.insert_chunk(ChunkPos::new(0, y, 0), ChunkStorage::default());
    }
    for y in 0..stone_top {
        world.set_block(BlockPos::new(4, y, 4), stone);
    }
    world
}

/// Feet in the middle of block column (4, 4), at block height `y`.
fn feet(y: i32) -> SubBlockPos {
    SubBlockPos::new(4 * U + U / 2, y * U, 4 * U + U / 2)
}

#[test]
fn a_free_saved_position_fits() {
    let (registry, stone) = registry();
    assert_eq!(
        place(&world(stone, 0), &registry, &BODY, |_| false, feet(10), 16),
        Placement::Fits
    );
}

/// Blocks placed where the player was saved (here blocks 0 to 9 of its column) lift it to
/// the first free place, block 10.
#[test]
fn blocks_placed_since_the_save_lift_the_player_out() {
    let (registry, stone) = registry();
    assert_eq!(
        place(&world(stone, 10), &registry, &BODY, |_| false, feet(3), 16),
        Placement::Lifted(feet(10))
    );
}

/// The room asked is the body's (ADR 0055): under a ceiling two blocks up, the ordinary player
/// stands and one three blocks high goes above it. The system asks the players' body.
#[test]
fn a_taller_body_needs_more_room() {
    let (registry, stone) = registry();
    let mut world = world(stone, 10);
    world.set_block(BlockPos::new(4, 12, 4), stone);
    let tall = BodyMotion {
        height: 3 * U,
        ..BODY
    };
    let at = |body| place(&world, &registry, body, |_| false, feet(10), 16);
    assert_eq!(at(&BODY), Placement::Fits);
    assert_eq!(at(&tall), Placement::Lifted(feet(13)));

    for (body, expected) in [(BODY, feet(10)), (tall, feet(13))] {
        let mut app = placing_app(world.clone(), registry.clone(), feet(10));
        app.insert_resource(Bodies::with_players(body));
        let player = marked(&mut app, feet(10), SAVED);
        app.update();
        assert_eq!(standing(&app, player), (expected, None));
    }
}

/// ADR 0055: a player that left low under a ceiling comes back low under it, not on top of it. It
/// stands where there is room, goes up when even its low box is taken, and is not put in a gap of
/// what was built over the spawn point.
#[test]
fn a_player_saved_low_under_a_ceiling_comes_back_low() {
    use game_sim::{PostureBox, Postures};

    let (registry, stone) = registry();
    let low = BodyMotion {
        postures: Postures {
            sneaking: Some(PostureBox {
                half_width: BODY.half_width,
                height: U - 1,
                eyes: U / 2,
            }),
            ..Postures::default()
        },
        ..BODY
    };
    // A gap one block high at y = 10, then two blocks of ceiling.
    let mut gap = world(stone, 10);
    for y in 11..13 {
        gap.set_block(BlockPos::new(4, y, 4), stone);
    }
    let bodies = Bodies::with_players(low);
    let come_back = |world: &VoxelWorld, at: SubBlockPos, mark: Placing| {
        let mut app = placing_app(world.clone(), registry.clone(), feet(10));
        app.insert_resource(bodies.clone());
        let player = marked(&mut app, at, mark);
        app.world_mut().entity_mut(player).insert(bodies.players());
        app.update();
        let state = *app.world().get::<BodyState>(player).unwrap();
        assert_eq!(state.body, bodies.players().body);
        let (at, mark) = standing(&app, player);
        assert_eq!(mark, None);
        (at, state.posture)
    };
    let spawned = Placing::at_spawn(Tick(5));
    let (stands, sneaks) = (Posture::Standing, Posture::Sneaking);
    assert_eq!(come_back(&gap, feet(10), SAVED), (feet(10), sneaks));
    assert_eq!(come_back(&gap, feet(13), SAVED), (feet(13), stands));
    assert_eq!(come_back(&gap, feet(11), SAVED), (feet(13), stands));
    assert_eq!(come_back(&gap, feet(10), spawned), (feet(13), stands));
    // The chunk over the ceiling not loaded: it needs none of it. Waiting for it standing, it
    // could rise into the ceiling meanwhile.
    let mut under = world(stone, 30);
    under.set_block(BlockPos::new(4, 31, 4), stone);
    under.remove_chunk(ChunkPos::new(0, 1, 0));
    assert_eq!(come_back(&under, feet(30), SAVED), (feet(30), sneaks));

    // Under the world's top, where only the low box is inside.
    let top = feet(WORLD_MAX_Y - 1);
    assert!(!in_world(&low, top) && any_in_world(&low, top));
    let mut high = VoxelWorld::default();
    high.insert_chunk(
        ChunkPos::new(0, WORLD_MAX_Y / 32 - 1, 0),
        ChunkStorage::default(),
    );
    assert_eq!(
        place_held(&high, &registry, &low, |_| false, top, 16),
        (sneaks, Placement::Fits)
    );
}

#[test]
fn past_the_rise_allowed_the_player_is_stuck() {
    let (registry, stone) = registry();
    let world = world(stone, 10);
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, feet(3), 6),
        Placement::Stuck
    );
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, feet(3), 0),
        Placement::Stuck
    );
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, feet(3), 7),
        Placement::Lifted(feet(10))
    );
}

/// A cell in a chunk not loaded yet: decided later, never read as air.
#[test]
fn a_missing_chunk_leaves_the_placement_unknown() {
    let (registry, stone) = registry();
    let mut world = world(stone, 0);
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, feet(31), 16),
        Placement::Fits
    );
    world.remove_chunk(ChunkPos::new(0, 1, 0));
    // The box (≈1.8 blocks) from y = 31 reaches into chunk (0, 1, 0).
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, feet(31), 16),
        Placement::Unknown
    );
    // Lifting into the missing chunk is unknown too.
    let blocked = {
        let mut w = world.clone();
        for y in 0..32 {
            w.set_block(BlockPos::new(4, y, 4), stone);
        }
        w
    };
    assert_eq!(
        place(&blocked, &registry, &BODY, |_| false, feet(20), 16),
        Placement::Unknown
    );
}

#[test]
fn a_position_outside_the_world_is_out_of_it() {
    let (registry, stone) = registry();
    let world = world(stone, 0);
    let above = SubBlockPos::new(feet(0).x, WORLD_MAX_Y * U, feet(0).z);
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, above, 16),
        Placement::OutOfWorld
    );
    assert!(!in_world(&BODY, above));
    // The ends of `i32`: refused, never an overflow.
    for extreme in [i32::MIN, i32::MAX] {
        let far = SubBlockPos::new(extreme, extreme, extreme);
        assert!(!in_world(&BODY, far));
        assert_eq!(
            place(&world, &registry, &BODY, |_| false, far, 16),
            Placement::OutOfWorld
        );
    }
    assert!(in_world(&BODY, feet(10)));
}

/// A chunk the server will never have (quarantined, failed generation) is solid: the player
/// is lifted past it if it can, else stuck (and sent to the spawn point), never left waiting.
#[test]
fn a_chunk_that_will_never_load_counts_as_solid() {
    let (registry, stone) = registry();
    let mut world = world(stone, 0);
    world.remove_chunk(ChunkPos::new(0, 1, 0));
    let missing = |chunk: ChunkPos| chunk == ChunkPos::new(0, 1, 0);
    // The box from y = 31 reaches into the missing chunk: solid, and so is everything above
    // up to the rise allowed (the whole chunk): stuck.
    assert_eq!(
        place(&world, &registry, &BODY, missing, feet(31), 16),
        Placement::Stuck
    );
    // Without it known as missing, it waits.
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, feet(31), 16),
        Placement::Unknown
    );
}

/// The rise stops at the world's top, which bounds the search whatever the rise allowed.
#[test]
fn lifting_stops_at_the_top_of_the_world_and_is_bounded() {
    let (registry, stone) = registry();
    let world = world(stone, 0);
    let near_top = SubBlockPos::new(feet(0).x, (WORLD_MAX_Y - 2) * U, feet(0).z);
    // Unloaded up there (chunks (0, 0..2, 0) only): unknown, decided later.
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, near_top, u32::MAX),
        Placement::Unknown
    );
    // Missing up there: solid up to the top, then stuck.
    assert_eq!(
        place(&world, &registry, &BODY, |_| true, near_top, u32::MAX),
        Placement::Stuck
    );
}

/// A player restored noclipping is never lifted (blocks are where it may be),
/// waits for its own box's chunks, and goes to the spawn point (`Stuck`) next to a chunk that
/// will never load or out of the world: never frozen for good.
#[test]
fn a_restored_noclipper_stays_in_blocks_but_never_next_to_a_missing_chunk() {
    let (_, stone) = registry();
    let world = world(stone, 10);
    assert_eq!(
        place_noclipper(&world, &BODY, |_| false, feet(3)),
        Placement::Fits,
        "in stone"
    );
    // Its box from y = 63 reaches chunk (0, 2, 0), not loaded: wait, or stuck if it never
    // loads.
    assert_eq!(
        place_noclipper(&world, &BODY, |_| false, feet(63)),
        Placement::Unknown
    );
    let missing = |chunk: ChunkPos| chunk == ChunkPos::new(0, 2, 0);
    assert_eq!(
        place_noclipper(&world, &BODY, missing, feet(63)),
        Placement::Stuck
    );
    let above = SubBlockPos::new(feet(0).x, WORLD_MAX_Y * U, feet(0).z);
    assert_eq!(
        place_noclipper(&world, &BODY, |_| false, above),
        Placement::OutOfWorld
    );
}

/// A server running `place_players` alone over `world`, at tick 5, its spawn point at `spawn`.
fn placing_app(world: VoxelWorld, registry: BlockRegistry, spawn: SubBlockPos) -> App {
    let mut app = App::new();
    app.insert_main(RealmBlocks(world))
        .insert_resource(Blocks(registry))
        .init_resource::<Bodies>()
        .insert_resource(ChunkGeneration::default())
        .insert_main(SpawnPoint(spawn))
        .insert_resource(JoinLimits::default())
        .insert_resource(Tick(5))
        .add_systems(Update, place_players);
    app
}

/// A player at `at` marked `mark`.
fn marked(app: &mut App, at: SubBlockPos, mark: Placing) -> Entity {
    use game_persistence::PlayerSession;
    use game_protocol::PlayerId;

    app.world_mut()
        .spawn((
            SessionPlayer {
                player: PlayerId::new(1).unwrap(),
                session: PlayerSession::FIRST,
            },
            mark,
            SimPos(at),
            PrevSimPos(at),
            SimVel(SubBlockPos::new(0, 0, 0)),
        ))
        .id()
}

/// Where the player stands (drawn there at once: no slide from where it was), and its mark.
fn standing(app: &App, player: Entity) -> (SubBlockPos, Option<Placing>) {
    let at = app.world().get::<SimPos>(player).unwrap().0;
    assert_eq!(app.world().get::<PrevSimPos>(player).unwrap().0, at);
    (at, app.world().get::<Placing>(player).copied())
}

/// The mark of a player spawned at its saved feet at tick 5.
const SAVED: Placing = Placing {
    since: Tick(5),
    noclip: false,
    at_spawn: false,
};

/// `place_players` on a restored noclipper: left in the stone (its mark gone),
/// where an ordinary returning player is lifted out.
#[test]
fn place_players_leaves_a_restored_noclipper_in_blocks() {
    for (noclip, stands_at) in [(true, feet(3)), (false, feet(10))] {
        let (registry, stone) = registry();
        let mut app = placing_app(world(stone, 10), registry, feet(40));
        let player = marked(&mut app, feet(3), Placing { noclip, ..SAVED });
        app.update();
        assert_eq!(standing(&app, player), (stands_at, None), "noclip {noclip}");
    }
}

/// The spawn point is the generated ground: what was built over it since, however tall (here
/// far past the rise a returning player is allowed), lifts a player put there onto it.
#[test]
fn a_player_at_a_spawn_point_built_over_stands_on_the_build() {
    let (registry, stone) = registry();
    let mut app = placing_app(world(stone, 40), registry, feet(3));
    let player = marked(&mut app, feet(3), Placing::at_spawn(Tick(5)));
    app.update();
    assert_eq!(standing(&app, player), (feet(40), None));
}

/// The blocks and the spawn point are those of the realm a player is in, and it stays in it: lifted out of what was
/// built there, where the main realm has room, and sent to its spawn point when stuck.
#[test]
fn a_player_is_placed_among_the_blocks_of_its_realm() {
    let (registry, stone) = registry();
    for (from, to) in [(feet(10), feet(14)), (feet(0), feet(20))] {
        let mut app = placing_app(world(stone, 0), registry.clone(), feet(1));
        app.insert_resource(JoinLimits {
            max_rise_blocks: 5,
            ..JoinLimits::default()
        });
        let number = RealmId::new(3).unwrap();
        let other = open_realm(app.world_mut(), number);
        let land = (RealmBlocks(world(stone, 14)), SpawnPoint(feet(20)));
        app.world_mut().entity_mut(other).insert(land);
        let player = marked(&mut app, from, SAVED);
        app.world_mut().entity_mut(player).insert(InRealm(number));
        app.update();
        assert_eq!(standing(&app, player), (to, None));
        assert_eq!(app.world().get::<InRealm>(player), Some(&InRealm(number)));
    }
}

/// A returning player sent to the spawn point is placed there in the same tick, before anything
/// reads its position: never left in what was built over it.
#[test]
fn a_player_sent_to_the_spawn_point_is_placed_there_too() {
    let (registry, stone) = registry();
    let mut world = world(stone, 40);
    for y in 0..5 {
        world.set_block(BlockPos::new(10, y, 4), stone);
    }
    let at_ten = |y: i32| SubBlockPos::new(10 * U + U / 2, y * U, 4 * U + U / 2);
    let mut app = placing_app(world, registry, at_ten(2));
    let player = marked(&mut app, feet(3), SAVED);
    app.update();
    assert_eq!(standing(&app, player), (at_ten(5), None));
}

/// Nothing free over the spawn point as far as its chunks are loaded: it waits for the next one
/// with a new timeout (its own had nearly ended), then is left there: never sent to and fro.
#[test]
fn a_player_without_room_over_the_spawn_point_waits_then_stays_there() {
    let (registry, stone) = registry();
    let mut world = world(stone, 64);
    for y in 0..64 {
        world.set_block(BlockPos::new(10, y, 4), stone);
    }
    let mut app = placing_app(world, registry, feet(3));
    let timeout = JoinLimits::default().load_timeout_ticks;
    let now = Tick(5 + timeout);
    app.insert_resource(now);
    // Stuck in the other column, and timed out.
    let player = marked(
        &mut app,
        SubBlockPos::new(10 * U + U / 2, 3 * U, 4 * U + U / 2),
        SAVED,
    );
    app.update();
    let waiting = Some(Placing::at_spawn(now));
    assert_eq!(standing(&app, player), (feet(3), waiting));
    app.insert_resource(Tick(now.0 + timeout - 1));
    app.update();
    assert_eq!(standing(&app, player), (feet(3), waiting));
    app.insert_resource(Tick(now.0 + timeout));
    app.update();
    assert_eq!(standing(&app, player), (feet(3), None));
}

/// A player saved standing on a slab (feet at its top, half a block up its cell)
/// fits there; one saved inside the slab's half is lifted onto the next free block.
#[test]
fn a_player_saved_on_a_slab_fits_on_it() {
    let (registry, stone) = registry();
    let slab = registry
        .id_of("mossholm_survival:cobblestone_slab[half_cell=bottom]")
        .unwrap();
    let mut world = world(stone, 0);
    world.set_block(BlockPos::new(4, 3, 4), slab);
    let on_slab = SubBlockPos::new(4 * U + U / 2, 3 * U + U / 2, 4 * U + U / 2);
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, on_slab, 16),
        Placement::Fits
    );
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, feet(3), 16),
        Placement::Lifted(feet(4))
    );
}

/// Review of B3-3: the cells under the feet within a rising box's reach count: unloaded, the
/// placement waits; in a chunk the server will never have, the player goes to the spawn point
/// (lifting it would only let it fall back and freeze there).
#[test]
fn a_cell_under_the_feet_within_a_rising_boxs_reach_counts() {
    let (registry, stone) = registry();
    let world = world(stone, 0);
    // Feet a quarter block up row 0: the row below (chunk (0, -1, 0)) is within reach.
    let low = SubBlockPos::new(4 * U + U / 2, U / 4, 4 * U + U / 2);
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, low, 16),
        Placement::Unknown
    );
    assert_eq!(
        place(&world, &registry, &BODY, |chunk| chunk.y == -1, low, 16),
        Placement::Stuck
    );
}

/// Review of B3-6b: a returning player on stairs forming corners waits for the neighbours
/// their corner reads (here across a chunk border); a chunk that will never load counts as
/// none, and a loaded one decides.
#[test]
fn stairs_forming_corners_wait_for_their_neighbours() {
    let (registry, _) = registry();
    let stairs = registry
        .id_of("mossholm_survival:cobblestone_stairs[facing=north,half=bottom]")
        .unwrap();
    assert!(registry.forms_corners(stairs));
    let mut world = world(BlockId::AIR, 0);
    let cell = BlockPos::new(31, 10, 4);
    world.set_block(cell, stairs);
    let on_it = SubBlockPos::new(31 * U + U / 2, 10 * U, 4 * U + U / 2);
    assert_eq!(
        place(&world, &registry, &BODY, |_| false, on_it, 16),
        Placement::Unknown
    );
    let beyond = ChunkPos::new(1, 0, 0);
    assert_ne!(
        place(&world, &registry, &BODY, |chunk| chunk == beyond, on_it, 16),
        Placement::Unknown
    );
    world.insert_chunk(beyond, ChunkStorage::default());
    assert_ne!(
        place(&world, &registry, &BODY, |_| false, on_it, 16),
        Placement::Unknown
    );
}
