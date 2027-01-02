//! Who hears a call or one at work, and from how far.

use super::super::tests::{MORNING, Shipped, feet, field, shipped_and};
use super::*;
use crate::creatures::TickShare;

/// One that calls at once and for ever, and one that heeds it.
const CALLER: &str = r#"(body: "cow", calls: {"here": (reaches: 20), "alarm": ()},
    does: [(name: "wait", do: stand(s: 1000))], voice: [(call: "here", every_s: 0.5)])"#;
const HEARER: &str = r#"(body: "cow", gauges: {"calm": (max: 1000, start: 0)}, senses: (hears: 1), calls: {"here": ()},
    heeds: [(call: "here", of: one_of(["caller"]), gauge: "calm", adds: 1)],
    does: [(name: "wait", do: stand(s: 1000))])"#;

fn both(hearer: &str) -> Shipped {
    shipped_and(&[("caller.ron", CALLER), ("hearer.ron", hearer)])
}

/// What one of `hearer` came to, `x` blocks from one that called for ten seconds.
fn calm(hearer: &str, x: i32) -> i32 {
    let (shipped, world) = (both(hearer), field());
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "caller", 0, 0);
    let id = shipped.put(&mut creatures, &world, "hearer", x, 0);
    for _ in 0..10 * TICK_HZ {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    assert!(creatures.called.len() >= 5);
    let rules = &(shipped
        .kinds
        .get(shipped.kinds.named("hearer").unwrap())
        .unwrap())
    .rules;
    creatures
        .get(id)
        .unwrap()
        .mind
        .gauge(rules, 0, creatures.now)
}

#[test]
fn a_call_is_heard_as_far_as_it_reaches_by_who_heeds_it() {
    assert!(calm(HEARER, 18) >= 5_000);
    assert_eq!(calm(HEARER, 22), 0);
    let deaf = HEARER.replace("hears: 1", "hears: 0.5");
    assert!(calm(&deaf, 8) >= 5_000);
    assert_eq!(calm(&deaf, 12), 0);
    let asleep = HEARER.replace("do: stand", "do: sleep");
    assert!(calm(&asleep, 8) >= 5_000);
    assert_eq!(calm(&asleep, 12), 0);
    // Another call, or that of another kind.
    assert_eq!(
        calm(&HEARER.replace(r#"call: "here""#, r#"call: "alarm""#), 5),
        0
    );
    assert_eq!(
        calm(&HEARER.replace(r#"["caller"]"#, r#"["hearer"]"#), 5),
        0
    );
}

/// One that is not heeded is a noise like another: who hunts by ear comes.
#[test]
fn a_call_is_sensed_like_a_step() {
    let hunter = r#"(body: "wolf", senses: (hears: 1),
        does: [(name: "stalk", do: approach(who: one_of(["caller"]), stops: 2))])"#;
    let shipped = shipped_and(&[("caller.ron", CALLER), ("hunter.ron", hunter)]);
    let world = field();
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "caller", 0, 0);
    let id = shipped.put(&mut creatures, &world, "hunter", 16, 0);
    for _ in 0..30 * TICK_HZ {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    let far = apart(creatures.get(id).unwrap().state.pos, feet(0, 0, 0));
    assert!(far < 5.0, "{far}");
}

/// The same work in the same place is heard less and less; elsewhere, or later, as at first.
#[test]
fn one_gets_used_to_the_same_work() {
    let now = 100;
    let mut noise = Noise {
        last: now,
        from: None,
        times: 0,
        is_new: true,
    };
    let mut works = |x| {
        noise.comes_from(feet(x, 0, 0));
        noise.loud(24.0)
    };
    let (first, second) = (works(0), works(3));
    assert!((first - 24.0).abs() < 0.01 && second < first);
    for _ in 0..99 {
        works(0);
    }
    let last = works(0);
    assert!((last - 24.0 * NEVER_USED_TO).abs() < 0.01, "{last}");
    assert!((works(40) - 24.0).abs() < 0.01);
}

#[test]
fn work_is_forgotten_after_a_while() {
    let (shipped, world) = (both(HEARER), field());
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "hearer", 0, 0);
    creatures.hear_work(PlayerId::new(1).unwrap());
    for _ in 0..=SAME_FOR {
        assert_eq!(creatures.noisy.len(), 1);
        creatures.meet(Vec::new(), &shipped.kinds);
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    creatures.meet(Vec::new(), &shipped.kinds);
    assert!(creatures.noisy.is_empty());
}

/// Those that heard the call "here" of `caller` made now; the clock goes on by a second.
fn call_once(creatures: &mut Creatures, kinds: &Kinds, caller: CreatureId) -> BTreeSet<CreatureId> {
    creatures.now += u64::from(TICK_HZ);
    let kind = kinds.get(creatures.get(caller).unwrap().kind).unwrap();
    // A kind has its calls in the order of their names, not in that of its file.
    let here = (kind.rules.calls.iter()).position(|call| call.name.as_str() == "here");
    let calls = Calls {
        id: caller,
        call: here.unwrap(),
        about: None,
    };
    creatures.make_calls(vec![calls], kinds);
    let now = creatures.now;
    (creatures.all.iter())
        .filter(|(_, creature)| creature.heard == Some(now))
        .map(|(&id, _)| id)
        .collect()
}

/// More as near as each other than one call is heard by: whichever came first, none is left out twice in a row.
#[test]
fn in_a_crowd_all_hear_in_turn() {
    let (shipped, world) = (both(HEARER), field());
    let mut cells: Vec<(i32, i32)> = (-8..=8)
        .flat_map(|x| (-8..=8).map(move |z| (x, z)))
        .filter(|(x, z)| (26..60).contains(&(x * x + z * z)))
        .take(96)
        .collect();
    assert_eq!(cells.len(), 96);
    for _ in 0..2 {
        cells.reverse();
        let mut creatures = Creatures::default();
        let caller = shipped.put(&mut creatures, &world, "caller", 0, 0);
        let crowd: Vec<_> = (cells.iter())
            .map(|&(x, z)| shipped.put(&mut creatures, &world, "hearer", x, z))
            .collect();
        let mut before: BTreeSet<_> = crowd.iter().copied().collect();
        for call in 0..20 {
            let hear = call_once(&mut creatures, &shipped.kinds, caller);
            assert_eq!(hear.len(), MOST_HEARERS, "call {call}");
            let twice: Vec<_> = (crowd.iter())
                .filter(|id| !before.contains(id) && !hear.contains(id))
                .collect();
            assert!(twice.is_empty(), "call {call}: {twice:?} left out again");
            before = hear;
        }
    }
}

/// Those farther off, in a chunk that is looked at first and with the first numbers, do not take the place of
/// those beside the caller.
#[test]
fn in_a_crowd_the_nearest_hear() {
    let (shipped, world) = (both(HEARER), field());
    let mut creatures = Creatures::default();
    let far: Vec<_> = (0..10)
        .map(|z| shipped.put(&mut creatures, &world, "hearer", -17, z - 5))
        .collect();
    let caller = shipped.put(&mut creatures, &world, "caller", 0, 0);
    let near: BTreeSet<_> = (0..64)
        .map(|at| shipped.put(&mut creatures, &world, "hearer", at % 8 - 4, at / 8 - 4))
        .collect();
    for _ in 0..3 {
        let hear = call_once(&mut creatures, &shipped.kinds, caller);
        assert_eq!(hear, near);
        assert!(far.iter().all(|id| !hear.contains(id)));
    }
}
