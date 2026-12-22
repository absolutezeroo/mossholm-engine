//! The grower (forests stage G1): one kit and one seed give one program byte for byte, every
//! program it grows passes the decoder's checks and stays inside the kit's bounds.

use proptest::prelude::*;

use super::*;
use crate::worldgen::programs::{decode_program, encode_program};

const KIT: GrowthKit = GrowthKit {
    signals: 120,
    energy: 24,
    up: 6,
    side: 3,
    follow: 8,
    fork: 8,
    lowest_side: 3,
    reach: 5,
    height: 14,
    narrow: false,
    roots: None,
};

#[test]
fn one_seed_grows_one_program_byte_for_byte() {
    let text = |seed| encode_program(&grow_program(&KIT, seed)).unwrap();
    assert_eq!(text(7), text(7));
    assert_ne!(text(7), text(8), "another seed, another shape");
    // It grows something: a stem and branches.
    let cells = grow_program(&KIT, 7);
    assert!(cells.len() > 20, "{} cells", cells.len());
    assert!(
        cells
            .iter()
            .any(|cell| cell.pos[0] != 0 || cell.pos[2] != 0)
    );
}

#[test]
fn a_kit_bounds_its_growth() {
    for seed in 0..32 {
        let cells = grow_program(&KIT, seed);
        for cell in &cells {
            assert!(cell.pos[1] >= 0 && cell.pos[1] <= 14, "{cell:?}");
            assert!(cell.pos[0].abs() <= 5 && cell.pos[2].abs() <= 5, "{cell:?}");
        }
        // Nothing sideways below the lowest side: the first three cells are the stem.
        assert!(
            cells
                .iter()
                .filter(|cell| cell.pos[1] < 3)
                .all(|cell| cell.pos[0] == 0 && cell.pos[2] == 0)
        );
    }
    // No signal, no growth; no upward weight and no side below 3: the origin alone.
    assert_eq!(grow_program(&GrowthKit { signals: 0, ..KIT }, 1).len(), 1);
    assert_eq!(grow_program(&GrowthKit { up: 0, ..KIT }, 1).len(), 1);
}

fn any_kit() -> impl Strategy<Value = GrowthKit> {
    (
        0u16..300,
        0u8..40,
        0u16..10,
        0u16..10,
        0u16..10,
        (0u16..32, 0u8..6),
        0u8..8,
        0u8..24,
    )
        .prop_map(
            |(signals, energy, up, side, follow, (fork, lowest_side), reach, height)| GrowthKit {
                signals,
                energy,
                up,
                side,
                follow,
                fork,
                lowest_side,
                reach,
                height,
                narrow: reach % 2 == 1,
                roots: None,
            },
        )
}

proptest! {
    /// Whatever the kit and seed, the grown cells form a program: its canonical text decodes
    /// (no revisit, no touching, balanced) to the same cells, within the kit's bounds.
    #[test]
    fn every_grown_program_passes_the_decoder(kit in any_kit(), seed in any::<u64>()) {
        let cells = grow_program(&kit, seed);
        let text = encode_program(&cells).unwrap();
        let decoded = decode_program(&text).unwrap();
        prop_assert_eq!(decoded.len(), cells.len());
        let mut a: Vec<_> = cells.iter().map(|cell| cell.pos).collect();
        let mut b: Vec<_> = decoded.iter().map(|cell| cell.pos).collect();
        a.sort_unstable();
        b.sort_unstable();
        prop_assert_eq!(a, b);
        for cell in &cells {
            prop_assert!(cell.pos[1] >= 0 && cell.pos[1] <= i16::from(kit.height));
        }
    }
}

/// A cone (forests stage F3): sideways reach shrinks from `reach` at the lowest side height to
/// none at the top, so the highest cells stay on the stem's column.
#[test]
fn a_narrow_kit_grows_a_cone() {
    let cone = GrowthKit {
        narrow: true,
        signals: 200,
        ..KIT
    };
    let mut widest = [0i16; 15];
    for seed in 0..16 {
        for cell in grow_program(&cone, seed) {
            let y = usize::try_from(cell.pos[1]).unwrap();
            let span = 14 - 3;
            let allowed = 5 * (14 - cell.pos[1]).clamp(0, span) / span;
            assert!(
                cell.pos[0].abs() <= allowed && cell.pos[2].abs() <= allowed,
                "{cell:?}"
            );
            widest[y] = widest[y].max(cell.pos[0].abs().max(cell.pos[2].abs()));
        }
    }
    assert_eq!(widest[14], 0);
    assert!(widest[4] > widest[12], "{widest:?}");
}

/// Roots leave the origin by different sides, reach the depth asked for and pass the decoder;
/// what grows above does not change.
#[test]
fn a_kit_with_roots_stands_on_them() {
    let roots = RootKit {
        count: (3, 4),
        spread: (1, 3),
        depth: 10,
    };
    let rooted = GrowthKit {
        roots: Some(roots),
        ..KIT
    };
    for seed in 0..64 {
        let cells = grow_program(&rooted, seed);
        decode_program(&encode_program(&cells).unwrap()).unwrap();
        let (below, above): (Vec<_>, Vec<_>) = cells
            .iter()
            .enumerate()
            .partition(|(i, _)| *i >= grow_program(&KIT, seed).len());
        assert_eq!(above.len(), grow_program(&KIT, seed).len());
        let tips = below.iter().filter(|(_, cell)| cell.pos[1] == -10).count();
        assert!(
            (3..=4).contains(&tips),
            "seed {seed}: {tips} roots reach down"
        );
        for (_, cell) in below {
            assert!(cell.pos[0].abs() <= 3 && cell.pos[2].abs() <= 3, "{cell:?}");
            assert!((-11..=0).contains(&cell.pos[1]), "{cell:?}");
        }
    }
}
