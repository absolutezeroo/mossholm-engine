//! How one swims: up and down through a fluid, never out of it, and in and out of it by its banks.

use super::*;

/// The game's still water, whole: a fluid is named by its state.
const WATER: &str = "mossholm_survival:water[fluid_falling=false,fluid_level=0]";
/// How deep the pools are, in blocks.
const DEEP: i32 = 10;

/// A body of the game's trout, that lives between one and four blocks deep, with the deeds of `does`.
fn fish(does: &str) -> Shipped {
    of_body("trout", "deep: (1, 4)", does)
}

fn of_body(body: &str, ways: &str, does: &str) -> Shipped {
    let file = format!(
        r#"(body: "{body}", ways: (fluids: lives, {ways}), senses: (sees: (range: 16, angle: 360)), does: [{does}])"#
    );
    shipped_and(&[("one.ron", &file[..])])
}

/// The field under [`DEEP`] blocks of water, but for what is west of `x`, which is as high as the ground beside a pool.
fn pool(shipped: &Shipped, x: i32) -> VoxelWorld {
    let water = shipped.blocks.id_of(WATER).unwrap();
    let mut world = field();
    for (at, z) in (-40..40).flat_map(|x| (-40..40).map(move |z| (x, z))) {
        for y in 0..DEEP {
            let cell = BlockPos::new(at, y, z);
            if at < x {
                world.set_block(cell, shipped.stone());
            } else {
                world.set_fluid(cell, water);
            }
        }
    }
    world
}

/// One that is in the middle of its pool, its feet at `y`.
fn afloat(shipped: &Shipped, world: VoxelWorld, y: i32) -> Game<'_> {
    let mut game = Game::new(shipped, world, feet(0, y, 0));
    game.state.movement.on_ground = false;
    game
}

/// How deep its feet are, in units.
fn depth(game: &Game<'_>) -> i32 {
    // The surface of a whole fluid is a little under the top of its cell.
    let surface = game.shipped.blocks.id_of(WATER).unwrap();
    let surface = i32::from(game.shipped.blocks.fluid(surface).unwrap().surface()) * U / 16;
    (DEEP - 1) * U + surface - game.state.pos.y
}

const GOES: &str = r#"(name: "goes", do: go_to(blocks: ["dirt"], within: 12, pace: swim), then: [act(name: "graze", s: 1000)])"#;

/// Down to what is on the bottom, where it stays while it eats, off the ground.
#[test]
fn it_swims_down_to_what_it_wants_and_stays_there() {
    let shipped = fish(GOES);
    let mut world = pool(&shipped, -40);
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    for (x, z) in (3..8).flat_map(|x| (-6..6).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, -1, z), dirt);
    }
    let mut game = afloat(&shipped, world, 7);
    for _ in 0..40 * TICK_HZ {
        game.tick();
        assert!(!game.state.movement.on_ground, "{:?}", game.state);
    }
    assert!(game.shown.act.is_some(), "{:?}", game.state);
    assert!(game.state.pos.x > 2 * U, "{:?}", game.state);
    assert!((0..U).contains(&game.state.pos.y), "{:?}", game.state);
    assert_eq!(game.searches, 0, "no way is looked for");
}

/// Sent to a place behind a wall that is lower than the water is deep, it goes over it.
#[test]
fn it_goes_over_what_stands_in_its_way() {
    let shipped = fish(ROAM);
    let mut world = pool(&shipped, -40);
    for y in 0..5 {
        across(&mut world, (4, 1), y, shipped.stone());
    }
    let mut game = afloat(&shipped, world, 3);
    game.mind.rests = vec![u64::MAX];
    let to = feet(9, 3, 0);
    game.mind.doing = Some(Doing {
        deed: 0,
        step: 0,
        about: None,
        since: 0,
        until: 10_000,
        act: Act::Goes {
            to,
            seeks: false,
            pace: Pace::Swim,
        },
    });
    for _ in 0..30 * TICK_HZ {
        game.tick();
        if !game.goes() {
            break;
        }
    }
    let at = game.state.pos;
    assert!(!game.goes() && apart(at, to) < 1.0, "{:?}", game.state);
}

/// Wherever it goes, and at rest, it is in the fluid and off its bottom, neither higher nor deeper than its file says.
#[test]
fn it_never_leaves_the_fluid() {
    let shipped = fish(
        r#"(name: "roam", do: wander(within: 12, pace: swim)), (name: "dash", do: wander(within: 12, pace: swim_fast)),
           (name: "hover", do: stand(s: (1, 3)))"#,
    );
    let mut game = afloat(&shipped, pool(&shipped, -10), 7);
    let (mut least, mut most, mut far) = (i32::MAX, i32::MIN, 0.0_f32);
    for _ in 0..180 * TICK_HZ {
        game.tick();
        assert!(!game.state.movement.on_ground, "{:?}", game.state);
        (least, most) = (least.min(depth(&game)), most.max(depth(&game)));
        far = far.max(apart(game.state.pos, feet(0, 7, 0)));
    }
    assert!(least > U / 2, "{least}");
    assert!(most < 5 * U, "{most}");
    assert!(most - least > U, "it goes up and down: {least} to {most}");
    assert!(far > 6.0, "{far}");
}

/// Beside the bank it finds no way on towards the land: it goes along it, and never leaps out.
#[test]
fn it_flees_through_the_fluid_alone() {
    let shipped = fish(
        r#"(name: "flee", when: knows(who: player, within: 9), do: flee(from: player, to: 12, pace: swim_fast)),
           (name: "wait", rank: -1, do: stand(s: 1))"#,
    );
    let mut game = afloat(&shipped, pool(&shipped, -4), 7);
    game.near = vec![player(feet(4, 7, 0))];
    for _ in 0..20 * TICK_HZ {
        game.tick();
        assert!(depth(&game) > 0, "{:?}", game.state);
    }
    let far = apart(game.state.pos, feet(4, 7, 0));
    assert!(far >= 9.0, "{far}");
}

/// One that breathes comes up before it has no breath left, its eyes out of the fluid, and goes down again.
#[test]
fn it_comes_up_to_breathe() {
    let file = r#"(body: "otter", ways: (fluids: lives, deep: (0.32, 6)), gauges: {
            "breath": (max: 100, changes: [(each_s: -5, when: breathless), (each_s: 60, when: not(breathless))]),
        }, does: [
            (name: "breathe", rank: 5, when: gauge(name: "breath", under: 50),
                do: go_to(blocks: ["water"], within: 6, pace: swim_fast), then: [stand(s: 2)]),
            (name: "dive", do: go_to(blocks: ["stone"], within: 9, pace: swim), then: [act(name: "graze", s: 4)]),
        ])"#;
    let shipped = shipped_and(&[("one.ron", file)]);
    let mut game = afloat(&shipped, pool(&shipped, -40), 5);
    let (mut most, mut breaths, mut was) = (0, 0, i32::MAX);
    for _ in 0..180 * TICK_HZ {
        game.tick();
        let breath = game.gauge(0);
        assert!(breath > 0, "{:?}", game.state);
        most = most.max(depth(&game));
        breaths += usize::from(breath == 100_000 && was < 100_000);
        was = breath;
    }
    assert!(breaths >= 3, "{breaths}");
    assert!(most > 7 * U, "{most}");
}

/// From the water onto the bank and back, by its own legs.
#[test]
fn it_goes_ashore_and_back() {
    let shipped = of_body(
        "otter",
        "deep: (0.32, 3)",
        r#"(name: "ashore", when: in_fluid, do: go_to(blocks: ["stone"], within: 12), then: [act(name: "rear", s: 2)]),
           (name: "launch", when: not(in_fluid), do: go_to(blocks: ["water"], within: 12), then: [stand(s: 2)])"#,
    );
    let mut game = afloat(&shipped, pool(&shipped, -4), 9);
    let (mut lands, mut is_ashore) = (0, false);
    for _ in 0..240 * TICK_HZ {
        game.tick();
        let on_ground = game.state.movement.on_ground;
        if on_ground && game.state.pos.y == DEEP * U && game.state.pos.x < -4 * U {
            lands += usize::from(!is_ashore);
            is_ashore = true;
        } else if !on_ground && depth(&game) > 0 {
            is_ashore = false;
        }
    }
    assert!(lands >= 2, "{lands}: {:?}", game.state);
}

/// Its feet over the water and its side still on the bank, it is not in yet: it goes on.
#[test]
fn at_the_edge_of_the_bank_it_is_not_in_yet() {
    let shipped = of_body(
        "otter",
        "deep: (0.32, 3)",
        r#"(name: "launch", do: go_to(blocks: ["water"], within: 12), then: [stand(s: 1000)])"#,
    );
    let edge = SubBlockPos {
        x: -4 * U + U / 20,
        ..feet(0, DEEP, 0)
    };
    let mut game = Game::new(&shipped, pool(&shipped, -4), edge);
    for _ in 0..20 * TICK_HZ {
        game.tick();
    }
    assert!(depth(&game) > 0, "{:?}", game.state);
}

/// Out of the water, it cannot swim: it throws itself about until it is back in it.
#[test]
fn one_left_on_the_ground_gets_back() {
    let shipped = fish(
        r#"(name: "flop", rank: 5, when: not(in_fluid), do: go_to(blocks: ["water"], within: 8, pace: run)),
           (name: "roam", do: wander(within: 9, pace: swim))"#,
    );
    let mut game = Game::new(&shipped, pool(&shipped, 4), feet(0, DEEP, 0));
    game.think();
    assert_eq!(game.does(), "flop");
    for _ in 0..60 * TICK_HZ {
        game.tick();
        if game.does() == "roam" && depth(&game) > U / 2 {
            return;
        }
    }
    panic!("{}: {:?}", game.does(), game.state);
}

/// It comes down on the water when it asks for it, floats there at its depth, and flies off again.
#[test]
fn a_bird_of_the_water_comes_down_on_it() {
    let shipped = of_body(
        "duck",
        "deep: 0.21, flies: 4, drops: 32",
        r#"(name: "alight", when: not(in_fluid), do: go_to(blocks: ["water"], within: 16, pace: fly), then: [act(name: "float", s: 1000)])"#,
    );
    let mut game = Game::new(&shipped, pool(&shipped, 6), feet(0, DEEP, 0));
    for _ in 0..90 * TICK_HZ {
        game.tick();
        if game.shown.act.is_some() {
            break;
        }
    }
    for _ in 0..5 * TICK_HZ {
        game.tick();
    }
    assert!(!game.state.movement.flying(), "{:?}", game.state);
    assert!(game.state.pos.x > 5 * U, "{:?}", game.state);
    let deep = depth(&game);
    assert!((0..U / 2).contains(&deep), "{deep}");

    let shipped = of_body(
        "duck",
        "deep: 0.21, flies: 4, drops: 32",
        r#"(name: "flee", when: knows(who: player, within: 9), do: flee(from: player, to: 12, pace: fly_fast)),
           (name: "float", rank: -1, do: stand(s: 1))"#,
    );
    let mut game = afloat(&shipped, pool(&shipped, -40), 9);
    game.near = vec![player(feet(-3, DEEP, 0))];
    let mut top = 0;
    for _ in 0..10 * TICK_HZ {
        game.tick();
        top = top.max(game.state.pos.y);
    }
    assert!(top > (DEEP + 1) * U, "{top}");
    assert!(game.state.pos.x > 4 * U, "{:?}", game.state);
}
