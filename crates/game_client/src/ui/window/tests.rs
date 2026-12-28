//! Which rows are built, without any interface.

use super::*;

/// A list whose rows are `pitches` high.
fn of(pitches: &[f64]) -> Pitches {
    let mut list = Pitches::new(pitches.len(), None);
    for (row, pitch) in pitches.iter().enumerate() {
        list.set(row, Some(*pitch));
    }
    list
}

/// Heights without order: 40 to 160.
fn uneven(count: usize) -> Pitches {
    let pitches: Vec<f64> = (0..count)
        .map(|row| 40.0 + f64::from(u32::try_from(row * 7919 % 121).unwrap()))
        .collect();
    of(&pitches)
}

#[test]
fn an_empty_list_and_a_short_one() {
    assert!(rows(&of(&[]), 0.0, 500.0, &[3]).is_empty());
    assert_eq!(rows(&of(&[50.0]), 0.0, 500.0, &[]), BTreeSet::from([0]));
    assert_eq!(rows(&of(&[50.0; 5]), 900.0, 500.0, &[9]).len(), 5);
    assert_eq!(of(&[]).at(10.0), 0);
    assert_eq!(of(&[]).top(4), 0.0);
}

/// Wherever it is scrolled, what is in sight and as far again on each side is built, with both ends.
#[test]
fn what_is_in_sight_is_always_built() {
    let list = uneven(1_000);
    let (whole, sight) = (list.top(1_000), 600.0);
    let mut from = 0.0;
    while from < whole + 5_000.0 {
        let built = rows(&list, from, sight, &[]);
        let seen = from.min(whole - sight);
        for row in 0..1_000 {
            let (top, bottom) = (list.top(row), list.top(row + 1));
            if bottom > seen - sight && top < seen + sight * 2.0 {
                assert!(built.contains(&row), "{row} seen from {from}");
            }
        }
        for end in [0, 1, 998, 999] {
            assert!(built.contains(&end));
        }
        assert!(built.len() <= 60, "{} from {from}", built.len());
        from += 7_321.0;
    }
}

#[test]
fn a_pin_brings_those_beside_it() {
    let built = rows(&uneven(1_000), 0.0, 600.0, &[500, 997]);
    for row in (492..=508).chain(989..1_000) {
        assert!(built.contains(&row), "{row}");
    }
    assert!(!built.contains(&491) && !built.contains(&509));
}

/// Rows without height do not bring the whole list.
#[test]
fn never_more_than_so_many() {
    for list in [of(&vec![0.0; 10_000]), of(&vec![1.0; 10_000])] {
        for from in [0.0, 5_000.0, 1e9] {
            let built = rows(&list, from, 2_000.0, &[3_000, 7_000]);
            assert!(built.len() <= 134, "{}", built.len());
            assert!(rows(&list, from, 2_000.0, &[3_000]).len() <= 128);
        }
    }
}

#[test]
fn a_row_never_measured_counts_as_the_mean() {
    let mut list = Pitches::new(100, Some(50.0));
    assert_eq!(list.top(100), 5_000.0);
    list.set(0, Some(100.0));
    list.set(1, Some(200.0));
    assert_eq!(
        list.top(3),
        350.0,
        "the guess holds until it is told to change"
    );
    list.learn();
    assert_eq!(list.guess(), 150.0);
    assert_eq!(list.top(3), 450.0);
    list.set(2, Some(150.5));
    list.learn();
    assert_eq!(list.guess(), 150.0, "about the same: nothing moves");
}

#[test]
fn a_place_gives_its_row_and_back() {
    let list = uneven(200);
    for row in 0..200 {
        assert_eq!(list.at(list.top(row)), row);
        assert_eq!(list.at(list.top(row + 1) - 0.5), row);
    }
    assert_eq!(list.at(-10.0), 0);
    assert_eq!(list.at(1e9), 199);
}

#[test]
fn past_its_ends_a_list_is_seen_from_them() {
    let list = of(&[100.0; 50]);
    let seen = [-30.0, 70.0, 4_600.0, 1e7].map(|from| list.seen(from, 500.0));
    assert_eq!(seen, [0.0, 70.0, 4_500.0, 4_500.0]);
    assert_eq!(list.seen(10.0, 9_000.0), 0.0, "all of it is seen");
}

#[test]
fn a_page_is_what_is_seen_and_at_least_a_row() {
    let list = of(&[100.0; 50]);
    assert_eq!(list.page(10, 500.0, true), 14);
    assert_eq!(list.page(10, 500.0, false), 6);
    assert_eq!(list.page(10, 20.0, true), 11);
    assert_eq!(list.page(10, 20.0, false), 9);
    assert_eq!(
        (list.page(48, 500.0, true), list.page(1, 500.0, false)),
        (49, 0)
    );
    assert_eq!(
        (list.page(49, 500.0, true), list.page(0, 500.0, false)),
        (49, 0)
    );
}
