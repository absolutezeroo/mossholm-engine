use std::collections::BTreeSet;

use proptest::prelude::*;

use super::*;

fn seen(observer: u32, target: u32, visible: bool) -> SeenChange<u32> {
    SeenChange {
        observer,
        target,
        visible,
    }
}

#[test]
fn an_observer_with_room_takes_a_candidate_at_once_and_a_full_one_waits() {
    let mut cap = VisibleCap::new(1, 0);
    let (mut out, mut full) = (Vec::new(), Vec::new());
    cap.candidate_gained(1, 2, &mut out, &mut full);
    assert_eq!(out, vec![seen(1, 2, true), seen(2, 1, true)]);
    assert!(full.is_empty());
    out.clear();
    cap.candidate_gained(1, 3, &mut out, &mut full);
    // 1 is full (it receives 2): only 3 receives 1.
    assert_eq!(out, vec![seen(3, 1, true)]);
    assert_eq!(full, vec![1]);
    assert!(cap.sees(1, 2) && !cap.sees(1, 3) && cap.sees(3, 1));
    assert_eq!(cap.received(), 3);
}

#[test]
fn a_recompute_takes_the_nearest_and_the_margin_keeps_a_selected_one() {
    let mut cap = VisibleCap::new(2, 8);
    let (mut out, mut full) = (Vec::new(), Vec::new());
    for target in [2, 3, 4] {
        cap.candidate_gained(1, target, &mut out, &mut full);
    }
    assert!(cap.sees(1, 2) && cap.sees(1, 3) && !cap.sees(1, 4));
    // 4 is nearer than 3, but by less than the margin: nothing swaps.
    out.clear();
    cap.recompute(1, &[(2, 10), (3, 30), (4, 25)], &mut out);
    assert!(out.is_empty(), "{out:?}");
    // Nearer by more than the margin: 4 replaces 3.
    cap.recompute(1, &[(2, 10), (3, 30), (4, 20)], &mut out);
    assert_eq!(out, vec![seen(1, 3, false), seen(1, 4, true)]);
    assert_eq!(cap.count(1), 2);
}

#[test]
fn a_lost_candidate_is_dropped_and_frees_its_observers() {
    let mut cap = VisibleCap::new(4, 0);
    let (mut out, mut full) = (Vec::new(), Vec::new());
    cap.candidate_gained(1, 2, &mut out, &mut full);
    out.clear();
    let mut freed = Vec::new();
    cap.candidate_lost(1, 2, &mut out, &mut freed);
    assert_eq!(out, vec![seen(1, 2, false), seen(2, 1, false)]);
    assert_eq!(freed, vec![1, 2]);
    assert_eq!(cap.received(), 0);
}

#[test]
fn a_removed_player_is_forgotten_both_ways() {
    let mut cap = VisibleCap::new(4, 0);
    let (mut out, mut full) = (Vec::new(), Vec::new());
    cap.candidate_gained(1, 2, &mut out, &mut full);
    cap.candidate_gained(1, 3, &mut out, &mut full);
    let mut freed = Vec::new();
    cap.remove(1, &mut freed);
    assert_eq!(freed, vec![2, 3]);
    assert!(!cap.sees(2, 1) && !cap.sees(1, 2));
    assert_eq!(cap.received(), 0);
}

#[derive(Clone, Debug)]
enum Op {
    Gain(u32, u32),
    Lose(u32, u32),
    Remove(u32),
    Recompute(u32),
}

fn op() -> impl Strategy<Value = Op> {
    let key = 0u32..7;
    prop_oneof![
        4 => (key.clone(), key.clone()).prop_map(|(a, b)| Op::Gain(a, b)),
        2 => (key.clone(), key.clone()).prop_map(|(a, b)| Op::Lose(a, b)),
        1 => key.clone().prop_map(Op::Remove),
        3 => key.prop_map(Op::Recompute),
    ]
}

fn pair(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

proptest! {
    #[test]
    fn the_cap_keeps_its_rules_through_any_sequence(
        max in 1usize..4,
        margin in 0u32..20,
        distances in prop::collection::vec(0u32..100, 49),
        ops in prop::collection::vec(op(), 1..80),
    ) {
        // A symmetric distance per pair.
        let distance = |a: u32, b: u32| {
            let (lo, hi) = pair(a, b);
            distances[(lo * 7 + hi) as usize]
        };
        let mut cap = VisibleCap::new(max, margin);
        let mut candidates: BTreeSet<(u32, u32)> = BTreeSet::new();
        for op in &ops {
            let before: BTreeSet<(u32, u32)> = (0..7)
                .flat_map(|o| (0..7).map(move |t| (o, t)))
                .filter(|&(o, t)| cap.sees(o, t))
                .collect();
            let mut out = Vec::new();
            let (mut full, mut freed) = (Vec::new(), Vec::new());
            match *op {
                Op::Gain(a, b) if a != b && !candidates.contains(&pair(a, b)) => {
                    candidates.insert(pair(a, b));
                    cap.candidate_gained(a, b, &mut out, &mut full);
                }
                Op::Lose(a, b) if candidates.remove(&pair(a, b)) => {
                    cap.candidate_lost(a, b, &mut out, &mut freed);
                }
                Op::Remove(k) => {
                    candidates.retain(|&(a, b)| a != k && b != k);
                    cap.remove(k, &mut freed);
                    // A removal reports nothing; its pairs are simply gone.
                    let gone: Vec<_> = before.iter().filter(|&&(o, t)| o == k || t == k).collect();
                    for &(o, t) in gone {
                        prop_assert!(!cap.sees(o, t));
                    }
                }
                Op::Recompute(o) => {
                    let list: Vec<(u32, u32)> = candidates
                        .iter()
                        .filter_map(|&(a, b)| {
                            if a == o { Some(b) } else if b == o { Some(a) } else { None }
                        })
                        .map(|t| (t, distance(o, t)))
                        .collect();
                    // The expected choice, from the selection before.
                    let mut ranked: Vec<(u32, u32)> = list
                        .iter()
                        .map(|&(t, d)| (if cap.sees(o, t) { d.saturating_sub(margin) } else { d }, t))
                        .collect();
                    ranked.sort_unstable();
                    let expected: BTreeSet<u32> = ranked.iter().take(max).map(|&(_, t)| t).collect();
                    cap.recompute(o, &list, &mut out);
                    let got: BTreeSet<u32> = (0..7).filter(|&t| cap.sees(o, t)).collect();
                    prop_assert_eq!(got.len(), list.len().min(max));
                    prop_assert_eq!(got, expected);
                }
                _ => {}
            }
            // Rules: a selection within the candidates and the cap; the total counter.
            let mut total = 0;
            for o in 0..7 {
                let count = cap.count(o);
                prop_assert!(count <= max);
                total += count;
                for t in 0..7 {
                    if cap.sees(o, t) {
                        prop_assert!(candidates.contains(&pair(o, t)), "selected but no candidate");
                    }
                }
            }
            prop_assert_eq!(cap.received(), total);
            // Reported changes (removals report none) are exactly the difference.
            if !matches!(op, Op::Remove(_)) {
                let after: BTreeSet<(u32, u32)> = (0..7)
                    .flat_map(|o| (0..7).map(move |t| (o, t)))
                    .filter(|&(o, t)| cap.sees(o, t))
                    .collect();
                let reported: BTreeSet<(u32, u32)> =
                    out.iter().map(|c| (c.observer, c.target)).collect();
                prop_assert_eq!(reported.len(), out.len(), "a change reported twice");
                let diff: BTreeSet<(u32, u32)> = before.symmetric_difference(&after).copied().collect();
                prop_assert_eq!(reported, diff);
                for change in &out {
                    prop_assert_eq!(change.visible, after.contains(&(change.observer, change.target)));
                }
            }
        }
    }
}
