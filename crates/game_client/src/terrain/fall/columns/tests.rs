//! What is drawn while blocks come down: the cells they landed in, their copies, and the bounds
//! on both.

use game_voxel::ChunkStorage;

use super::*;

const STONE: BlockId = BlockId(1);
const REED: BlockId = BlockId(2);
const WATER: BlockId = BlockId(3);
const NOW: Duration = Duration::from_secs(5);

fn up(y: i32) -> BlockPos {
    BlockPos::new(5, y, 5)
}

/// Two chunks of air, one over the other, holding `cells`.
fn world(cells: &[(BlockPos, BlockId)]) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in 0..2 {
        world.insert_chunk(ChunkPos::new(0, y, 0), ChunkStorage::default());
    }
    for &(pos, block) in cells {
        world.set_block(pos, block).unwrap();
    }
    world
}

fn column(bottom: i32, height: u16, distance: u16) -> FallenColumn {
    FallenColumn {
        bottom: up(bottom),
        height,
        distance,
    }
}

/// Opens `columns` at `now`, each cell lit by its height and dark where `world` has a stone. The
/// chunks to mesh again.
fn open(
    drops: &mut Drops,
    columns: &[FallenColumn],
    world: &VoxelWorld,
    now: Duration,
) -> BTreeSet<ChunkPos> {
    let light = |pos: BlockPos| {
        let dark = world.block(pos)? == STONE;
        let sky = if dark {
            0
        } else {
            u8::try_from(pos.y % 16).ok()?
        };
        Some([0, 0, 0, sky])
    };
    let settings = FallSettings::default();
    for column in columns {
        drops.open_column(*column, columns, world, light, now, &settings);
    }
    drops.leaving().clone()
}

fn shown(drops: &Drops, y: i32) -> Option<ShownCell> {
    let around = drops.around(up(y).chunk());
    around.into_iter().find(|shown| shown.pos == up(y))
}

fn time(distance: u16) -> Duration {
    drop_time(distance, &FallSettings::default())
}

/// The cells landed in are drawn as they were, fluid and light included, until the copy is
/// there: then their chunks are meshed again, once.
#[test]
fn a_landing_is_drawn_as_it_was_until_the_copy_is_there() {
    let mut world = world(&[(up(10), STONE), (up(11), STONE), (up(4), REED)]);
    world.set_fluid(up(5), WATER).unwrap();
    let mut drops = Drops::default();
    let drawn = open(&mut drops, &[column(10, 2, 6)], &world, NOW);
    assert_eq!(drawn, BTreeSet::from([up(4).chunk()]));

    let was = |y: i32, block, fluid| {
        Some(ShownCell {
            pos: up(y),
            cell: Cell::single(block),
            fluid,
            light: [0, 0, 0, u8::try_from(y).unwrap()],
        })
    };
    assert_eq!(shown(&drops, 4), was(4, REED, BlockId::AIR));
    assert_eq!(shown(&drops, 5), was(5, BlockId::AIR, WATER));
    assert_eq!(drops.around(ChunkPos::new(1, 1, 1)).len(), 2, "a neighbour");
    assert!(drops.around(ChunkPos::new(2, 0, 0)).is_empty());
    let pieces: Vec<&DropPiece> = drops.pieces.values().collect();
    let piece = DropPiece {
        cells: vec![(up(10), Cell::single(STONE)), (up(11), Cell::single(STONE))],
        // Over it, not under it nor inside.
        light: [0, 0, 0, 12],
        trip: Trip {
            way: Way::Down(6),
            start: NOW,
            duration: time(6),
        },
        seen: NOW,
    };
    assert_eq!(pieces, [&piece]);

    let there = NOW + time(6);
    assert!(drops.land(there - Duration::from_millis(1)).is_empty());
    assert_eq!(drops.cells, 2);
    assert_eq!(drops.land(there), BTreeSet::from([up(4).chunk()]));
    assert!(drops.is_calm() && drops.cells == 0);
    assert!(drops.land(there).is_empty());
}

/// A column that comes down by less than its height lands where its own blocks were: those
/// cells are open until then, not the blocks that left them, and lit as what is around.
#[test]
fn a_cell_left_and_landed_in_is_open_meanwhile() {
    let cells: Vec<(BlockPos, BlockId)> = (30..34).map(|y| (up(y), STONE)).collect();
    let world = world(&cells);
    let mut drops = Drops::default();
    // Told in two parts, as when the lowest of them broke.
    open(
        &mut drops,
        &[column(30, 1, 2), column(31, 3, 2)],
        &world,
        NOW,
    );
    for (y, light) in [(28, 12), (29, 13), (30, 13), (31, 13)] {
        let shown = shown(&drops, y).unwrap();
        assert_eq!(shown.cell, Cell::single(BlockId::AIR), "y = {y}");
        assert_eq!(shown.light, [0, 0, 0, light], "y = {y}");
    }
    assert_eq!(shown(&drops, 32), None, "left, and air already");
    // One copy per chunk, both lit though the blocks between are dark.
    let pieces: Vec<(usize, Light)> = drops
        .pieces
        .values()
        .map(|piece| (piece.cells.len(), piece.light))
        .collect();
    assert_eq!(pieces, [(2, [0, 0, 0, 13]), (2, [0, 0, 0, 13])]);
    // The border's cells are in the meshes of both chunks.
    let both = BTreeSet::from([up(0).chunk(), up(32).chunk()]);
    assert_eq!(drops.land(NOW + time(2)), both);
}

/// A fall that goes on at the next tick: the second copy leaves when and where the first gets
/// there, and the cell between stays open all along.
#[test]
fn a_fall_goes_on_from_where_its_copy_is() {
    let mut world = world(&[(up(40), STONE)]);
    let mut drops = Drops::default();
    open(&mut drops, &[column(40, 1, 9)], &world, NOW);
    world.set_block(up(40), BlockId::AIR);
    world.set_block(up(31), STONE);
    let tick = NOW + Duration::from_millis(33);
    open(&mut drops, &[column(31, 1, 4)], &world, tick);

    let starts: Vec<Duration> = drops
        .pieces
        .values()
        .map(|piece| piece.trip.start)
        .collect();
    assert_eq!(starts, [NOW + time(9), NOW]);
    drops.land(NOW + time(9));
    assert_eq!(shown(&drops, 31), None);
    let open_still = shown(&drops, 27).unwrap();
    assert_eq!(open_still.cell, Cell::single(BlockId::AIR));
    drops.land(NOW + time(9) + time(4));
    assert!(drops.is_calm());

    // Another block lands where one did not get yet: open until the last of them.
    let world = self::world(&[(up(10), STONE), (up(20), STONE)]);
    open(&mut drops, &[column(10, 1, 5)], &world, NOW);
    open(&mut drops, &[column(20, 1, 15)], &world, NOW);
    assert_eq!(drops.cells, 1);
    drops.land(NOW + time(5));
    assert!(shown(&drops, 5).is_some());
    drops.land(NOW + time(15));
    assert!(drops.is_calm());
}

/// Whatever the server says, what is tracked and meshed is bounded, and a column past the bounds,
/// or of nothing, changes no picture.
#[test]
fn what_a_server_says_is_bounded() {
    let mut world = VoxelWorld::default();
    for y in 0..8 {
        world.insert_chunk(ChunkPos::new(0, y, 0), ChunkStorage::Uniform(STONE));
    }
    let mut drops = Drops::default();
    for _ in 0..4 {
        for x in 0..32 {
            let columns: Vec<FallenColumn> = (0..32)
                .map(|z| FallenColumn {
                    bottom: BlockPos::new(x, 100, z),
                    height: 60,
                    distance: u16::try_from(1 + (x + z) % 50).unwrap(),
                })
                .collect();
            open(&mut drops, &columns, &world, NOW);
            drops.told_all();
            assert!(drops.cells <= MAX_LANDING_CELLS);
            assert!(drops.pieces.len() <= MAX_DROP_PIECES);
            assert!(drops.leaving.len() <= MAX_DROP_CHUNKS);
        }
    }
    assert!(!drops.is_calm());
    drops.land(NOW + Duration::from_secs(3600));
    assert!(drops.is_calm() && drops.cells == 0);

    let mut drops = Drops::default();
    let odd = [
        column(100, 0, 5),
        column(100, 5, 0),
        column(100, u16::MAX, 5),
        column(i32::MAX, 9, 9),
        column(i32::MIN, 9, 9),
        FallenColumn {
            bottom: BlockPos::new(i32::MIN, i32::MAX, i32::MIN),
            height: 256,
            distance: u16::MAX,
        },
    ];
    open(&mut drops, &odd, &world, NOW);
    assert!(drops.is_calm() && drops.pieces.is_empty());

    // The same block told to come down for ever: its copies do not queue for ever.
    let longest = time(MAX_FALLEN_CELLS) * (MAX_WAITING_FALLS + 2);
    for step in 0..200 {
        let bottom = 101 + step % 2;
        drops.pieces.clear();
        drops.told_all();
        open(&mut drops, &[column(bottom, 2, 1)], &world, NOW);
    }
    let last = drops.landing.values().flat_map(BTreeMap::values);
    assert!(last.map(|landing| landing.until).max().unwrap() <= NOW + longest);
}

/// Down as things fall: a quarter of the way at half the time; twice the time for four times the
/// way, up to the longest; still before it leaves and once there. To a side, half of the way at half the time.
#[test]
fn a_copy_comes_down_with_a_falls_pull() {
    let settings = FallSettings::default();
    assert_eq!(time(1), Duration::from_millis(settings.drop_ms));
    assert_eq!(time(4), time(1) * 2);
    let longest = Duration::from_millis(settings.drop_max_ms);
    assert_eq!(time(MAX_FALLEN_CELLS), longest);

    let from = Vec3::new(5.0, 20.0, -3.0);
    for (way, half, end) in [
        (
            Way::Down(8),
            Vec3::new(5.0, 18.0, -3.0),
            Vec3::new(5.0, 12.0, -3.0),
        ),
        (
            Way::Side(Face::PosX),
            Vec3::new(5.5, 20.0, -3.0),
            Vec3::new(6.0, 20.0, -3.0),
        ),
        (
            Way::Side(Face::NegY),
            Vec3::new(5.0, 19.5, -3.0),
            Vec3::new(5.0, 19.0, -3.0),
        ),
    ] {
        let dropping = Dropping {
            from,
            trip: Trip {
                way,
                start: NOW,
                duration: Duration::from_secs(2),
            },
            seen: NOW,
        };
        let after = |ms: u64| dropping.place(NOW + Duration::from_millis(ms));
        assert_eq!(dropping.place(Duration::ZERO), from);
        assert_eq!(after(0), from);
        assert_eq!(after(1000), half);
        assert_eq!([after(2000), after(9000)], [end; 2]);
    }
}

/// What a frame meshes while it waits is bounded: a fall over more chunks is there at once, and of
/// many that get there together the last wait for the next frames, their copies where they got.
#[test]
fn a_frame_meshes_few_chunks_for_what_goes() {
    let mut world = VoxelWorld::default();
    for x in 0..12 {
        for y in 0..2 {
            world.insert_chunk(ChunkPos::new(x, y, 0), ChunkStorage::default());
        }
    }
    let at = |x: i32| BlockPos::new(x * 32 + 5, 10, 5);
    for x in 0..12 {
        world.set_block(at(x), STONE).unwrap();
    }
    let fall = |x: i32| FallenColumn {
        bottom: at(x),
        height: 1,
        distance: 4,
    };
    let mut drops = Drops::default();
    // Twelve in one frame, each in a chunk of its own: eight copies.
    let columns: Vec<FallenColumn> = (0..12).map(fall).collect();
    let leaving = open(&mut drops, &columns, &world, NOW);
    assert_eq!(leaving.len(), MAX_DROP_CHUNKS);
    assert_eq!((drops.cells, drops.pieces.len()), (8, 8));
    // The others in the next frame, a moment later.
    drops.leaving.clear();
    let next = NOW + Duration::from_millis(1);
    assert_eq!(open(&mut drops, &columns[8..], &world, next).len(), 4);

    let late = NOW + Duration::from_secs(60);
    assert_eq!(drops.land(late).len(), 8);
    assert_eq!(drops.cells, 4);
    let end = next + time(4);
    assert!(NOW + time(4) <= drops.landed && drops.landed < end);
    assert_eq!(drops.land(late).len(), 4);
    assert!(drops.is_calm() && drops.landed == late);
}

/// What leaves and what gets there in one frame share its chunks: what got there waits for a frame
/// in which nothing leaves, a tick at most, its copy still drawn.
#[test]
fn what_got_there_leaves_the_frame_to_what_goes() {
    let mut world = VoxelWorld::default();
    for x in 0..12 {
        for y in 0..2 {
            world.insert_chunk(ChunkPos::new(x, y, 0), ChunkStorage::default());
        }
    }
    let at = |x: i32| BlockPos::new(x * 32 + 5, 10, 5);
    for x in 0..12 {
        world.set_block(at(x), STONE).unwrap();
    }
    let falls = |xs: std::ops::Range<i32>| -> Vec<FallenColumn> {
        let fall = |x| FallenColumn {
            bottom: at(x),
            height: 1,
            distance: 4,
        };
        xs.map(fall).collect()
    };
    let there = NOW + time(4);
    let drops = |leaving: std::ops::Range<i32>| {
        let mut drops = Drops::default();
        assert_eq!(open(&mut drops, &falls(0..4), &world, NOW).len(), 4);
        drops.leaving.clear();
        open(&mut drops, &falls(leaving), &world, there);
        drops
    };

    // Four chunks for each: they fit.
    assert_eq!(drops(4..8).land(there).len(), 4);

    let mut crowded = drops(4..12);
    assert!(crowded.land(there).is_empty());
    assert!(crowded.landed < there, "their copies are still drawn");
    assert_eq!(crowded.cells, 12);
    // Something leaves in every frame: a tick later, all the same.
    let late = there + MAX_LATE;
    assert!(crowded.land(late - Duration::from_nanos(1)).is_empty());
    assert_eq!(crowded.land(late).len(), 4);
    assert_eq!(crowded.landed, late);

    // Nothing leaves in the next frame: they are there.
    let mut calm = drops(4..12);
    assert!(calm.land(there).is_empty());
    calm.leaving.clear();
    assert_eq!(calm.land(there + Duration::from_millis(3)).len(), 4);
}

/// A copy whose blocks are still on their way is hidden until the last copy is gone, however late
/// that one is: never both.
#[test]
fn a_waiting_copy_shows_when_the_last_one_goes() {
    use bevy::ecs::system::RunSystemOnce;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins).init_resource::<Drops>();
    let copy = |start: Duration| Dropping {
        from: Vec3::ZERO,
        trip: Trip {
            way: Way::Side(Face::PosX),
            start,
            duration: Duration::from_millis(100),
        },
        seen: start,
    };
    let end = NOW + Duration::from_millis(100);
    let mut spawn = |copy, visibility| {
        let place = Transform::default();
        app.world_mut().spawn((copy, place, visibility)).id()
    };
    let last = spawn(copy(NOW), Visibility::Inherited);
    let next = spawn(copy(end), Visibility::Hidden);
    let mut frame = |now: Duration, landed: Duration| {
        app.world_mut().resource_mut::<Drops>().landed = landed;
        let mut time = Time::<()>::default();
        time.advance_to(now);
        app.insert_resource(time);
        app.world_mut().run_system_once(animate_drops).unwrap();
        [last, next].map(|copy| {
            let shown = app.world().get::<Visibility>(copy)?;
            Some(*shown == Visibility::Inherited)
        })
    };
    let moment = Duration::from_millis(5);
    assert_eq!(frame(end - moment, end - moment), [Some(true), Some(false)]);
    // The last one got there; the frame was full.
    let before = end - Duration::from_nanos(1);
    assert_eq!(frame(end + moment, before), [Some(true), Some(false)]);
    let after = end + moment * 2;
    assert_eq!(frame(after, after), [None, Some(true)]);
}
