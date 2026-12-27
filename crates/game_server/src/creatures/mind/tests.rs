//! What a mind decides: which deed, and how its body goes over what stands in its way.

use game_content::creatures::Pace;
use game_protocol::PlayerId;
use game_sim::{BodyMotion, HOUR, VoxelWorld, step_player};
use game_voxel::{BlockId, BlockPos, SUB_BLOCK_UNITS};
use proptest::prelude::*;

use super::super::paths::{self, Goal, search};
use super::super::tests::{MORNING, Shipped, feet, field, shipped_and};
use super::*;

const U: i32 = SUB_BLOCK_UNITS;

/// A body of the game's `cow`, with the deeds of `does`.
fn one(does: &str) -> Shipped {
    with("", does)
}

/// The same, with `more` in its file.
fn with(more: &str, does: &str) -> Shipped {
    let file = format!(r#"(body: "cow", {more} does: [{does}])"#);
    shipped_and(&[("one.ron", &file[..])])
}

/// How often each of `does` is begun by a mind asked `times` times once what it did is over.
fn begun(does: &str, times: u64) -> Vec<usize> {
    let shipped = one(does);
    let world = field();
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    let mut counts = vec![0; game.rules().does.len()];
    for time in 0..times {
        game.mind.doing = None;
        // Far apart: every rest is over.
        game.now = time * 1_000_000;
        game.think();
        counts[game.mind.doing.unwrap().deed] += 1;
    }
    counts
}

/// One body with its mind, stepped as the server does.
struct Game<'a> {
    shipped: &'a Shipped,
    world: VoxelWorld,
    mind: Mind,
    state: PlayerState,
    input: MoveInput,
    now: u64,
    next: u64,
    hour: u32,
    /// Those around it.
    near: Vec<Met>,
    shown: Shown,
    /// The way it asked for, and the tick it is told of it.
    asks: Option<(Asked, u64)>,
    /// How many it asked for.
    searches: usize,
    answers: Answers,
}

/// What becomes of the ways that are asked for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Answers {
    Found,
    /// Straight there, whatever stands before it.
    Straight,
    Never,
}

impl<'a> Game<'a> {
    fn new(shipped: &'a Shipped, world: VoxelWorld, at: game_voxel::SubBlockPos) -> Self {
        let mut state = PlayerState {
            pos: at,
            ..PlayerState::default()
        };
        state.movement.on_ground = true;
        Self {
            shipped,
            world,
            mind: Mind::new(3, rules_of(shipped).gauges.held(0, |_| None)),
            state,
            input: MoveInput::default(),
            now: 1,
            next: 0,
            hour: MORNING,
            near: Vec::new(),
            shown: Shown::default(),
            asks: None,
            searches: 0,
            answers: Answers::Found,
        }
    }

    fn rules(&self) -> &'a Rules {
        rules_of(self.shipped)
    }

    fn body(&self) -> &'a BodyMotion {
        let kind = self.shipped.kinds.named("one").unwrap();
        let kind = self.shipped.kinds.get(kind).unwrap();
        self.shipped
            .bodies
            .motion(Some(&kind.body_in(self.state.posture)))
    }

    /// What it is asked with now.
    fn asked<T>(&mut self, then: impl FnOnce(&mut Mind, &Ask<'_>) -> T) -> T {
        let body = *self.body();
        let around = Around {
            world: &self.world,
            blocks: &self.shipped.blocks,
            body: &body,
            ground: &self.rules().ground,
        };
        let ask = Ask {
            rules: self.rules(),
            around,
            state: &self.state,
            now: self.now,
            hour: self.hour,
            wet: around.wet(self.state.pos).unwrap_or(Wet::Dry),
        };
        then(&mut self.mind, &ask)
    }

    fn think(&mut self) {
        let (at, input) = (self.state.pos, self.input);
        let near: Vec<_> = (self.near.iter())
            .map(|met| (apart(met.feet, at), *met))
            .collect();
        let looks = self.mind.looks(self.rules(), self.now);
        let near = looks.then_some((near, 8));
        let thought = self.asked(|mind, ask| mind.think(ask, input, true, near));
        (self.input, self.next, self.shown) = (thought.input, thought.next, thought.shown);
        if let Some(asked) = thought.asks {
            self.asks = Some((asked, self.now + 3));
            self.searches += 1;
        }
    }

    /// It is told of the way it asked for.
    fn answer(&mut self) {
        let Some((asked, _)) = self.asks.take_if(|(_, at)| *at <= self.now) else {
            return;
        };
        let found = match (self.answers, asked.goal) {
            (Answers::Found, _) => {
                self.asked(|_, ask| search(&ask.around, asked.from, asked.goal, 4000))
            }
            (Answers::Straight, Goal::Near { at, .. }) => paths::Found::Whole(vec![at]),
            _ => return,
        };
        self.mind.found(asked.number, found);
        self.next = self.now;
    }

    fn tick(&mut self) {
        self.now += 1;
        self.answer();
        if self.next <= self.now {
            self.think();
        }
        let body = self.body();
        step_player(
            &mut self.state,
            body,
            self.input,
            &self.world,
            &self.shipped.blocks,
        );
    }

    /// The name of what it does.
    fn does(&self) -> &'a str {
        let doing = self.mind.doing.map(|doing| doing.deed);
        doing.map_or("", |deed| &*self.rules().does[deed].name)
    }

    /// Its gauge numbered `number`, in thousandths.
    fn gauge(&self, number: usize) -> i32 {
        let gauges = &self.rules().gauges;
        gauges
            .value(&self.mind.inner.needs, number, self.now)
            .unwrap()
    }

    /// Sends it to the middle of the cell `(x, z)`.
    fn go(&mut self, x: i32, z: i32) {
        self.mind.doing = Some(Doing {
            deed: 0,
            step: 0,
            since: self.now,
            until: self.now + 10_000,
            act: Act::Goes {
                to: feet(x, 0, z),
                seeks: false,
                pace: Pace::Walk,
            },
        });
        self.next = 0;
    }

    fn goes(&self) -> bool {
        self.mind
            .doing
            .is_some_and(|doing| matches!(doing.act, Act::Goes { .. }))
    }
}

fn rules_of(shipped: &Shipped) -> &Rules {
    let kind = shipped.kinds.named("one").unwrap();
    &shipped.kinds.get(kind).unwrap().rules
}

/// A player that walks, at `feet`.
fn player(feet: game_voxel::SubBlockPos) -> Met {
    Met {
        who: Other::Player(PlayerId::new(1).unwrap()),
        kind: None,
        feet,
        eyes: 6636,
        loud: 8.0,
        sneaks: false,
        is_nothing: false,
    }
}

const ROAM: &str = r#"(name: "roam", do: wander(within: 9), again_s: 3600)"#;

/// Walks one towards `(8, 0)` from the origin in a field that `change` changed; where it stopped.
fn walked(change: impl Fn(&Shipped, &mut VoxelWorld)) -> game_voxel::SubBlockPos {
    let shipped = one(ROAM);
    let mut world = field();
    change(&shipped, &mut world);
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    game.mind.rests = vec![u64::MAX];
    game.go(8, 0);
    for _ in 0..40 * TICK_HZ {
        game.tick();
        if !game.goes() {
            break;
        }
    }
    assert!(!game.goes(), "it still goes at {:?}", game.state.pos);
    game.state.pos
}

/// A row of blocks across the way, from `x` on `thick` cells deep, their feet at `y`.
fn across(world: &mut VoxelWorld, (x, thick): (i32, i32), y: i32, block: BlockId) {
    for (x, z) in (x..x + thick).flat_map(|x| (-20..20).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, y, z), block);
    }
}

#[test]
fn it_goes_where_it_wants_and_stops_there() {
    let at = walked(|_, _| {});
    let off = (at.x - feet(8, 0, 0).x).abs();
    assert!(off <= U, "{at:?}");
}

#[test]
fn it_jumps_onto_a_block() {
    let at = walked(|shipped, world| across(world, (4, 9), 0, shipped.stone()));
    assert_eq!(at.y, U, "{at:?}");
    assert!((at.x - feet(8, 0, 0).x).abs() <= U, "{at:?}");
}

#[test]
fn it_stops_before_a_wall_and_before_a_deep_hole() {
    let wall = walked(|shipped, world| {
        across(world, (4, 1), 0, shipped.stone());
        across(world, (4, 1), 1, shipped.stone());
    });
    let hole = walked(|_, world| {
        for y in 1..=20 {
            across(world, (4, 9), -y, BlockId::AIR);
        }
    });
    for at in [wall, hole] {
        assert_eq!(at.y, 0, "{at:?}");
        assert!((U..4 * U + U / 2).contains(&at.x), "{at:?}");
    }
}

#[test]
fn it_goes_down_what_it_can_climb_back() {
    let at = walked(|shipped, world| {
        across(world, (4, 9), -1, BlockId::AIR);
        across(world, (4, 9), -2, shipped.stone());
    });
    assert_eq!(at.y, -U, "{at:?}");
}

#[test]
fn deeds_come_by_rank_then_by_weight() {
    let counts = begun(
        r#"(name: "low", do: stand(s: 1), rank: -1, weight: 1000),
           (name: "rare", do: stand(s: 1)),
           (name: "often", do: look_around(s: 1), weight: 3)"#,
        2000,
    );
    assert_eq!(counts[0], 0);
    assert!((350..650).contains(&counts[1]), "{counts:?}");
}

#[test]
fn a_deed_rests_before_it_comes_again() {
    let shipped = one(r#"(name: "wait", do: stand(s: 1), again_s: 4)"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let mut begins = Vec::new();
    for _ in 0..20 * TICK_HZ {
        let was = game.mind.doing;
        game.tick();
        if was.is_none() && game.mind.doing.is_some() {
            begins.push(game.now);
        }
    }
    assert!(begins.len() >= 3, "{begins:?}");
    let apart: Vec<u64> = begins.windows(2).map(|two| two[1] - two[0]).collect();
    // One second at it, four of rest, and what it takes to ask again.
    let least = 5 * u64::from(TICK_HZ);
    assert!(
        apart
            .iter()
            .all(|&ticks| (least..=least + IDLE).contains(&ticks)),
        "{apart:?}"
    );
}

#[test]
fn it_looks_around_without_moving() {
    let shipped = one(r#"(name: "look", do: look_around(s: 30))"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let mut ways = std::collections::BTreeSet::new();
    for _ in 0..20 * TICK_HZ {
        game.tick();
        ways.insert(game.input.yaw);
        assert_eq!(game.input.buttons, 0);
    }
    assert!(ways.len() > 5, "{ways:?}");
    assert_eq!(game.state.pos, feet(0, 0, 0));
}

/// Nothing to do, and beside what is not loaded: it asks again later, at no tick twice.
#[test]
fn it_always_thinks_again_later() {
    let shipped = one("");
    for at in [feet(0, 0, 0), feet(-64, 0, 0), feet(900, 0, 0)] {
        let mut game = Game::new(&shipped, field(), at);
        for _ in 0..50 {
            game.think();
            assert!(game.next > game.now);
            game.now = game.next;
        }
    }
}

/// Fear by how near a player is, and nothing else.
const FEARS: &str = r#"
    gauges: {"fear": (max: 1000, start: 0)},
    senses: (sees: (range: 16, angle: 180), hears: 1),
    feels: [(of: player, gauge: "fear", within: 12, each_s: 10)],
"#;

/// The fear after ten seconds of one that stands at the origin, faces north, and has `met` near it in a world
/// that `change` changed.
fn fear_of(met: Met, change: impl Fn(&Shipped, &mut VoxelWorld)) -> i32 {
    let shipped = with(FEARS, r#"(name: "wait", do: stand(s: 100))"#);
    let mut world = field();
    change(&shipped, &mut world);
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    game.near = vec![met];
    for _ in 0..10 * TICK_HZ {
        game.tick();
    }
    game.gauge(0)
}

#[test]
fn fear_comes_with_nearness() {
    let at = |z| fear_of(player(feet(0, 0, z)), |_, _| {});
    let (near, half, far, none) = (at(-3), at(-9), at(-11), at(-13));
    assert!((90_000..=101_000).contains(&near), "{near}");
    assert!((40_000..60_000).contains(&half), "{half}");
    assert!(0 < far && far < half, "{far}");
    assert_eq!(none, 0);
}

/// What it does not see it may hear, and the other way round.
#[test]
fn one_is_sensed_by_any_way_that_may() {
    let silent = |z| Met {
        loud: 0.0,
        ..player(feet(0, 0, z))
    };
    let open = |_: &Shipped, _: &mut VoxelWorld| {};
    let wall = |shipped: &Shipped, world: &mut VoxelWorld| {
        for y in 0..4 {
            across_z(world, -2, y, shipped.stone());
        }
    };
    assert!(fear_of(silent(-5), open) > 0, "seen");
    assert_eq!(fear_of(silent(-5), wall), 0, "behind a wall");
    assert_eq!(fear_of(silent(5), open), 0, "behind its back");
    assert!(fear_of(player(feet(0, 0, 5)), wall) > 0, "heard");
    assert!(
        fear_of(player(feet(0, 0, -5)), wall) > 0,
        "heard through it"
    );
    let sneaks = |z| Met {
        sneaks: true,
        ..silent(z)
    };
    assert!(fear_of(sneaks(-5), open) > 0);
    assert_eq!(fear_of(sneaks(-10), open), 0, "seen from half as far");
}

/// A row of blocks to the north, at `z`.
fn across_z(world: &mut VoxelWorld, z: i32, y: i32, block: BlockId) {
    for x in -20..20 {
        world.set_block(BlockPos::new(x, y, z), block);
    }
}

#[test]
fn one_asleep_sees_nothing_and_hears_half_as_well() {
    let shipped = with(FEARS, r#"(name: "sleep", do: sleep(s: 100))"#);
    let fear = |z| {
        let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
        // Asleep before they come.
        game.think();
        assert_eq!(game.shown.act.as_ref().unwrap().as_str(), "sleep");
        game.near = vec![player(feet(0, 0, z))];
        for _ in 0..10 * TICK_HZ {
            game.tick();
        }
        game.gauge(0)
    };
    assert!(fear(-3) > 0);
    assert_eq!(fear(-6), 0);
}

#[test]
fn what_it_feels_at_once_comes_once() {
    let feels = r#"
        gauges: {"fear": (max: 100, start: 0)},
        senses: (sees: (range: 16)),
        feels: [(of: player, gauge: "fear", within: 12, at_once: 30)],
    "#;
    let shipped = with(feels, r#"(name: "wait", do: stand(s: 100))"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.near = vec![player(feet(4, 0, 0))];
    for _ in 0..5 * TICK_HZ {
        game.tick();
    }
    assert_eq!(game.gauge(0), 30_000);
    // Forgotten, then found again.
    game.near.clear();
    for _ in 0..12 * TICK_HZ {
        game.tick();
    }
    assert!(game.mind.inner.knows.is_empty());
    game.near = vec![player(feet(4, 0, 0))];
    for _ in 0..TICK_HZ {
        game.tick();
    }
    assert_eq!(game.gauge(0), 60_000);
}

/// However many are around, it knows of the nearest few.
#[test]
fn it_knows_of_no_more_than_a_few() {
    let shipped = with(FEARS, r#"(name: "wait", do: stand(s: 100))"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.near = (1..100)
        .map(|number| Met {
            who: Other::Player(PlayerId::new(number).unwrap()),
            ..player(feet(0, 0, -1 - i32::try_from(number % 14).unwrap()))
        })
        .collect();
    game.think();
    let knows = &game.mind.inner.knows;
    assert_eq!(knows.len(), super::super::senses::MOST_KNOWN);
    assert!(
        knows.iter().all(|known| known.met.feet.z >= -2 * U),
        "{knows:?}"
    );
}

#[test]
fn a_higher_rank_cuts_and_an_equal_one_waits() {
    let calls = |rank: i8| {
        let does = format!(
            r#"(name: "wait", do: stand(s: 100)),
               (name: "comes", rank: {rank}, weight: 1000, when: hours(from: 12, to: 13), do: look_around(s: 1))"#
        );
        let shipped = with("senses: (smells: 1),", &does);
        let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
        game.tick();
        assert_eq!(game.does(), "wait");
        game.hour = 12 * HOUR + HOUR / 2;
        for _ in 0..TICK_HZ {
            game.tick();
        }
        game.does().to_owned()
    };
    assert_eq!(calls(1), "comes");
    assert_eq!(calls(0), "wait");
    assert_eq!(calls(-1), "wait");
}

#[test]
fn it_goes_on_only_while_it_may() {
    let does = r#"(name: "sleep", when: hours(from: 21, to: 6), while: hours(from: 20, to: 7), do: sleep(s: 3000)),
                  (name: "wait", rank: -1, do: stand(s: 1))"#;
    let shipped = one(does);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let mut at = |hour: u32| {
        game.hour = hour * HOUR;
        for _ in 0..3 * TICK_HZ {
            game.tick();
        }
        game.does()
    };
    assert_eq!(
        [at(19), at(20), at(22), at(2), at(6), at(7)],
        ["wait", "wait", "sleep", "sleep", "sleep", "wait"]
    );
}

/// A need weighs more as it grows, and what a deed gives is had at its end.
#[test]
fn it_eats_when_it_is_hungry() {
    let gauges = r#"gauges: {"hunger": (max: 100, start: 95)},"#;
    let does = r#"(name: "eat", by: [low("hunger")], do: act(name: "graze", s: 1), then: [adds(gauge: "hunger", amount: 50)]),
                  (name: "wait", rank: -1, do: stand(s: 1))"#;
    let shipped = with(gauges, does);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    for _ in 0..5 * TICK_HZ {
        game.tick();
    }
    assert_eq!((game.does(), game.gauge(0)), ("wait", 95_000));
    let set = |mind: &mut Mind, ask: &Ask<'_>| {
        (ask.rules.gauges).set(&mut mind.inner.needs, 0, 20_000, ask.now)
    };
    game.asked(set);
    for _ in 0..2 * TICK_HZ {
        game.tick();
    }
    assert_eq!(game.does(), "eat");
    assert_eq!(game.shown.act.as_ref().unwrap().as_str(), "graze");
    for _ in 0..6 * TICK_HZ {
        game.tick();
    }
    assert_eq!((game.does(), game.gauge(0)), ("wait", 100_000));
}

#[test]
fn it_goes_onto_the_blocks_it_wants_or_rests() {
    let does = r#"(name: "seek", do: go_to(blocks: ["mossholm_survival:dirt"], within: 10), then: [act(name: "graze", s: 100)])"#;
    let shipped = one(does);
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    let mut world = field();
    for (x, z) in (5..9).flat_map(|x| (-3..3).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, -1, z), dirt);
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    for _ in 0..60 * TICK_HZ {
        game.tick();
    }
    assert!(game.shown.act.is_some(), "{:?}", game.state.pos);
    let under = game.state.pos.block();
    assert_eq!(
        game.world.block(BlockPos::new(under.x, -1, under.z)),
        Some(dirt)
    );

    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.think();
    assert_eq!(game.does(), "");
    assert!(game.mind.rests[0] >= game.now + FAILED_REST);
}

/// A field with a wall three high before the origin, `half` cells to either side, and the blocks of [`SEEKS`]
/// behind it.
fn walled(shipped: &Shipped, half: i32) -> VoxelWorld {
    let mut world = field();
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    for (x, z) in (5..9).flat_map(|x| (-3..3).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, -1, z), dirt);
    }
    for (y, z) in (0..3).flat_map(|y| (-half..=half).map(move |z| (y, z))) {
        world.set_block(BlockPos::new(3, y, z), shipped.stone());
    }
    world
}

const SEEKS: &str = r#"(name: "seek", do: go_to(blocks: ["mossholm_survival:dirt"], within: 10), then: [act(name: "graze", s: 100)])"#;

#[test]
fn it_goes_round_a_wall() {
    let shipped = one(SEEKS);
    let mut game = Game::new(&shipped, walled(&shipped, 8), feet(0, 0, 0));
    for _ in 0..60 * TICK_HZ {
        game.tick();
    }
    assert!(game.shown.act.is_some(), "{:?}", game.state.pos);
    assert!(game.state.pos.x > 5 * U, "{:?}", game.state.pos);
    assert!(game.searches >= 1);
}

/// Shut in, it looks for a way once, and not again for a good while.
#[test]
fn it_gives_up_what_it_has_no_way_to() {
    let shipped = one(SEEKS);
    let mut world = walled(&shipped, 3);
    for y in 0..3 {
        for along in -3..=3 {
            for (x, z) in [(-3, along), (along, -3), (along, 3)] {
                world.set_block(BlockPos::new(x, y, z), shipped.stone());
            }
        }
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    for _ in 0..5 * TICK_HZ {
        game.tick();
    }
    assert_eq!((game.does(), game.searches), ("", 1));
    assert!(game.mind.rests[0] > game.now + 4 * u64::from(TICK_HZ));
}

/// What it was told of is not what is there: it looks again, three times in all.
#[test]
fn a_way_that_is_shut_is_looked_for_again() {
    let shipped = one(SEEKS);
    let mut game = Game::new(&shipped, walled(&shipped, 8), feet(0, 0, 0));
    game.answers = Answers::Straight;
    for _ in 0..30 * TICK_HZ {
        game.tick();
        if game.searches > 0 && game.does().is_empty() {
            break;
        }
    }
    assert_eq!((game.does(), game.searches), ("", 3));
    assert!(game.state.pos.x < 3 * U);
}

/// A server that has too much to do answers late, or not at all.
#[test]
fn it_does_not_wait_for_ever() {
    let shipped = one(SEEKS);
    let mut game = Game::new(&shipped, walled(&shipped, 8), feet(0, 0, 0));
    game.answers = Answers::Never;
    while game.searches == 0 {
        game.tick();
        assert!(game.now < 10 * u64::from(TICK_HZ), "it asks for nothing");
    }
    for _ in 0..4 * TICK_HZ {
        game.tick();
        assert_eq!(game.input.buttons, 0, "it stands");
    }
    assert_eq!(game.does(), "seek");
    for _ in 0..2 * TICK_HZ {
        game.tick();
    }
    assert_eq!(game.does(), "");
}

/// Shut in on three sides, with who it flees at the fourth: it runs past them.
#[test]
fn one_that_is_boxed_in_finds_the_way_out() {
    let shipped = with(
        "senses: (sees: (range: 40)),",
        r#"(name: "flee", do: flee(from: player, to: 14))"#,
    );
    let mut world = field();
    for y in 0..3 {
        for x in -3..=9 {
            for z in [-4, 4] {
                world.set_block(BlockPos::new(x, y, z), shipped.stone());
            }
        }
        for z in -4..=4 {
            world.set_block(BlockPos::new(-3, y, z), shipped.stone());
        }
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    let met = player(feet(3, 0, 0));
    game.near = vec![met];
    let mut far = 0.0_f32;
    for _ in 0..60 * TICK_HZ {
        game.tick();
        far = far.max(apart(game.state.pos, met.feet));
    }
    assert!(far >= 13.0, "{far}");
}

/// It comes near who it is drawn to, and looks at them.
#[test]
fn it_comes_near_and_no_nearer() {
    let does = r#"(name: "follow", do: approach(who: player, stops: 3), then: [look_at(who: player, s: 100)])"#;
    let shipped = with("senses: (sees: (range: 30)),", does);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let met = player(feet(12, 0, 5));
    game.near = vec![met];
    for _ in 0..40 * TICK_HZ {
        game.tick();
    }
    let far = apart(game.state.pos, met.feet);
    assert!((1.5..=3.0).contains(&far), "{far}");
    assert_eq!(game.shown.looks_at, Some(met.who));
    // Its body faces them, within what is not worth turning for.
    let way =
        super::super::way::yaw_to(met.feet.x - game.state.pos.x, met.feet.z - game.state.pos.z);
    let off = way
        .wrapping_sub(game.input.yaw)
        .cast_signed()
        .unsigned_abs();
    assert!(off <= 2048, "{off}");
}

/// One of a higher rank that may begin and cannot, for there is no such place: what it does goes to its end.
#[test]
fn a_higher_one_that_cannot_be_begun_cuts_nothing() {
    let shipped = with(
        r#"gauges: { "hunger": (max: 100, start: 10) },"#,
        r#"
        (name: "seek", rank: 1, do: go_to(blocks: ["mossholm_survival:moss_block"], within: 8)),
        (name: "eat", do: act(name: "graze", s: 8), then: [adds(gauge: "hunger", amount: 20)], again_s: 3600),
        "#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    for _ in 0..20 * TICK_HZ {
        game.tick();
    }
    assert_eq!(game.gauge(0), 30_000);
}

/// Why it does what it does names every deed, gauge and other.
#[test]
fn it_says_why() {
    let shipped = with(
        FEARS,
        r#"(name: "wait", do: stand(s: 100)), (name: "never", when: in_fluid, do: stand(s: 1))"#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.near = vec![player(feet(0, 0, -5))];
    game.think();
    let lines = game.asked(|mind, ask| mind.why(ask, |_| "somebody".to_owned()));
    let text = lines.join("\n");
    for part in [
        "does wait for 0.0 s: stand",
        "fear",
        "knows somebody at 5 blocks",
        "never (rank 0): its `when`",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Two needs of one rank whose worths cross: what it does goes to its end, whatever they do meanwhile.
    #[test]
    fn it_never_wavers_between_two_needs(one_need in 0..100_000, other in 0..100_000, seed in any::<u64>()) {
        let gauges = r#"
            gauges: {
                "hunger": (max: 100, start: 50, changes: [(each_s: -1)]),
                "sleep": (max: 100, start: 50, changes: [(each_s: -1)]),
            },
        "#;
        let does = r#"
            (name: "eat", by: [low("hunger")], do: act(name: "graze", s: 3), then: [adds(gauge: "hunger", amount: 30)]),
            (name: "nap", by: [low("sleep")], do: sleep(s: 3), then: [adds(gauge: "sleep", amount: 30)]),
        "#;
        let shipped = with(gauges, does);
        let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
        game.mind.draws = Draws::new(seed);
        game.asked(|mind, ask| {
            for (number, value) in [(0, one_need), (1, other)] {
                ask.rules.gauges.set(&mut mind.inner.needs, number, value, ask.now);
            }
        });
        let (mut was, mut since) = ("", 0);
        for _ in 0..60 * TICK_HZ {
            game.tick();
            let does = game.does();
            if does != was {
                let long = game.now - since;
                prop_assert!(was.is_empty() || long >= 3 * u64::from(TICK_HZ), "{was} for {long} ticks");
                (was, since) = (does, game.now);
            }
        }
    }
}
