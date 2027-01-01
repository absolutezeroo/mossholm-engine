//! What a mind decides: which deed, and how its body goes over what stands in its way.

use std::collections::BTreeSet;

use game_content::creatures::Pace;
use game_protocol::PlayerId;
use game_sim::{BodyMotion, HOUR, MoveAbilities, VoxelWorld, step_player};
use game_voxel::{BlockId, BlockPos, SUB_BLOCK_UNITS};
use proptest::prelude::*;

use super::super::paths::{self, Goal, search};
use super::super::rules::Whom;
use super::super::senses::trust_in;
use super::super::tests::{MORNING, Shipped, feet, field, shipped_and};
use super::*;

mod clings;
mod flight;
mod strokes;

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

/// What it breaks is against it and ahead of it, the lowest first; what it opens keeps it from going on besides.
#[test]
fn it_works_on_what_stands_against_it() {
    let shipped = one(r#"(name: "wait", do: stand(s: 1))"#);
    let named = |name: &str| shipped.blocks.id_of(name).unwrap();
    let mut world = field();
    let (wall, plant) = (
        named("mossholm_survival:stone"),
        named("mossholm_survival:dandelion"),
    );
    // To the east, and behind it.
    for at in [(1, 0, 0), (1, 1, 0), (1, 2, 0), (2, 0, 0), (-1, 0, 0)] {
        world.set_block(BlockPos::new(at.0, at.1, at.2), wall);
    }
    world.set_block(BlockPos::new(0, 0, 0), plant);
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    let mut against = |block: BlockId, in_way: bool| {
        let kinds = BTreeSet::from([shipped.blocks.block_type(block).unwrap()]);
        let east = super::super::way::yaw_to(U, 0);
        let found = game.asked(|_, ask| (ask.around).against(feet(0, 0, 0), east, &kinds, in_way));
        assert!(found.iter().all(|(_, there)| *there == block));
        found.into_iter().map(|(at, _)| at).collect::<Vec<_>>()
    };
    let ahead = [BlockPos::new(1, 0, 0), BlockPos::new(1, 1, 0)];
    assert_eq!(against(wall, false), ahead, "as high as it is");
    assert_eq!(against(wall, true), ahead);
    assert_eq!(against(plant, false), [BlockPos::new(0, 0, 0)]);
    assert_eq!(against(plant, true), [], "it stops nothing");
}

/// A door is in the way while it is shut, whichever side its leaf is on, and no longer once it is open.
#[test]
fn a_door_is_in_the_way_from_both_sides() {
    let file = r#"(body: "raccoon", does: [(name: "wait", do: stand(s: 1))])"#;
    let shipped = shipped_and(&[("one.ron", file)]);
    let east = super::super::way::yaw_to(U, 0);
    for facing in ["east", "west"] {
        for open in [false, true] {
            let state = format!("facing={facing},open={open},part=0,powered=false");
            let name = format!("mossholm_survival:oak_door[{state}]");
            let door = shipped.blocks.id_of(&name).unwrap();
            let mut world = field();
            for part in [0, 1] {
                let there = shipped.blocks.as_part(door, part).unwrap();
                world.set_block(BlockPos::new(1, part.into(), 0), there);
            }
            let mut game = Game::new(&shipped, world, feet(0, 0, 0));
            let kinds = BTreeSet::from([shipped.blocks.block_type(door).unwrap()]);
            let found =
                game.asked(|_, ask| (ask.around).against(feet(0, 0, 0), east, &kinds, true));
            assert_eq!(found.is_empty(), open, "{name}");
        }
    }
}

/// What strikes it, or what another tells it of, is in the light it was last seen in.
#[test]
fn the_light_on_another_is_kept_until_the_next_look() {
    let shipped = with(
        "senses: (sees: (range: 16)),",
        r#"(name: "wait", do: stand(s: 1000))"#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let there = player(feet(0, 0, -3));
    game.near = vec![Met {
        lit: Some(3),
        ..there
    }];
    game.think();
    let lit = |game: &Game<'_>| {
        let inner = &game.mind.inner;
        inner
            .knows(there.who)
            .and_then(|known| inner.light_on(known))
    };
    assert_eq!(lit(&game), Some(3));
    game.mind.inner.struck(Some(there), game.now + 1);
    assert_eq!(lit(&game), Some(3));
    game.mind.inner.learn(there, game.now + 1000);
    assert_eq!(lit(&game), Some(3));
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
    over: Over<'static>,
    /// The light where it is.
    lit: Option<u8>,
    /// Those around it, and of its group.
    near: Vec<Met>,
    herd: Herd,
    /// The calls it made.
    called: Vec<(usize, Option<Met>)>,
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
            abilities: MoveAbilities::OF_CREATURES,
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
            over: MORNING,
            lit: None,
            near: Vec::new(),
            herd: Herd::default(),
            called: Vec::new(),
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
            over: self.over,
            wet: around.wet(self.state.pos).unwrap_or(Wet::Dry),
            lit: self.lit,
        };
        then(&mut self.mind, &ask)
    }

    fn think(&mut self) {
        let (at, input) = (self.state.pos, self.input);
        let near: Vec<_> = (self.near.iter())
            .map(|met| (apart(met.feet, at), *met))
            .collect();
        let looks = self.mind.looks(self.rules(), self.now);
        let about = looks.then_some(About {
            near,
            again: 8,
            herd: self.herd,
            over: None,
        });
        let thought = self.asked(|mind, ask| mind.think(ask, input, true, about));
        self.called.extend(thought.calls);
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
            about: None,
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
        half: 1229,
        loud: 8.0,
        works: 24.0,
        sneaks: false,
        is_nothing: false,
        lit: None,
        holds: None,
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
    let mut ways = BTreeSet::new();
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
    fear_in(FEARS, met, change)
}

/// The same for one that senses and feels as `fears` says.
fn fear_in(fears: &str, met: Met, change: impl Fn(&Shipped, &mut VoxelWorld)) -> i32 {
    let shipped = with(fears, r#"(name: "wait", do: stand(s: 100))"#);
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
    let through = |z| fear_of(player(feet(0, 0, z)), wall);
    assert!(through(-3) > 0, "heard through it");
    assert_eq!(through(-5), 0, "half as far");
    let dark = |z| Met {
        lit: Some(4),
        ..silent(z)
    };
    let least = |z| Met {
        lit: Some(9),
        ..silent(z)
    };
    assert!(fear_of(dark(-5), open) > 0);
    assert_eq!(fear_of(dark(-10), open), 0, "the dark leaves half");
    assert!(fear_of(least(-10), open) > 0, "in light enough");
    let sneaks = |z| Met {
        sneaks: true,
        ..silent(z)
    };
    assert!(fear_of(sneaks(-5), open) > 0);
    assert_eq!(fear_of(sneaks(-10), open), 0, "seen from half as far");
}

/// What a wall, the dark and sneaking take from its senses is for its file to say.
#[test]
fn what_its_senses_lose_is_as_its_file_says() {
    let keen = FEARS
        .replace("angle: 180", "angle: 180, sneaking: 1, lit: (0, 4)")
        .replace("hears: 1", "hears: 1, through_walls: 1");
    let open = |_: &Shipped, _: &mut VoxelWorld| {};
    let wall = |shipped: &Shipped, world: &mut VoxelWorld| {
        for y in 0..4 {
            across_z(world, -2, y, shipped.stone());
        }
    };
    let walks = player(feet(0, 0, -5));
    assert_eq!(fear_of(walks, wall), 0);
    assert!(fear_in(&keen, walks, wall) > 0, "as well through a wall");
    let silent = Met {
        loud: 0.0,
        ..player(feet(0, 0, -10))
    };
    let sneaks = Met {
        sneaks: true,
        ..silent
    };
    assert_eq!(fear_of(sneaks, open), 0);
    assert!(fear_in(&keen, sneaks, open) > 0, "as far when it sneaks");
    let dark = Met {
        lit: Some(4),
        ..silent
    };
    assert_eq!(fear_of(dark, open), 0);
    assert!(fear_in(&keen, dark, open) > 0, "light enough for it");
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
fn a_light_sleeper_hears_as_well_as_awake() {
    let fears = FEARS.replace("hears: 1", "hears: 1, asleep: 1");
    let shipped = with(&fears, r#"(name: "sleep", do: sleep(s: 100))"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.think();
    assert_eq!(game.shown.act.as_ref().unwrap().as_str(), "sleep");
    game.near = vec![player(feet(0, 0, -6))];
    for _ in 0..10 * TICK_HZ {
        game.tick();
    }
    assert!(game.gauge(0) > 0);
}

/// It knows where one was for as long as its file says, ten seconds without a word of it.
#[test]
fn it_remembers_as_long_as_its_file_says() {
    let knows_after = |senses: &str, s: u32| {
        let shipped = with(senses, r#"(name: "wait", do: stand(s: 100))"#);
        let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
        game.near = vec![player(feet(0, 0, -4))];
        for _ in 0..TICK_HZ {
            game.tick();
        }
        assert_eq!(game.mind.inner.knows.len(), 1);
        game.near.clear();
        for _ in 0..s * TICK_HZ {
            game.tick();
        }
        game.mind.inner.knows.len()
    };
    let plain = "senses: (sees: (range: 16)),";
    assert_eq!((knows_after(plain, 8), knows_after(plain, 12)), (1, 0));
    let short = "senses: (sees: (range: 16), remembers_s: 2),";
    assert_eq!((knows_after(short, 1), knows_after(short, 4)), (1, 0));
    let long = "senses: (sees: (range: 16), remembers_s: 20),";
    assert_eq!((knows_after(long, 18), knows_after(long, 22)), (1, 0));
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
        game.over = Over::at(12 * HOUR + HOUR / 2);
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
        game.over = Over::at(hour * HOUR);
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

/// One that goes straight asks for no way, and does something else.
#[test]
fn one_that_goes_straight_gives_up_before_a_wall() {
    let shipped = with("ways: (straight: true),", SEEKS);
    let mut game = Game::new(&shipped, walled(&shipped, 8), feet(0, 0, 0));
    for _ in 0..60 * TICK_HZ {
        game.tick();
    }
    assert!(game.shown.act.is_none() && game.state.pos.x < 3 * U);
    assert_eq!(game.searches, 0);
    // With nothing before it, it gets there.
    let mut free = Game::new(&shipped, field(), feet(0, 0, 0));
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    for (x, z) in (5..9).flat_map(|x| (-3..3).map(move |z| (x, z))) {
        free.world.set_block(BlockPos::new(x, -1, z), dirt);
    }
    for _ in 0..60 * TICK_HZ {
        free.tick();
    }
    assert!(free.shown.act.is_some(), "{:?}", free.state.pos);
}

/// It looks about it as seldom as its file says, whatever is near.
#[test]
fn one_that_is_to_look_seldom_does() {
    let looks = |senses: &str| {
        let shipped = with(senses, r#"(name: "wait", do: stand(s: 1000))"#);
        let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
        let mut looked = BTreeSet::new();
        for _ in 0..30 * TICK_HZ {
            game.tick();
            looked.insert(game.mind.inner.looks);
        }
        looked.len()
    };
    let (often, seldom) = (
        looks("senses: (hears: 1),"),
        looks("senses: (hears: 1, every_s: 3),"),
    );
    // Every three seconds, and the first time.
    assert!((10..=12).contains(&seldom), "{seldom}");
    assert!(often > 2 * seldom, "{often}");
}

/// Shut in, it looks for a way once, and not again for a good while; nor does one that is to flee once it has been there.
#[test]
fn it_gives_up_what_it_has_no_way_to() {
    const RAIDS: &str = r#"(name: "raid", do: go_to(blocks: ["mossholm_survival:dirt"], within: 10), then: [flee(from: player, to: 8)])"#;
    for does in [SEEKS, RAIDS] {
        // Who flees from somebody has to sense them.
        let shipped = with("senses: (hears: 1),", does);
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

/// The way out it runs for is shut before it is there, and another is opened behind it: it takes that one.
#[test]
fn one_whose_way_out_is_shut_finds_the_new_one() {
    let shipped = with(
        "senses: (sees: (range: 40)),",
        r#"(name: "flee", do: flee(from: player, to: 14))"#,
    );
    let mut world = field();
    let walls = (-3..=9).flat_map(|x| [(x, -4), (x, 4)]);
    let walls = walls.chain((-4..=4).map(|z| (-3, z)));
    for (x, z) in walls {
        for y in 0..3 {
            world.set_block(BlockPos::new(x, y, z), shipped.stone());
        }
    }
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    let met = player(feet(3, 0, 0));
    game.near = vec![met];
    let (mut shut, mut far) = (false, 0.0_f32);
    for _ in 0..90 * TICK_HZ {
        game.tick();
        if !shut && game.state.pos.x > 5 * U {
            shut = true;
            for y in 0..3 {
                for z in -4..=4 {
                    game.world
                        .set_block(BlockPos::new(9, y, z), shipped.stone());
                }
                for x in -2..=0 {
                    game.world.set_block(BlockPos::new(x, y, 4), BlockId::AIR);
                }
            }
        }
        far = far.max(apart(game.state.pos, met.feet));
    }
    assert!(shut, "it never ran for the first");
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

/// The steps of a deed are about one: another that crosses its way and comes nearer changes nothing. Once it is
/// forgotten, and not before, they are about another; where it went meanwhile is not known.
#[test]
fn a_deed_keeps_to_the_one_it_began_with() {
    let looks = r#"(name: "watch", do: look_at(who: player, s: 2),
        then: [look_at(who: player, s: 100), look_at(who: player, s: 100)])"#;
    let shipped = with("senses: (sees: (range: 30)),", looks);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let at = |number, z| Met {
        who: Other::Player(PlayerId::new(number).unwrap()),
        ..player(feet(0, 0, z))
    };
    let (first, second) = (at(1, 5).who, at(2, 9).who);
    let seen = |game: &mut Game<'_>, s: u32| {
        for _ in 0..s * TICK_HZ {
            game.tick();
        }
        (game.mind.doing.unwrap().step, game.shown.looks_at)
    };
    game.near = vec![at(1, 5), at(2, 9)];
    assert_eq!(seen(&mut game, 1), (0, Some(first)));
    // They cross between two steps.
    game.near = vec![at(1, 9), at(2, 3)];
    assert_eq!(seen(&mut game, 3), (1, Some(first)));
    let why = game.asked(|mind, ask| mind.why(ask, |who| format!("{who:?}")));
    assert!(
        why[0].contains(&format!("look_at about {first:?}")),
        "{why:?}"
    );
    // It is gone: remembered where it was, then forgotten.
    game.near = vec![at(2, 3)];
    assert_eq!(seen(&mut game, 5), (1, Some(first)));
    let known = *game.mind.inner.knows(first).unwrap();
    assert_eq!(known.met.feet, feet(0, 0, 9));
    assert_eq!(seen(&mut game, 7), (2, Some(second)));
    assert_eq!(game.mind.inner.knows(first), None);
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

/// What one says and heeds.
const TALKS: &str = r#"
    gauges: {"fear": (max: 100, start: 0)},
    senses: (sees: (range: 16), hears: 1),
    group: (),
    calls: {"alarm": (about: player), "here": ()},
"#;

fn call(shipped: &Shipped, call: &str, about: Option<Met>) -> Heard {
    Heard {
        call: game_protocol::ActName::new(call).unwrap(),
        kind: shipped.kinds.named("one").unwrap(),
        about,
    }
}

#[test]
fn it_says_by_itself_what_is_due_and_nothing_asleep() {
    let voice = r#"voice: [(call: "here", every_s: 2)],"#;
    let counts = |does: &str| {
        let shipped = with(&format!("{TALKS} {voice}"), does);
        let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
        for _ in 0..60 * TICK_HZ {
            game.tick();
        }
        game.called.len()
    };
    let awake = counts(r#"(name: "wait", do: stand(s: 1000))"#);
    // Every two seconds, and what it takes to think of it.
    assert!((20..=31).contains(&awake), "{awake}");
    assert_eq!(counts(r#"(name: "wait", do: sleep(s: 1000))"#), 0);
}

/// Who it is about must be known by itself: what a call told is not told again.
#[test]
fn an_alarm_is_not_passed_on() {
    let voice = r#"voice: [(call: "alarm", every_s: 1)], heeds: [(call: "alarm", gauge: "fear", adds: 30)],"#;
    let shipped = with(
        &format!("{TALKS} {voice}"),
        r#"(name: "wait", do: stand(s: 1000))"#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let far = player(feet(0, 0, 30));
    for _ in 0..4 * TICK_HZ {
        game.tick();
    }
    game.mind.hear(call(&shipped, "alarm", Some(far)));
    // Another call is nothing to it.
    game.mind.hear(call(&shipped, "here", None));
    for _ in 0..4 * TICK_HZ {
        game.tick();
    }
    assert_eq!(game.gauge(0), 30_000);
    let knows = game.mind.inner.knows.clone();
    assert!(matches!(&knows[..], [known] if known.told && known.met.feet == far.feet));
    assert_eq!(game.called, []);
    // It sees them itself.
    game.near = vec![player(feet(0, 0, -4))];
    for _ in 0..4 * TICK_HZ {
        game.tick();
    }
    assert!(!game.called.is_empty());
    assert!((game.called.iter()).all(|(_, about)| about.unwrap().feet == feet(0, 0, -4)));
}

#[test]
fn no_more_calls_wait_than_a_few() {
    let shipped = with(TALKS, r#"(name: "wait", do: stand(s: 1000))"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let mind = game.mind.clone();
    for _ in 0..100 {
        game.mind.hear(call(&shipped, "alarm", None));
    }
    let many = game.mind.clone();
    game.mind.hear(call(&shipped, "alarm", None));
    assert!(game.mind == many && game.mind != mind);
}

/// It comes when its leader is far, goes aside when it is too near, and stands between the two.
#[test]
fn it_follows_from_neither_too_near_nor_too_far() {
    let shipped = with(
        TALKS,
        r#"(name: "follow", do: follow(who: leader, least: 3, most: 8, s: 1000)),
           (name: "alone", rank: -1, do: stand(s: 1))"#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let leads = |x| Herd {
        leader: Some(Met {
            who: Other::Creature(game_protocol::CreatureId(9)),
            kind: shipped.kinds.named("one"),
            ..player(feet(x, 0, 0))
        }),
        mate: None,
        parent: None,
        young: None,
        partner: None,
        count: 2,
        is_new: true,
    };
    let away = |game: &mut Game<'_>, x: i32| {
        game.herd = leads(x);
        for _ in 0..30 * TICK_HZ {
            game.tick();
        }
        apart(game.state.pos, feet(x, 0, 0))
    };
    let far = away(&mut game, 20);
    assert!((3.0..=8.0).contains(&far), "{far}");
    assert_eq!((game.does(), game.input.buttons), ("follow", 0));
    // It comes upon it.
    let stood = game.state.pos.block().x;
    let far = away(&mut game, stood);
    assert!((2.5..=8.0).contains(&far), "{far}");
    game.herd = Herd::default();
    for _ in 0..3 * TICK_HZ {
        game.tick();
    }
    assert_eq!(game.does(), "alone");
}

/// A roof over the cells from `(6, -3)` to `(10, 3)`.
fn roofed(shipped: &Shipped) -> VoxelWorld {
    let mut world = field();
    for (x, z) in (6..=10).flat_map(|x| (-3..=3).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 3, z), shipped.stone());
    }
    world
}

const SHELTERS: &str = r#"(name: "shelter", rank: 1, when: all([weather(["mossholm_survival:rain"]), under_sky]), do: to_cover(within: 14)),
    (name: "wait", do: stand(s: 1))"#;

#[test]
fn it_goes_out_of_the_rain_where_the_sky_is_hidden() {
    let sky = crate::world::ServerSky::default();
    // What it is asked with lives as long as the test.
    let sky: &'static _ = Box::leak(Box::new(sky));
    let shipped = with("senses: (hears: 1),", SHELTERS);
    let ends = |weather| {
        let mut game = Game::new(&shipped, roofed(&shipped), feet(0, 0, 0));
        game.over = Over {
            weather: Some(weather),
            sky: Some(sky),
            ..MORNING
        };
        for _ in 0..60 * TICK_HZ {
            game.tick();
        }
        game.asked(|_, ask| ask.is_under_sky())
    };
    assert!(ends("mossholm_survival:clear"));
    assert!(!ends("mossholm_survival:rain"));
}

/// Nothing hides the sky: it tries, and does something else.
#[test]
fn it_does_something_else_when_there_is_no_cover() {
    let sky: &'static _ = Box::leak(Box::new(crate::world::ServerSky::default()));
    let shipped = with("senses: (hears: 1),", SHELTERS);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.over = Over {
        weather: Some("mossholm_survival:rain"),
        sky: Some(sky),
        ..MORNING
    };
    for _ in 0..10 * TICK_HZ {
        game.tick();
    }
    assert_eq!(game.does(), "wait");
}

#[test]
fn it_tells_the_light_and_how_many_it_is_with() {
    let shipped = with(
        TALKS,
        r#"(name: "dark", rank: 2, when: lit(most: 6), do: stand(s: 0.1)),
           (name: "many", rank: 1, when: group_of(3), do: stand(s: 0.1)),
           (name: "wait", do: stand(s: 0.1))"#,
    );
    assert!(rules_of(&shipped).lit);
    let does = |lit, count| {
        let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
        game.lit = Some(lit);
        game.herd.count = count;
        for _ in 0..TICK_HZ {
            game.tick();
        }
        game.does()
    };
    assert_eq!(
        [does(6, 0), does(7, 0), does(15, 2), does(15, 3)],
        ["dark", "wait", "wait", "many"]
    );
}

/// Two in one place: one goes out of the other, and stands again.
#[test]
fn it_steps_out_of_the_body_of_another() {
    let shipped = with(
        "senses: (hears: 1),",
        r#"(name: "wait", do: stand(s: 1000))"#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    game.tick();
    let (now, over) = (game.now, feet(0, 0, 0));
    game.mind.stands_in(Some(over), now);
    game.next = 0;
    for _ in 0..3 * TICK_HZ {
        game.tick();
    }
    let far = apart(game.state.pos, over);
    assert!((0.3..3.0).contains(&far), "{far}");
    assert_eq!((game.does(), game.input.buttons), ("wait", 0));
}

/// A stranger is feared, one that is trusted is not, and who is which changes with the trust alone.
#[test]
fn it_fears_strangers_alone() {
    let shipped = with(
        r#"gauges: { "fear": (max: 100, start: 0) }, senses: (sees: (range: 20)),
            feels: [(of: stranger(30), gauge: "fear", within: 10, each_s: 0, at_once: 20)],"#,
        r#"(name: "greets", when: knows(who: trusted(30)), do: look_at(who: trusted(30), s: 5)),
            (name: "stands", weight: 0.1, do: stand(s: 1))"#,
    );
    for (trust, fear, greets) in [
        (0, 20_000, false),
        (29_999, 20_000, false),
        (30_000, 0, true),
    ] {
        let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
        let who = PlayerId::new(1).unwrap();
        game.mind.inner.trust(who, trust, 7);
        game.near = vec![player(feet(0, 0, -4))];
        game.think();
        assert_eq!(game.mind.gauge(game.rules(), 0, game.now), fear, "{trust}");
        let knows = game.asked(|mind, ask| {
            let trusted = Whom::Trusted(30_000);
            mind.inner.find(&trusted, ask).is_some()
        });
        assert_eq!(knows, greets, "{trust}");
    }
}

/// Trust stays within its bounds; one of whom nothing is left is forgotten, and past the most, who is trusted least.
#[test]
fn it_trusts_a_few_players_and_forgets_the_least() {
    let shipped = one(r#"(name: "stands", do: stand(s: 1))"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let inner = &mut game.mind.inner;
    let id = |number| PlayerId::new(number).unwrap();
    inner.trust(id(1), 90_000, 1);
    inner.trust(id(1), 90_000, 2);
    assert_eq!(trust_in(&inner.trusts, id(1)), 100_000);
    inner.trust(id(1), -100_000, 3);
    inner.trust(id(2), -5, 3);
    assert_eq!(inner.trusts, []);
    for number in 1..=8 {
        inner.trust(id(number), 1000 + 10 * number as i32, number.into());
    }
    // Less than all of them: it still comes in, for the least of those that were there.
    inner.trust(id(9), 5, 50);
    assert_eq!(inner.trusts.len(), 8);
    assert_eq!(
        (
            trust_in(&inner.trusts, id(1)),
            trust_in(&inner.trusts, id(9))
        ),
        (0, 5)
    );
}

/// A deed that is asked for is never drawn, and cuts none of a higher rank.
#[test]
fn what_is_asked_for_begins_unless_it_is_at_something_graver() {
    let shipped = with(
        r#"takes: [(name: "fed", does: "chews")],"#,
        r#"(name: "stands", rank: 3, do: stand(s: 60)),
            (name: "chews", rank: 5, asked: true, do: act(name: "graze", s: 2)),
            (name: "grave", rank: 9, asked: false, when: in_fluid, do: stand(s: 60))"#,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let who = PlayerId::new(1).unwrap();
    game.think();
    assert_eq!(game.mind.doing.unwrap().deed, 0);
    let rule = &game.rules().takes[0];
    let touch = |game: &mut Game<'_>| {
        let rules = game.rules();
        game.mind.touched(rules, rule, (who, None), (game.now, 0));
        game.think();
    };
    touch(&mut game);
    assert_eq!(game.mind.doing.unwrap().deed, 1);
    // As if it were at the graver one.
    let doing = game.mind.doing.as_mut().unwrap();
    (doing.deed, doing.until) = (2, game.now + 1000);
    touch(&mut game);
    assert_eq!(game.mind.doing.unwrap().deed, 2);
}

/// Who holds what it wants is told from the others, whichever is nearer.
#[test]
fn it_knows_who_holds_its_food() {
    let shipped = with(
        "senses: (sees: (range: 20)),",
        r##"(name: "comes", do: approach(who: holding(["mossholm_survival:hay"]), stops: 2))"##,
    );
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let hay = shipped.items.id_of("mossholm_survival:hay");
    let holds = Met {
        who: Other::Player(PlayerId::new(2).unwrap()),
        holds: hay,
        ..player(feet(0, 0, -9))
    };
    game.near = vec![player(feet(0, 0, -3)), holds];
    game.think();
    let doing = game.mind.doing.unwrap();
    assert_eq!(doing.about, Some(holds.who));
}
