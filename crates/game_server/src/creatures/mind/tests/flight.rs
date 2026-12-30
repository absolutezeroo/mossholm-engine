//! How one flies: over what stands in its way, down where it goes, and away.

use super::*;

/// A body of the game's songbird, that flies 3 blocks high, with the deeds of `does`.
fn bird(does: &str) -> Shipped {
    let file = format!(
        r#"(body: "songbird", ways: (drops: 32, flies: 3), senses: (sees: (range: 16, angle: 360)), does: [{does}])"#
    );
    shipped_and(&[("one.ron", &file[..])])
}

const PERCHES: &str = r#"(name: "perch", do: go_to(blocks: ["dirt"], within: 12, pace: fly), then: [act(name: "lie", s: 1000)])"#;

/// The ground of [`field`] with some of it, from 6 blocks to the east on, `high` above the floor, that it goes to.
fn perches(shipped: &Shipped, high: i32) -> VoxelWorld {
    let mut world = field();
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    for (x, z) in (6..10).flat_map(|x| (-6..6).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, high - 1, z), dirt);
    }
    world
}

/// Plays `s` seconds, or until it plays what it does at rest; how high it came.
fn plays(game: &mut Game<'_>, s: u64) -> i32 {
    let mut top = game.state.pos.y;
    for _ in 0..s * u64::from(TICK_HZ) {
        game.tick();
        top = top.max(game.state.pos.y);
        if game.shown.act.is_some() {
            break;
        }
    }
    top
}

/// It stands on what it went to, its wings closed.
fn is_down(game: &Game<'_>, y: i32) {
    let state = &game.state;
    assert!(
        state.movement.on_ground && !state.movement.flying(),
        "{state:?}"
    );
    assert_eq!(state.pos.y, y * U, "{state:?}");
}

#[test]
fn it_flies_up_to_where_it_goes_and_comes_down_on_it() {
    let shipped = bird(PERCHES);
    for high in [0, 1, 5] {
        let mut game = Game::new(&shipped, perches(&shipped, high), feet(0, 0, 0));
        let top = plays(&mut game, 60);
        assert!(game.shown.act.is_some(), "{high}: {:?}", game.state);
        assert!(top > high * U + U / 2, "{high}: {top}");
        assert!(game.state.pos.x > 5 * U, "{high}: {:?}", game.state);
        for _ in 0..TICK_HZ {
            game.tick();
        }
        is_down(&game, high);
    }
}

#[test]
fn it_goes_over_a_wall_higher_than_it_flies() {
    let shipped = bird(PERCHES);
    let mut world = perches(&shipped, 0);
    for y in 0..9 {
        across(&mut world, (4, 1), y, shipped.stone());
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    let top = plays(&mut game, 120);
    assert!(game.shown.act.is_some(), "{:?}", game.state);
    assert!(top >= 9 * U, "{top}");
    assert_eq!(game.searches, 0, "no way is looked for");
}

/// With a roof over it and walls around, it gives up, and does not fly for ever.
#[test]
fn one_that_is_shut_in_gives_up() {
    let shipped = bird(PERCHES);
    let mut world = perches(&shipped, 0);
    for (x, z) in (-3..=3).flat_map(|x| (-3..=3).map(move |z| (x, z))) {
        for y in 0..4 {
            if y == 3 || i32::abs(x) == 3 || i32::abs(z) == 3 {
                world.set_block(BlockPos::new(x, y, z), shipped.stone());
            }
        }
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    let mut rested = false;
    for _ in 0..60 * TICK_HZ {
        game.tick();
        rested |= game.does().is_empty();
        assert!(game.shown.act.is_none());
    }
    assert!(rested);
    assert!(game.state.pos.x.abs() < 3 * U && game.state.pos.z.abs() < 3 * U);
}

#[test]
fn it_flies_away_until_it_is_far_enough_and_comes_down() {
    let shipped = bird(
        r#"(name: "flee", when: knows(who: player, within: 10), do: flee(from: player, to: 14, pace: fly_fast)),
           (name: "wait", rank: -1, do: stand(s: 1))"#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.near = vec![player(feet(-3, 0, 0))];
    let mut top = 0;
    for _ in 0..20 * TICK_HZ {
        game.tick();
        top = top.max(game.state.pos.y);
    }
    assert!(top > U, "{top}");
    let far = apart(game.state.pos, feet(-3, 0, 0));
    assert!((13.0..24.0).contains(&far), "{far}");
    is_down(&game, 0);
}

/// Cut in the air, it comes down before it is seen to do anything else; over a fluid it goes on first.
#[test]
fn one_that_is_done_flying_comes_down_on_dry_ground() {
    let shipped = bird(r#"(name: "wait", do: act(name: "lie", s: 1000))"#);
    let water = shipped.blocks.id_of("mossholm_survival:water").unwrap();
    for wet in [false, true] {
        let mut world = field();
        if wet {
            for (x, z) in (-8..8).flat_map(|x| (-8..8).map(move |z| (x, z))) {
                world.set_fluid(BlockPos::new(x, 0, z), water);
            }
        }
        let mut game = Game::new(&shipped, world, feet(0, 6, 0));
        game.state.movement.on_ground = false;
        game.state.movement.prev_buttons = MoveInput::FLY;
        game.input.buttons = MoveInput::FLY;
        game.think();
        assert_eq!(game.shown.act, None, "not seen to lie in the air");
        plays(&mut game, 30);
        for _ in 0..TICK_HZ {
            game.tick();
        }
        is_down(&game, 0);
        let at = game.state.pos;
        assert_eq!(wet, at.x.abs().max(at.z.abs()) > 8 * U, "{at:?}");
    }
}

/// It strikes from the air, and goes down to who it is after.
#[test]
fn it_attacks_from_the_air() {
    let shipped = shipped_and(&[(
        "one.ron",
        r#"(body: "songbird", senses: (sees: (range: 32, angle: 360)),
            strikes: { "claw": (harm: "bite", amount: 1, reach: 0.6, lands_s: 0.1, every_s: 0.5) },
            does: [(name: "hunt", do: attack(who: player, by: "claw", s: 30, pace: fly))])"#,
    )]);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.near = vec![player(feet(12, 0, 0))];
    let (mut top, mut struck) = (0, false);
    for _ in 0..20 * TICK_HZ {
        game.tick();
        top = top.max(game.state.pos.y);
        struck |= game.shown.act.is_some();
    }
    assert!(struck && top > U, "{struck} {top}");
    assert!(apart(game.state.pos, feet(12, 0, 0)) < 3.0);
}
