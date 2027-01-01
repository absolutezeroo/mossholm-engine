//! The scenes, small: that they are what they say, and that what is counted is what happened. No time is judged
//! here: it is the machine's.

use std::collections::BTreeSet;

use super::super::tests::first_day;
use super::*;
use crate::creatures::tests::{Shipped, shipped, shipped_and};

fn played(content: &Shipped, kind: &str, count: u32, scene: Scene) -> CreatureLoadReport {
    let load = CreatureLoad {
        kinds: vec![(kind.to_owned(), count)],
        floor: None,
        scene,
        seconds: 8.0,
    };
    of(content, &load).unwrap()
}

fn of(content: &Shipped, load: &CreatureLoad) -> Result<CreatureLoadReport, CreatureLabError> {
    let day = first_day();
    let land = (&content.blocks, &content.bodies);
    let days = (day.anchor(), Daylight::DEFAULT);
    measure(&content.kinds, land, days, load)
}

fn line(report: &CreatureLoadReport, what: &str) -> f32 {
    let line = report.lines.iter().find(|line| line.what == what);
    line.unwrap_or_else(|| panic!("no `{what}` in {}", report.to_text()))
        .median()
}

#[test]
fn as_many_are_put_as_asked_and_in_the_field() {
    let half = 16 * 8;
    for count in [1, 49, 50, 51, 1000, MOST] {
        for scene in [Scene::Scattered, Scene::Packed, Scene::Panic, Scene::Farm] {
            let (at, comes) = places(scene, count);
            assert_eq!(at.len(), count as usize, "{scene:?}");
            let inside = |(x, z): &(i32, i32)| x.abs() < half && z.abs() < half;
            assert!(at.iter().all(inside) && inside(&comes), "{scene:?} {count}");
            let apart: BTreeSet<_> = at.iter().collect();
            if count <= 1000 {
                assert_eq!(apart.len(), at.len(), "{scene:?} {count}");
            }
        }
    }
    for scene in Scene::ALL {
        assert_eq!(Scene::named(scene.name()), Some(scene));
    }
}

#[test]
fn a_herd_is_measured_in_each_run() {
    let report = played(&shipped(), "cow", 30, Scene::Packed);
    let text = report.to_text();
    assert!(
        report.lines.iter().all(|line| line.runs.len() == RUNS),
        "{text}"
    );
    assert!(line(&report, "a tick, 99 % within (ms)") > 0.0, "{text}");
    // Far under what a tick may do: none waits its turn.
    assert_eq!(
        line(&report, "a mind is late, at most (ticks)"),
        0.0,
        "{text}"
    );
    assert!(line(&report, "bodies to move in a tick, at most") <= 30.0);
}

/// What each eats lies at its feet: all of it is counted, and no more than was there. Who eats nothing of the ground
/// finds nothing.
#[test]
fn a_farm_is_eaten() {
    let content = shipped();
    let report = played(&content, "cow", 30, Scene::Farm);
    let text = report.to_text();
    let eaten = line(&report, "eaten in all");
    assert!((20.0..=120.0).contains(&eaten), "{text}");
    assert!(line(&report, "eaten in a tick, at most") >= 1.0, "{text}");
    let kittens = played(&content, "lynx_kitten", 5, Scene::Farm);
    assert_eq!(line(&kittens, "eaten in all"), 0.0);
}

/// Two groups, one of them run into: those of the other hear of it from the first.
#[test]
fn a_fright_goes_round() {
    let content = shipped();
    let report = played(&content, "doe", 100, Scene::Panic);
    let text = report.to_text();
    assert!(line(&report, "heard a call they heed (%)") > 50.0, "{text}");
    assert!(line(&report, "ran at once, at most") > 25.0, "{text}");
    // The same without a player: calm.
    let calm = shipped_and(&[(
        "still.ron",
        r#"(body: "cow", does: [(name: "stand", do: stand(s: 100))])"#,
    )]);
    let report = played(&calm, "still", 100, Scene::Panic);
    let text = report.to_text();
    assert_eq!(line(&report, "heard a call they heed (%)"), 0.0, "{text}");
    assert_eq!(line(&report, "the last ran after (s)"), 0.0, "{text}");
}

/// More than may begin in a tick: all are answered, and those that began later waited longer.
#[test]
fn in_the_maze_all_have_an_answer() {
    let report = played(&shipped(), "cow", 40, Scene::Maze);
    let text = report.to_text();
    assert_eq!(line(&report, "ways looked for"), 40.0, "{text}");
    let whole = line(&report, "ways found whole");
    let told = whole + line(&report, "ways found in part") + line(&report, "no way there");
    assert_eq!(told, 40.0, "{text}");
    assert!(whole > 0.0, "{text}");
    let begins = CreatureLimits::default().ways_per_tick;
    let waits = line(&report, "waits for a way, at most (ticks)");
    assert!(waits >= (40 / begins) as f32, "{text}");
}

/// Every cell of the maze is come to from its corner, and none from outside.
#[test]
fn the_maze_is_one_and_closed() {
    let content = shipped();
    let mut world = field(content.stone());
    build_maze(&mut world, content.stone());
    let free = |x: i32, z: i32| world.block(BlockPos::new(x, 0, z)) == Some(BlockId::AIR);
    let (low, high) = (-HALF_MAZE * CELL, HALF_MAZE * CELL);
    let first = (low + 1, low + 1);
    let (mut seen, mut next) = (BTreeSet::from([first]), vec![first]);
    while let Some((x, z)) = next.pop() {
        for at in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
            if free(at.0, at.1) && seen.insert(at) {
                assert!(
                    (low..high).contains(&at.0) && (low..high).contains(&at.1),
                    "{at:?}"
                );
                next.push(at);
            }
        }
    }
    for (x, z) in (-HALF_MAZE..HALF_MAZE).flat_map(|x| (-HALF_MAZE..HALF_MAZE).map(move |z| (x, z)))
    {
        assert!(seen.contains(&(x * CELL + 2, z * CELL + 2)), "({x}, {z})");
    }
}

/// One thread has them one after the other: the second waits for the first.
#[test]
fn a_thread_does_one_search_at_a_time() {
    let mut searches = Searches::new(CreatureLimits::default());
    assert_eq!(searches.free.len(), 1);
    let content = shipped();
    let world = field(content.stone());
    let land = content.land(&world);
    let kind = content
        .kinds
        .get(content.kinds.named("cow").unwrap())
        .unwrap();
    let body = land.bodies.of(Some(&kind.body_in(Default::default())));
    let stands = |x| floor_near(land, kind, BlockPos::new(x, 0, 0)).unwrap();
    let asked = Asked {
        number: 0,
        from: stands(0),
        goal: Goal::Near {
            at: stands(20),
            near: game_voxel::SUB_BLOCK_UNITS,
        },
    };
    for id in 0..2 {
        searches.begin((3, 1), (CreatureId(id), asked), (body, kind), land);
    }
    let [first, second] = &searches.under_way[..] else {
        panic!("two are under way");
    };
    assert!(when(3) < first.done && first.done < second.done);
    assert!((second.done - first.done - searches.told.took[1]).abs() < 1e-6);
    assert!(searches.answers(3).is_empty(), "never in its own tick");
    let late = 1_000_000;
    assert_eq!(searches.answers(late).len(), 2);
    assert_eq!(searches.told.waited, [(late - 1) as f64; 2]);
}

#[test]
fn what_cannot_be_measured_is_refused() {
    let content = shipped();
    let good = CreatureLoad {
        kinds: vec![("cow".to_owned(), 1)],
        floor: None,
        scene: Scene::Packed,
        seconds: 1.0,
    };
    for seconds in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let load = CreatureLoad {
            seconds,
            ..good.clone()
        };
        assert!(matches!(
            of(&content, &load),
            Err(CreatureLabError::Seconds(_))
        ));
    }
    let load = CreatureLoad {
        kinds: vec![("cow".to_owned(), MOST + 1)],
        ..good
    };
    assert_eq!(
        of(&content, &load),
        Err(CreatureLabError::Many(MOST + 1, MOST))
    );
}
