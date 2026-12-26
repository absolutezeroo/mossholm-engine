use crate::mechanisms::OpenSky;
use std::collections::BTreeMap;

use game_persistence::SkyRow;
use game_protocol::{ChunkPayload, SkyMask, WorldToClient};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, ChunkStorage,
    chunk::ColumnMask,
};

use super::{ServerSky, SkyFacts, layers, predicted_layers};
use crate::world::ChunkMessages;

fn registry() -> BlockRegistry {
    game_content::test_support::shipped_registry()
}

fn stone(registry: &BlockRegistry) -> BlockId {
    registry.id_of("mossholm_survival:stone").unwrap()
}

/// Facts with every column's top at `y`.
fn tops_at(y: i32) -> SkyFacts {
    SkyFacts {
        predicted: Some(predicted_layers(&[y; 1024])),
        ..SkyFacts::default()
    }
}

/// A cached `ChunkData` for each of `chunks`, with an open mask.
fn messages(chunks: &[ChunkPos]) -> ChunkMessages {
    ChunkMessages(
        chunks
            .iter()
            .map(|&pos| {
                let message = WorldToClient::ChunkData {
                    pos,
                    revision: ChunkRevision(0),
                    payload: ChunkPayload::Uniform(BlockId::AIR),
                    parts: None,
                    sky: SkyMask::Open,
                    fluids: None,
                    biomes: game_protocol::ChunkBiomes::default(),
                };
                (pos, message)
            })
            .collect::<BTreeMap<_, _>>(),
    )
}

fn mask_of(messages: &ChunkMessages, pos: ChunkPos) -> SkyMask {
    match messages.0.get(&pos) {
        Some(WorldToClient::ChunkData { sky, .. }) => *sky,
        other => panic!("no chunk data for {pos:?}: {other:?}"),
    }
}

fn at(y: i32) -> ChunkPos {
    ChunkPos::new(0, y, 0)
}

/// Column `(x, z)` alone.
fn column(x: u16, z: u16) -> ColumnMask {
    let mut mask = ColumnMask::EMPTY;
    mask.insert(x, z);
    mask
}

/// The prediction is monotone, and a layer's blockers are the columns whose top reaches it.
#[test]
fn the_predicted_layers_are_the_columns_reaching_each_layer() {
    let tops: Vec<i32> = (0..1024)
        .map(|i| if i % 32 < 16 { 40 } else { 10 })
        .collect();
    let predicted = predicted_layers(&tops);
    assert_eq!(predicted.len(), 32, "layers -16 to 15");
    let layer = |y: i32| predicted[usize::try_from(y + 16).unwrap()];
    assert_eq!(layer(-1), ColumnMask::FULL);
    assert_eq!(layer(0), ColumnMask::FULL);
    assert_eq!(layer(2), ColumnMask::EMPTY);
    let mut low_half = ColumnMask::EMPTY;
    for z in 0..32 {
        for x in 0..16 {
            low_half.insert(x, z);
        }
    }
    assert_eq!(layer(1), low_half);
    for y in -16..15 {
        assert_eq!(layer(y).union(layer(y + 1)), layer(y), "monotone at {y}");
    }
}

/// The ground the streaming reaches down to (ADR 0014 amendment of 2026-12-20): the layer of a
/// chunk column's lowest top, the lowest of its 3×3 chunk columns known, none unknown.
#[test]
fn the_ground_near_a_column_is_its_lowest_known_top() {
    let mut sky = ServerSky::default();
    assert_eq!(sky.ground_near(0, 0), None);
    let mut messages = messages(&[at(0), ChunkPos::new(1, 0, 1), ChunkPos::new(5, 0, 5)]);
    let mut tops = [100; 1024];
    // One column of the chunk column lower: its layer (40 is in layer 1).
    tops[517] = 40;
    let facts = SkyFacts {
        predicted: Some(predicted_layers(&tops)),
        ..SkyFacts::default()
    };
    sky.integrate(at(0), ColumnMask::EMPTY, facts, &mut messages);
    assert_eq!(sky.ground_near(0, 0), Some(1));
    // A neighbour lower still wins; one two columns away does not count.
    sky.integrate(
        ChunkPos::new(1, 0, 1),
        ColumnMask::EMPTY,
        tops_at(-70),
        &mut messages,
    );
    sky.integrate(
        ChunkPos::new(5, 0, 5),
        ColumnMask::EMPTY,
        tops_at(-500),
        &mut messages,
    );
    assert_eq!(sky.ground_near(0, 0), Some(-3));
    assert_eq!(sky.ground_near(2, 2), Some(-3));
    assert_eq!(sky.ground_near(3, 3), None);
}

/// A layer not loaded is predicted: under the ground every column is closed, above it open;
/// a loaded layer answers for itself.
#[test]
fn the_generator_predicts_the_layers_not_loaded() {
    let mut messages = messages(&[at(-1), at(0)]);
    let mut sky = ServerSky::default();
    sky.integrate(at(-1), ColumnMask::EMPTY, tops_at(10), &mut messages);
    assert_eq!(mask_of(&messages, at(-1)), SkyMask::Closed);
    // Layer 0 loaded without a blocker: its own blockers count, not the generator's top.
    sky.integrate(at(0), ColumnMask::EMPTY, tops_at(10), &mut messages);
    assert_eq!(mask_of(&messages, at(-1)), SkyMask::Open);
    assert_eq!(mask_of(&messages, at(0)), SkyMask::Open);
}

/// A chunk arriving above changes the masks of every loaded chunk below it, a layer not
/// loaded skipped (review of L5c-1: the walk stopped there), each recorded once as a change.
#[test]
fn a_chunk_arriving_above_closes_the_sky_of_every_loaded_chunk_below() {
    let mut messages = messages(&[at(-3), at(-1), at(0), at(1)]);
    let mut sky = ServerSky::default();
    for y in [-3, -1, 0] {
        sky.integrate(at(y), ColumnMask::EMPTY, SkyFacts::default(), &mut messages);
    }
    assert!(sky.take_changes().is_empty(), "nothing changed yet");
    sky.integrate(at(1), ColumnMask::FULL, SkyFacts::default(), &mut messages);
    assert_eq!(mask_of(&messages, at(1)), SkyMask::Open);
    for y in [0, -1, -3] {
        assert_eq!(mask_of(&messages, at(y)), SkyMask::Closed, "layer {y}");
    }
    assert_eq!(
        sky.take_changes().into_iter().collect::<Vec<_>>(),
        vec![
            (at(-3), SkyMask::Closed),
            (at(-1), SkyMask::Closed),
            (at(0), SkyMask::Closed)
        ]
    );
}

/// A block put in a column of a loaded chunk closes that column below and records the
/// chunk's stored row; broken, it opens it again and the row is deleted (back to its
/// generated blockers). Two changes in one column of a frame walk down once.
#[test]
fn a_roof_built_and_broken_changes_the_mask_below_and_the_stored_row() {
    let registry = registry();
    let stone = stone(&registry);
    let mut world = VoxelWorld::default();
    world.insert_chunk(at(0), ChunkStorage::Uniform(BlockId::AIR));
    world.insert_chunk(at(1), ChunkStorage::Uniform(BlockId::AIR));
    let mut messages = messages(&[at(0), at(1)]);
    let mut sky = ServerSky::default();
    sky.integrate(at(0), ColumnMask::EMPTY, SkyFacts::default(), &mut messages);
    sky.integrate(at(1), ColumnMask::EMPTY, SkyFacts::default(), &mut messages);

    let roof = BlockPos::new(3, 40, 5);
    let second = BlockPos::new(3, 50, 5);
    for pos in [roof, second] {
        world.set_cell(pos, Cell::single(stone)).unwrap();
        sky.cell_changed(&world, &registry, pos);
    }
    sky.flush(&mut messages);
    assert_eq!(
        mask_of(&messages, at(0)),
        SkyMask::of(column(3, 5).complement())
    );
    let sees = |y: i32| sky.sees(&world, &registry, BlockPos::new(3, y, 5));
    // Under both, between the two, the higher one itself, above, and where nothing is loaded.
    assert_eq!(
        [5, 45, 50, 51, 70].map(sees),
        [Some(false), Some(false), Some(true), Some(true), None]
    );
    let beside = BlockPos::new(4, 5, 5);
    assert_eq!(sky.sees(&world, &registry, beside), Some(true));
    assert_eq!(sky.take_changes().len(), 1);
    assert_eq!(
        sky.take_rows().into_iter().collect::<Vec<_>>(),
        vec![(
            at(1),
            Some(SkyRow {
                columns: column(3, 5),
                generated: ColumnMask::EMPTY
            })
        )]
    );

    for pos in [roof, second] {
        world.set_cell(pos, Cell::single(BlockId::AIR)).unwrap();
        sky.cell_changed(&world, &registry, pos);
    }
    sky.flush(&mut messages);
    assert_eq!(mask_of(&messages, at(0)), SkyMask::Open);
    assert_eq!(
        sky.take_changes().into_iter().collect::<Vec<_>>(),
        vec![(at(0), SkyMask::Open)]
    );
    assert_eq!(
        sky.take_rows().into_iter().collect::<Vec<_>>(),
        vec![(at(1), None)]
    );
}

/// A chunk not loaded with a stored row counts by its row, not by the prediction: an
/// acquire brings its column's rows. What this run knows already is newer.
#[test]
fn a_stored_row_stands_for_its_chunk_not_loaded() {
    let mut messages = messages(&[at(0)]);
    let mut sky = ServerSky::default();
    // Layer 1 predicted full (tops at 40), but its row says a shaft was dug in column (3, 5).
    let dug = column(3, 5).complement();
    let facts = SkyFacts {
        rows: vec![(
            at(1),
            SkyRow {
                columns: dug,
                generated: ColumnMask::FULL,
            },
        )],
        ..tops_at(40)
    };
    sky.integrate(at(0), ColumnMask::EMPTY, facts, &mut messages);
    assert_eq!(mask_of(&messages, at(0)), SkyMask::of(column(3, 5)));
    // A later acquire's older row of layer 1 does not replace what is known.
    let mut more = self::messages(&[at(-1)]);
    let older = SkyFacts {
        rows: vec![(
            at(1),
            SkyRow {
                columns: ColumnMask::FULL,
                generated: ColumnMask::FULL,
            },
        )],
        ..tops_at(40)
    };
    sky.integrate(at(-1), ColumnMask::EMPTY, older, &mut more);
    assert_eq!(sky.open_mask(at(0)), column(3, 5));
}

/// A chunk unloaded with blockers changed from its generated ones stays known as stored
/// (its row is on disk); one without, or never changed, is predicted again. The tops go with
/// the last loaded chunk of their column, counted whether or not the first had them.
#[test]
fn an_unloaded_chunk_stays_known_when_its_row_was_written() {
    let registry = registry();
    let stone = stone(&registry);
    let mut world = VoxelWorld::default();
    for y in [0, 1] {
        world.insert_chunk(at(y), ChunkStorage::Uniform(BlockId::AIR));
    }
    let mut messages = messages(&[at(0), at(1)]);
    let mut sky = ServerSky::default();
    sky.integrate(at(0), ColumnMask::EMPTY, SkyFacts::default(), &mut messages);
    sky.integrate(at(1), ColumnMask::EMPTY, tops_at(-100), &mut messages);
    let roof = BlockPos::new(3, 40, 5);
    world.set_cell(roof, Cell::single(stone)).unwrap();
    sky.cell_changed(&world, &registry, roof);
    sky.flush(&mut messages);
    sky.unloaded(at(1));
    assert_eq!(sky.loaded(), 1);
    // Layer 1 is no longer loaded: its stored blockers answer, not the prediction (open).
    assert_eq!(sky.open_mask(at(0)), column(3, 5).complement());
    sky.unloaded(at(0));
    assert_eq!(sky.loaded(), 0);
    // The tops went with the last chunk of their column: nothing predicted below.
    assert_eq!(sky.open_mask(at(-10)), column(3, 5).complement());
}

/// Each layer's prediction, from `generator`'s tops, against the blockers it generates in that
/// layer and the ones above, for chunk columns `columns` around the surface: returns how many
/// block columns a feature raised above their terrain.
fn assert_the_prediction_is_exact(
    generator: &game_worldgen::WorldGenerator,
    columns: &[(i32, i32)],
) -> usize {
    assert_the_prediction_is_exact_down_to(generator, columns, 2)
}

/// The same, `below` layers under the origin's surface layer.
fn assert_the_prediction_is_exact_down_to(
    generator: &game_worldgen::WorldGenerator,
    columns: &[(i32, i32)],
    below: i32,
) -> usize {
    let registry = registry();
    let top = generator.column(0, 0).height;
    let (surface, _) = BlockPos::new(0, top, 0).split();
    let (bottom, _) = layers();
    let mut raised = 0;
    for &(cx, cz) in columns {
        let tops = generator.column_tops(cx, cz);
        let predicted = predicted_layers(&tops);
        let mut above = ColumnMask::EMPTY;
        for y in (surface.y - below..=surface.y + 3).rev() {
            let chunk = generator.generate_chunk(ChunkPos::new(cx, y, cz));
            let blockers = game_voxel::light::blocker_columns(&chunk, None, &registry);
            for z in 0..32_u16 {
                for x in 0..32_u16 {
                    if blockers.contains(x, z) {
                        above.insert(x, z);
                    }
                }
            }
            let layer = usize::try_from(y - bottom).unwrap();
            assert_eq!(predicted[layer], above, "layer {y} of ({cx}, {cz})");
        }
        raised += (0..1024)
            .filter(|&i| {
                tops[i as usize] > generator.column(cx * 32 + i % 32, cz * 32 + i / 32).height
            })
            .count();
    }
    raised
}

/// The server's sky prediction rests on `column_tops` being the highest generated sky blocker
/// (review of L5c-1: trunks block the sky, leaves let it through): for the shipped
/// generator, each predicted layer is exactly the generated blockers from it up.
#[test]
fn the_shipped_generators_prediction_is_its_generated_blockers() {
    let generator = crate::test_support::shipped_generator();
    let top = generator.column(0, 0).height;
    let (surface, _) = BlockPos::new(0, top, 0).split();
    let columns = [
        (surface.x, surface.z),
        (surface.x + 5, surface.z - 3),
        (surface.x - 7, surface.z + 9),
    ];
    assert_the_prediction_is_exact(&generator, &columns);
}

/// Over a wood, the same, with many columns raised by trunks, so a chunk never loaded
/// gets the sky it would have once generated.
#[test]
fn the_prediction_over_a_wood_is_the_generated_blockers() {
    let generator = crate::test_support::grove_generator();
    let raised = assert_the_prediction_is_exact(&generator, &[(0, 0), (1, -1), (-2, 1)]);
    assert!(raised > 20, "{raised} columns under a trunk");
}

/// Down cave entrances, the sky reaches into the caves, and the prediction of every
/// layer, deep ones included, is still exactly the generated blockers (a breached column's top
/// is found in its generated chunks).
#[test]
fn the_prediction_down_cave_entrances_is_the_generated_blockers() {
    let generator = crate::test_support::entrance_generator();
    let sited: Vec<(i32, i32)> = (-3..=3)
        .flat_map(|cz| (-3..=3).map(move |cx| (cx, cz)))
        .filter(|&(cx, cz)| {
            (0..1024).any(|i| generator.breached(cx * 32 + i % 32, cz * 32 + i / 32))
        })
        .take(4)
        .collect();
    assert!(sited.len() >= 2, "{} entrances", sited.len());
    assert_the_prediction_is_exact_down_to(&generator, &sited, 5);
}

/// A column left by its last loaded chunk forgets the rows read for it and those this run
/// wrote: memory follows the loaded columns. Failed before: the second ones stayed for the
/// run, one more for each chunk ever built in. They wait for an acquire that may have read the
/// column before they were committed.
#[test]
fn a_column_left_forgets_its_rows_once_none_of_its_chunks_is_being_acquired() {
    let registry = registry();
    let stone = stone(&registry);
    let mut world = VoxelWorld::default();
    world.insert_chunk(at(0), ChunkStorage::Uniform(BlockId::AIR));
    let mut messages = messages(&[at(0)]);
    let mut sky = ServerSky::default();
    let read = SkyFacts {
        rows: vec![(
            at(2),
            SkyRow {
                columns: column(1, 1),
                generated: ColumnMask::EMPTY,
            },
        )],
        ..SkyFacts::default()
    };
    sky.integrate(at(0), ColumnMask::EMPTY, read, &mut messages);
    let roof = BlockPos::new(3, 10, 5);
    world.set_cell(roof, Cell::single(stone)).unwrap();
    sky.cell_changed(&world, &registry, roof);
    sky.flush(&mut messages);
    sky.unloaded(at(0));
    assert_eq!(sky.kept(), (2, 1), "layers 0 and 2, layer 0's written here");
    // Layer -1 is being acquired, its rows perhaps read before layer 0's was written.
    sky.forget_idle_columns(|chunk| chunk == at(-1));
    let mut arrived = self::messages(&[at(-1)]);
    sky.integrate(at(-1), ColumnMask::EMPTY, SkyFacts::default(), &mut arrived);
    assert_eq!(
        sky.open_mask(at(-1)),
        column(3, 5).union(column(1, 1)).complement(),
        "what this run knows"
    );
    // A chunk is loaded again: nothing is forgotten.
    sky.forget_idle_columns(|_| false);
    assert_eq!(sky.kept(), (2, 1));

    sky.unloaded(at(-1));
    sky.forget_idle_columns(|chunk| chunk == ChunkPos::new(1, 0, 0));
    assert_eq!(sky.kept(), (0, 0));
    // The next acquire brings them from the database.
    let row = SkyRow {
        columns: column(3, 5),
        generated: ColumnMask::EMPTY,
    };
    let read = SkyFacts {
        rows: vec![(at(0), row)],
        ..SkyFacts::default()
    };
    sky.integrate(at(-1), ColumnMask::EMPTY, read, &mut arrived);
    assert_eq!(
        mask_of(&arrived, at(-1)),
        SkyMask::of(column(3, 5).complement())
    );
}

/// A chunk whose roof time opened before it came is as one an edit opened: its row says so,
/// against what it was generated with; and what stands below it is told which columns turned.
#[test]
fn a_roof_time_opened_is_written_as_an_edit_is() {
    let roof = column(3, 5);
    let arrive = |facts: SkyFacts, blockers| {
        let mut messages = messages(&[at(-1), at(0)]);
        let mut sky = ServerSky::default();
        let below = SkyFacts::default();
        sky.integrate(at(-1), ColumnMask::EMPTY, below, &mut messages);
        sky.take_turned();
        sky.integrate(at(0), blockers, facts, &mut messages);
        (sky.take_rows(), sky.take_turned())
    };
    let was = |columns, rows| SkyFacts {
        was: Some(columns),
        rows,
        ..SkyFacts::default()
    };
    let row = |columns, generated| SkyRow { columns, generated };

    // Never edited: what it was before is what it was generated with.
    let (rows, _) = arrive(was(roof, Vec::new()), ColumnMask::EMPTY);
    let opened = row(ColumnMask::EMPTY, roof);
    assert_eq!(rows, BTreeMap::from([(at(0), Some(opened))]));
    // Closed by an edit, and open again as it was generated: nothing to say any more.
    let closed = vec![(at(0), row(roof, ColumnMask::EMPTY))];
    let (rows, _) = arrive(was(roof, closed), ColumnMask::EMPTY);
    assert_eq!(rows, BTreeMap::from([(at(0), None)]));
    // Nothing of its roof changed, or nothing at all.
    let (rows, turned) = arrive(was(roof, Vec::new()), roof);
    assert!(rows.is_empty());
    assert_eq!(turned, BTreeMap::from([(at(-1), roof)]));
    let (rows, turned) = arrive(SkyFacts::default(), ColumnMask::EMPTY);
    assert!(rows.is_empty() && turned.is_empty());
}
