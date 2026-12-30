//! How one holds on to blocks: up a side from its foot or in flight, under a roof, over them, and down again.

use super::super::clings::Crawl;
use super::*;

fn holder(body: &str, does: &str) -> Shipped {
    let file = format!(r#"(body: "{body}", ways: (drops: 32, flies: 3), does: [{does}])"#);
    shipped_and(&[("one.ron", &file[..])])
}

/// [`field`] with a wall of what it goes to 6 blocks to the east, 6 high.
fn walled(shipped: &Shipped) -> VoxelWorld {
    let mut world = field();
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    for y in 0..6 {
        across(&mut world, (6, 1), y, dirt);
    }
    world
}

/// Plays until it does something at rest, a minute at most.
fn comes_to_rest(game: &mut Game<'_>) {
    for _ in 0..60 * TICK_HZ {
        game.tick();
        if game.shown.act.is_some() {
            break;
        }
    }
    assert!(game.shown.act.is_some(), "{:?}", game.state);
}

/// It stays where it holds on for `s` seconds.
fn holds(game: &mut Game<'_>, s: u32) {
    // It closes the last of the gap first.
    for _ in 0..5 {
        game.tick();
    }
    let at = game.state.pos;
    for _ in 0..s * TICK_HZ {
        game.tick();
        assert!(game.state.movement.clinging(), "{:?}", game.state);
        assert_eq!(game.state.pos, at);
    }
}

#[test]
fn it_climbs_from_the_foot_of_a_wall_and_comes_down_to_go_elsewhere() {
    let shipped = holder(
        "squirrel",
        r#"(name: "up", do: go_to(blocks: ["dirt"], within: 12, clings: side, up: (3, 4), pace: run),
                then: [act(name: "lie", s: 5)], again_s: 3600),
           (name: "off", rank: -1, do: wander(within: 4))"#,
    );
    let mut game = Game::new(&shipped, walled(&shipped), feet(0, 0, 0));
    comes_to_rest(&mut game);
    let state = game.state;
    assert!(state.movement.clinging() && !state.movement.under());
    assert!((5 * U / 2..=4 * U).contains(&state.pos.y), "{state:?}");
    // Against the wall, one side of it or the other.
    let off = (state.pos.x - (6 * U + U / 2)).abs() - U / 2;
    assert!((off - game.body().half_width).abs() <= 1, "{state:?}");
    holds(&mut game, 3);
    for _ in 0..20 * TICK_HZ {
        game.tick();
    }
    assert!(!game.state.movement.clinging(), "{:?}", game.state);
    assert_eq!(game.state.pos.y, 0, "{:?}", game.state);
    assert_eq!(game.input.modes, 0);
}

#[test]
fn one_that_flies_takes_hold_of_a_wall() {
    let shipped = holder(
        "woodpecker",
        r#"(name: "up", do: go_to(blocks: ["dirt"], within: 12, clings: side, up: (2, 4), pace: fly),
                then: [act(name: "lie", s: 1000)])"#,
    );
    let mut game = Game::new(&shipped, walled(&shipped), feet(0, 0, 0));
    comes_to_rest(&mut game);
    holds(&mut game, 3);
    let state = game.state;
    assert!(!state.movement.under() && !state.movement.flying());
    assert!(state.pos.y > U / 2, "{state:?}");
    assert_eq!(game.searches, 0, "no way is looked for");
}

#[test]
fn one_that_flies_hangs_under_a_roof_and_leaves_it() {
    let shipped = holder(
        "bat",
        r#"(name: "hang", do: go_to(blocks: ["dirt"], within: 12, clings: under, up: (2, 8), pace: fly),
                then: [act(name: "lie", s: 6)], again_s: 3600),
           (name: "off", rank: -1, when: not(holds_on), do: stand(s: 1)),
           (name: "leave", rank: -1, when: holds_on, do: wander(within: 12, pace: fly))"#,
    );
    let mut world = field();
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    for z in -6..6 {
        for x in -6..6 {
            world.set_block(BlockPos::new(x, 5, z), dirt);
        }
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    comes_to_rest(&mut game);
    holds(&mut game, 3);
    let state = game.state;
    assert!(state.movement.under(), "{state:?}");
    assert_eq!(state.pos.y, 5 * U - game.body().height);
    for _ in 0..40 * TICK_HZ {
        game.tick();
    }
    assert!(!game.state.movement.clinging(), "{:?}", game.state);
    assert!(game.state.movement.on_ground, "{:?}", game.state);
}

/// A room of stone 9 blocks a side and 4 high, inside.
fn room(shipped: &Shipped) -> VoxelWorld {
    let mut world = field();
    for (x, z) in (-5..=5).flat_map(|x| (-5..=5).map(move |z| (x, z))) {
        for y in 0..=4 {
            if y == 4 || i32::abs(x) == 5 || i32::abs(z) == 5 {
                world.set_block(BlockPos::new(x, y, z), shipped.stone());
            }
        }
    }
    world
}

/// The game's spider on the north wall of [`room`], `y` units up.
fn on_the_wall(shipped: &Shipped, y: i32) -> Game<'_> {
    let mut game = Game::new(shipped, room(shipped), feet(0, 0, 0));
    let half = game.body().half_width;
    game.state.pos = game_voxel::SubBlockPos::new(U / 2, y, -4 * U + half);
    game.state.movement.on_ground = false;
    game.state.movement.prev_modes = MoveInput::CLING;
    game.input.modes = MoveInput::CLING;
    game
}

const CREEP: &str = r#"(name: "creep", do: wander(within: 8, pace: climb)),
    (name: "wait", rank: -1, do: act(name: "lie", s: 0.5))"#;

/// Over the walls and the roof for two minutes, it never falls nor comes down.
#[test]
fn one_goes_over_walls_without_letting_go() {
    let shipped = holder("spider", CREEP);
    let mut game = on_the_wall(&shipped, 2 * U);
    let mut went: i64 = 0;
    let mut last = game.state.pos;
    for tick in 0..120 * TICK_HZ {
        game.tick();
        let at = game.state.pos;
        assert!(
            game.state.movement.clinging(),
            "{tick}: {} {:?}",
            game.does(),
            game.state
        );
        went += paths::aside(at, last) + i64::from((at.y - last.y).abs());
        last = at;
    }
    assert!(went > 10 * i64::from(U), "{went}");
}

/// From a wall to what is over it, and from there to the wall it comes to.
#[test]
fn one_goes_from_a_wall_to_the_roof_and_to_the_next_wall() {
    let shipped = holder("spider", CREEP);
    let mut game = on_the_wall(&shipped, 2 * U);
    game.think();
    let crawls = |game: &mut Game<'_>, way: Crawl| {
        game.mind.doing = Some(Doing {
            deed: 0,
            step: 0,
            about: None,
            since: game.now,
            until: game.now + 10_000,
            act: Act::Crawls(way),
        });
        game.next = 0;
    };
    crawls(&mut game, Crawl::Up);
    let mut under = false;
    let mut walls = 0;
    for _ in 0..30 * TICK_HZ {
        game.tick();
        let movement = game.state.movement;
        assert!(movement.clinging(), "{:?}", game.state);
        walls += i32::from(under && !movement.under());
        under = movement.under();
        if walls > 0 {
            break;
        }
    }
    // Straight away from the north wall, to the south one.
    assert_eq!(walls, 1, "{:?}", game.state);
    assert!(game.state.pos.z > 3 * U, "{:?}", game.state);
}

/// In a fluid it lets go and swims: the key that brings it down and the one that brings it up would hold it there.
#[test]
fn one_on_a_wall_that_stands_in_water_swims_off() {
    let shipped = holder("squirrel", r#"(name: "off", do: wander(within: 4))"#);
    let mut world = walled(&shipped);
    let water = "mossholm_survival:water[fluid_falling=false,fluid_level=0]";
    let water = shipped.blocks.id_of(water).unwrap();
    for (x, z) in (-10..6).flat_map(|x| (-20..20).map(move |z| (x, z))) {
        for y in 0..2 {
            world.set_fluid(BlockPos::new(x, y, z), water);
        }
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    let half = game.body().half_width;
    game.state.pos = game_voxel::SubBlockPos::new(6 * U - half, U / 2, U / 2);
    game.state.movement.on_ground = false;
    game.state.movement.prev_modes = MoveInput::CLING;
    game.input.modes = MoveInput::CLING;
    game.input.yaw = 3 << 14;
    for _ in 0..2 * TICK_HZ {
        game.tick();
    }
    assert!(!game.state.movement.clinging(), "{:?}", game.state);
    assert!(game.state.pos.y > U / 2, "{:?}", game.state);
}

/// What held it is gone: it falls, and does what it does on the ground.
#[test]
fn one_whose_wall_is_taken_away_falls() {
    let shipped = holder(
        "squirrel",
        r#"(name: "up", do: go_to(blocks: ["dirt"], within: 12, clings: side, up: 3, pace: run),
                then: [act(name: "lie", s: 1000)], again_s: 3600)"#,
    );
    let mut game = Game::new(&shipped, walled(&shipped), feet(0, 0, 0));
    comes_to_rest(&mut game);
    for y in 0..6 {
        across(&mut game.world, (6, 1), y, BlockId::AIR);
    }
    for _ in 0..3 * TICK_HZ {
        game.tick();
    }
    assert!(game.state.movement.on_ground && !game.state.movement.clinging());
}
