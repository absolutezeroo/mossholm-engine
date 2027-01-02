//! Worlds that are played keep what these numbers gave them: they never move. The expected ones come from a second
//! implementation, in Python.

use super::*;

#[test]
fn a_piece_draws_the_same_for_ever() {
    type Pinned = (u64, &'static str, (i32, i32), u64, u32, [(i32, i32); 4]);
    let pinned: [Pinned; 3] = [
        (
            42,
            "t:a",
            (0, 0),
            0xb8bc_62c7_ea12_e966,
            1,
            [(52, 51), (26, 5), (49, 6), (5, 36)],
        ),
        (
            42,
            "t:a",
            (-1, 3),
            0xd111_b90b_7429_9d5e,
            4,
            [(-46, 249), (-48, 218), (-59, 208), (-24, 247)],
        ),
        (
            7,
            "t:b",
            (-512, 511),
            0xe789_cb2b_281d_14aa,
            0,
            [
                (-32710, 32753),
                (-32746, 32756),
                (-32725, 32755),
                (-32713, 32761),
            ],
        ),
    ];
    for (seed, name, piece, own, first, places) in pinned {
        assert_eq!(piece_seed(seed, name, piece), own, "{name} {piece:?}");
        let mut draws = Draws::new(own);
        assert_eq!(draws.below(5), first, "{name} {piece:?}");
        assert_eq!(places.map(|_| draws.place_in(piece)), places);
    }
}

#[test]
fn one_piece_in_so_many_has_some() {
    let pieces = (-8..8).flat_map(|x| (-8..8).map(move |z| (x, z)));
    let has = |one_in| {
        move |&piece: &(i32, i32)| {
            let own = piece_seed(42, "t:a", piece);
            Draws::of_one_in(own, one_in).is_some()
        }
    };
    let some: Vec<(i32, i32)> = pieces.clone().filter(has(40)).collect();
    assert_eq!(some, [(-6, 6), (-1, 7), (1, -7), (5, -4)]);
    assert_eq!(pieces.clone().filter(has(1)).count(), 256);
    assert_eq!(pieces.filter(has(0)).count(), 256);
}

/// What comes beside a place is in its chunk column, so in its piece too.
#[test]
fn a_place_is_well_inside_its_piece() {
    for piece in [(0, 0), (-1, 0), (17, -300)] {
        let mut draws = Draws::new(piece_seed(1, "t:a", piece));
        for _ in 0..500 {
            let (x, z) = draws.place_in(piece);
            for (at, piece) in [(x, piece.0), (z, piece.1)] {
                assert_eq!(at.div_euclid(PIECE * SIDE), piece);
                let inside = at.rem_euclid(SIDE);
                assert!((PIECE_MARGIN..SIDE - PIECE_MARGIN).contains(&inside));
            }
        }
    }
}
