//! How one flies: over what stands in its way, down where it goes, and away.

use super::super::steps::towards;
use super::*;

/// The game's still water, whole: a fluid is named by its state.
const WATER: &str = "mossholm_survival:water[fluid_falling=false,fluid_level=0]";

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

/// It is on the ground at that height, whatever its wings do.
fn is_on(game: &Game<'_>, y: i32) {
    assert!(game.state.movement.on_ground, "{:?}", game.state);
    assert_eq!(game.state.pos.y, y * U, "{:?}", game.state);
}

#[test]
fn it_flies_up_to_where_it_goes_and_comes_down_on_it() {
    let shipped = bird(PERCHES);
    for high in [0, 1, 5] {
        let mut game = Game::new(&shipped, perches(&shipped, high), feet(0, 0, 0));
        let top = plays(&mut game, 60);
        assert!(game.shown.act.is_some(), "{high}: {:?}", game.state);
        assert!(top > high * U, "{high}: {top}");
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
    // One that looks about it all the while crosses the water too.
    for (step, wet) in [
        (r#"act(name: "lie", s: 1000)"#, false),
        (r#"act(name: "lie", s: 1000)"#, true),
        ("look_around(s: 1000)", true),
    ] {
        let shipped = bird(&format!(r#"(name: "wait", do: {step})"#));
        let water = shipped.blocks.id_of(WATER).unwrap();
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

/// From right under it, it flies out and up onto it; to a place under a roof, it does not come down on the roof.
#[test]
fn it_flies_up_onto_what_is_over_it() {
    let shipped = bird(PERCHES);
    let mut world = field();
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 4, z), dirt);
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    plays(&mut game, 120);
    assert!(game.shown.act.is_some(), "{:?}", game.state);
    is_on(&game, 5);
}

#[test]
fn it_does_not_choose_a_place_under_a_roof() {
    let shipped = bird(PERCHES);
    let mut world = perches(&shipped, 0);
    for (x, z) in (4..12).flat_map(|x| (-8..8).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 2, z), shipped.stone());
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    assert_eq!(plays(&mut game, 20), 0, "it does not leave the ground");
    assert!(game.shown.act.is_none());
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

/// Round and round at one height, as far from the middle as its file says, and down again.
#[test]
fn it_goes_round_in_the_air() {
    let shipped = bird(
        r#"(name: "soar", do: circle(radius: 6, high: 9, s: 25), then: [act(name: "lie", s: 1000)])"#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let (mut low, mut high) = (feet(0, 0, 0), feet(0, 0, 0));
    for tick in 0..24 * TICK_HZ {
        game.tick();
        if tick > 6 * TICK_HZ {
            let at = game.state.pos;
            assert!((7 * U..13 * U).contains(&at.y), "{at:?}");
            (low.x, high.x) = (low.x.min(at.x), high.x.max(at.x));
            (low.z, high.z) = (low.z.min(at.z), high.z.max(at.z));
        }
    }
    for wide in [high.x - low.x, high.z - low.z] {
        assert!((9 * U..16 * U).contains(&wide), "{low:?} {high:?}");
    }
    plays(&mut game, 20);
    assert!(game.shown.act.is_some(), "{:?}", game.state);
}

/// To the dry ground beside a fluid or a block, turned to it, on foot as in the air.
#[test]
fn it_goes_beside_what_it_wants_and_faces_it() {
    for (body, pace) in [("songbird", "fly"), ("cow", "walk")] {
        for wanted in ["water", "dirt"] {
            let file = format!(
                r#"(body: "{body}", does: [(name: "drink", do: go_to(blocks: ["{wanted}"], within: 12, beside: true, pace: {pace}),
                    then: [act(name: "lie", s: 1000)])])"#
            );
            let shipped = shipped_and(&[("one.ron", &file[..])]);
            let id = |name: &str| {
                let name = match name {
                    "water" => WATER.to_owned(),
                    _ => format!("mossholm_survival:{name}"),
                };
                shipped.blocks.id_of(&name).unwrap()
            };
            let mut world = field();
            for (x, z) in (5..9).flat_map(|x| (-9..9).map(move |z| (x, z))) {
                if wanted == "water" {
                    world.set_block(BlockPos::new(x, -1, z), BlockId::AIR);
                    world.set_fluid(BlockPos::new(x, -1, z), id("water"));
                } else {
                    world.set_block(BlockPos::new(x, 0, z), id("dirt"));
                }
            }
            let mut game = Game::new(&shipped, world, feet(0, 0, 0));
            plays(&mut game, 90);
            let state = &game.state;
            assert!(game.shown.act.is_some(), "{body} {wanted}: {state:?}");
            assert_eq!(state.pos.y, 0, "{body} {wanted}: {state:?}");
            let kinds = BTreeSet::from([shipped.blocks.block_type(id(wanted)).unwrap()]);
            let yaw = game.input.yaw;
            let faces = game.asked(|_, ask| ask.around.beside(ask.state.pos, &kinds));
            let off = faces.map(|faces| faces.wrapping_sub(yaw).cast_signed().unsigned_abs());
            assert!(off.is_none_or(|off| off < 6000), "{body} {wanted}: {off:?}");
        }
    }
}

/// Its heading leads it on over the water: it finds the land behind it, and comes back to it.
#[test]
fn one_that_is_done_flying_over_water_turns_to_the_land() {
    let shipped = bird(r#"(name: "wait", do: act(name: "lie", s: 1000))"#);
    let water = shipped.blocks.id_of(WATER).unwrap();
    let mut world = field();
    for (x, z) in (-64..52).flat_map(|x| (-64..64).map(move |z| (x, z))) {
        world.set_fluid(BlockPos::new(x, 0, z), water);
    }
    let mut game = Game::new(&shipped, world, feet(40, 6, 0));
    game.state.movement.on_ground = false;
    game.state.movement.prev_buttons = MoveInput::FLY;
    game.input.buttons = MoveInput::FLY;
    // Away from it: the land is to the east, 12 blocks from there.
    game.input.yaw = towards(feet(40, 6, 0), feet(0, 6, 0)).unwrap();
    plays(&mut game, 90);
    assert!(game.shown.act.is_some(), "{:?}", game.state);
    assert!(game.state.pos.x > 51 * U, "{:?}", game.state);
}

/// From high up it looks about the ground, not about its own height.
#[test]
fn it_finds_a_place_from_far_above_the_ground() {
    let shipped = bird(r#"(name: "perch", do: wander(within: 20, pace: fly))"#);
    let mut game = Game::new(&shipped, field(), feet(0, 26, 0));
    game.state.movement.on_ground = false;
    game.state.movement.prev_buttons = MoveInput::FLY;
    game.input.buttons = MoveInput::FLY;
    game.think();
    assert_eq!(game.does(), "perch");
}
