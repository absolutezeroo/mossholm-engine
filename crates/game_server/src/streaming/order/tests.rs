use super::*;
use crate::streaming::interest::{
    MAX_BELOW, MAX_HALF_HEIGHT, MAX_STREAMING_RADIUS, distance_squared,
};

/// What `Interest::wanted` did before the tables: visit the whole box around the centre,
/// keep the cylinder, sort by `(d², ChunkPos)`.
fn full_sort(interest: Interest, centre: ChunkPos) -> Vec<ChunkPos> {
    let (r, h, below) = (interest.radius(), interest.half_height(), interest.below());
    let mut chunks = Vec::new();
    for dy in -(h + below)..=h {
        for dz in -r..=r {
            for dx in -r..=r {
                let pos = ChunkPos::new(
                    centre.x.saturating_add(dx),
                    centre.y.saturating_add(dy),
                    centre.z.saturating_add(dz),
                );
                if interest.contains(centre, pos) {
                    chunks.push(pos);
                }
            }
        }
    }
    chunks.sort_unstable_by_key(|&pos| (distance_squared(centre, pos), pos));
    chunks
}

/// The stage 2 guarantee (`research_notes/Rendering performance/view_distance_scaling.md`):
/// the table walked around any centre is the old full sort, entry for entry, for several
/// radii (the code ceilings included) and centres (the origin, negative coordinates, next
/// to the world's bounds, outside the world, at the ends of `i32`).
#[test]
fn the_table_order_is_the_full_sort() {
    let centres = [
        ChunkPos::new(0, 0, 0),
        ChunkPos::new(-7, 3, 12),
        ChunkPos::new(1023, -15, -1024),
        ChunkPos::new(-1024, 15, 1020),
        ChunkPos::new(5000, 0, 0),
        ChunkPos::new(i32::MAX, i32::MIN, i32::MAX),
    ];
    // (radius, half-height, layers below): the last ones reach down to the ground.
    let shapes = [
        (2, 1, 0),
        (3, 2, 0),
        (8, 4, 0),
        (13, 5, 0),
        (MAX_STREAMING_RADIUS, 4, 0),
        (MAX_STREAMING_RADIUS, MAX_HALF_HEIGHT, 0),
        (8, 4, 8),
        (5, 2, 3),
        (MAX_STREAMING_RADIUS, MAX_HALF_HEIGHT, MAX_BELOW),
    ];
    for (r, h, below) in shapes {
        let interest = Interest::new(r, h).unwrap().with_below(below).unwrap();
        for centre in centres {
            let table: Vec<ChunkPos> = Order::plain(interest).around(centre).collect();
            assert_eq!(
                table,
                full_sort(interest, centre),
                "R {r}, H {h}, below {below}, {centre:?}"
            );
        }
    }
}

/// One table per shape, shared; one still in use survives the memo's clean-up.
#[test]
fn tables_are_shared_and_kept_while_in_use() {
    let a = Order::plain(Interest::new(5, 2).unwrap());
    let b = Order::plain(Interest::new(5, 2).unwrap());
    assert!(Arc::ptr_eq(&a.0, &b.0), "built once");
    // More shapes than the memo keeps spare: unused ones go, `a` stays.
    for r in 2..=MAX_STREAMING_RADIUS {
        for h in 1..=2 {
            let _ = Order::plain(Interest::new(r, h).unwrap());
        }
    }
    assert!(Arc::ptr_eq(
        &a.0,
        &Order::plain(Interest::new(5, 2).unwrap()).0
    ));
}

/// Yaw of the centre of `sector`.
fn yaw(sector: u8) -> u16 {
    u16::from(sector) * 4096
}

#[test]
fn sectors_follow_the_yaw_with_hysteresis() {
    assert_eq!(sector_of(0), 0);
    assert_eq!(sector_of(2047), 0);
    assert_eq!(sector_of(2048), 1);
    assert_eq!(sector_of(u16::MAX), 0, "wraps: just before a full turn");
    assert_eq!(sector_of(yaw(15)), 15);
    // Kept up to a quarter sector past its edge (2,048 + 1,024 units from its centre).
    assert_eq!(next_sector(Some(0), 3072), 0);
    assert_eq!(next_sector(Some(0), 3073), 1);
    assert_eq!(next_sector(Some(0), 0u16.wrapping_sub(3072)), 0, "across 0");
    assert_eq!(next_sector(Some(0), 0u16.wrapping_sub(3073)), 15);
    assert_eq!(next_sector(Some(3), yaw(9)), 9, "a turn around");
    assert_eq!(next_sector(None, 2047), 0);
}

/// Without a heading the key is the squared distance's order; with one, a chunk ahead
/// comes before one at the same distance behind or at the side, the player's chunk first.
#[test]
fn chunks_ahead_rank_first() {
    let none = View::NONE;
    assert!(rank([0, 0, 0], none) < rank([1, 0, 0], none));
    assert!(rank([2, 0, 0], none) < rank([2, 1, 0], none));
    assert_eq!(rank([3, 0, 0], none), rank([0, 0, -3], none));
    // Sector 0 faces -Z (yaw 0, as `game_sim`'s movement).
    let north = View::new(Some(0), 50);
    let (ahead, behind, side) = ([0, 0, -4], [0, 0, 4], [4, 0, 0]);
    assert!(rank(ahead, north) < rank(side, north));
    assert_eq!(
        rank(side, north),
        rank(behind, north),
        "no bonus at a right angle"
    );
    assert_eq!(rank(behind, north), rank(behind, none));
    // Straight ahead at half strength: as if half as far (4 chunks rank as 2).
    let close = rank([0, 0, -2], none);
    assert!(
        rank(ahead, north).abs_diff(close) < close / 1000,
        "{}",
        rank(ahead, north)
    );
    assert_eq!(rank([0, 0, 0], north), 0);
    // Sector 4 faces -X (a quarter turn counter-clockwise seen from above).
    let west = View::new(Some(4), 50);
    assert!(rank([-4, 0, 0], west) < rank([0, 0, -4], west));
    // No bonus or no sector: the plain order, one shared table.
    assert_eq!(View::new(Some(3), 0), View::NONE);
    assert_eq!(View::new(None, 50), View::NONE);
    assert_eq!(View::new(Some(17), 200), View::new(Some(1), MAX_VIEW_BONUS));
}

/// Every sector's table holds the cylinder's offsets, each once (the order changes, never
/// the set: nothing behind is dropped), sorted by its key; building again gives the same
/// table (deterministic).
#[test]
fn view_tables_reorder_the_same_offsets() {
    let interest = Interest::new(9, 3).unwrap();
    let mut plain: Vec<Offset> = build(interest, View::NONE);
    plain.sort_unstable();
    for sector in 0..SECTORS {
        let view = View::new(Some(sector), 50);
        let table = build(interest, view);
        assert_eq!(table, build(interest, view), "deterministic");
        let key = |o: &Offset| {
            let o = o.map(i64::from);
            (rank(o, view), o[0] * o[0] + o[1] * o[1] + o[2] * o[2], o)
        };
        assert!(table.is_sorted_by_key(key), "sector {sector}");
        let mut set = table.clone();
        set.sort_unstable();
        assert_eq!(set, plain, "sector {sector}");
        assert_eq!(table.first(), Some(&[0, 0, 0]));
    }
}

/// The view tables' hard caps: one build per tick, then `None` (the caller keeps its
/// order) until the next tick; a cached table needs no budget; the memory cap evicts the
/// least recently used table nobody holds, and refuses when all are held. The plain
/// order is always answered.
#[test]
fn view_tables_build_within_their_caps() {
    let interest = Interest::new(6, 2).unwrap();
    let size = Order::plain(interest).entries() * size_of::<Offset>();
    let mut tables = ViewTables::with_caps(usize::MAX, 2 * size);
    let view = |sector| View::new(Some(sector), 50);
    let a = tables.get(interest, view(0)).unwrap();
    assert_eq!(tables.get(interest, view(1)), None, "one build per tick");
    assert_eq!(tables.refused, 1);
    assert!(
        tables.get(interest, view(0)).unwrap().same_table(&a),
        "cached"
    );
    assert!(tables.get(interest, View::NONE).is_some(), "plain: always");

    tables.begin_tick();
    let b = tables.get(interest, view(1)).unwrap();
    assert_eq!(tables.bytes(), 2 * size);
    // Full and both held: refused, nothing evicted.
    tables.begin_tick();
    assert_eq!(tables.get(interest, view(2)), None);
    assert_eq!(tables.bytes(), 2 * size);
    // `a` released: it goes (the least recently used unused one), `b` stays.
    drop(a);
    tables.begin_tick();
    assert!(tables.get(interest, view(2)).is_some());
    assert_eq!(tables.bytes(), 2 * size);
    assert!(tables.get(interest, view(1)).unwrap().same_table(&b));
    assert_eq!(tables.builds, 3);
    assert!(
        ViewTables::with_caps(9, usize::MAX).max_builds <= MAX_VIEW_TABLE_BUILDS_PER_TICK,
        "a cap never exceeds the code ceiling"
    );
}
