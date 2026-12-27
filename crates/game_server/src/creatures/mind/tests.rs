//! What a mind decides: which deed, and how its body goes over what stands in its way.

use game_sim::{VoxelWorld, step_player};
use game_voxel::{BlockId, BlockPos};

use super::super::tests::{Shipped, feet, field, shipped_and};
use super::*;

const U: i32 = SUB_BLOCK_UNITS;

/// A body of the game's `cow`, with the deeds of `does`.
fn one(does: &str) -> (Shipped, Vec<Deed>) {
    let shipped = shipped_and(&[("one.ron", &format!(r#"(body: "cow", does: [{does}])"#)[..])]);
    let kind = shipped
        .kinds
        .get(shipped.kinds.named("one").unwrap())
        .unwrap();
    let does = kind.does.clone();
    (shipped, does)
}

/// How often each of `does` is begun by a mind asked `times` times once what it did is over.
fn begun(does: &str, times: u64) -> Vec<usize> {
    let (shipped, does) = one(does);
    let world = field();
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    let mut counts = vec![0; does.len()];
    for time in 0..times {
        game.mind.doing = None;
        // Far apart: every rest is over.
        game.now = time * 1_000_000;
        game.think(&does);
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
            mind: Mind::new(3),
            state,
            input: MoveInput::default(),
            now: 1,
            next: 0,
        }
    }

    fn body(&self) -> &'a BodyMotion {
        let kind = self.shipped.kinds.named("one").unwrap();
        let kind = self.shipped.kinds.get(kind).unwrap();
        self.shipped
            .bodies
            .motion(Some(&kind.body_in(self.state.posture)))
    }

    fn think(&mut self, does: &[Deed]) {
        let body = self.body();
        let around = Around {
            world: &self.world,
            blocks: &self.shipped.blocks,
            body,
        };
        let held = (&self.state, self.input);
        let thought = self.mind.think(does, &around, held, (self.now, true));
        (self.input, self.next) = (thought.input, thought.next);
    }

    fn tick(&mut self, does: &[Deed]) {
        self.now += 1;
        if self.next <= self.now {
            self.think(does);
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

    /// Sends it to the middle of the cell `(x, z)`.
    fn go(&mut self, x: i32, z: i32) {
        self.mind.doing = Some(Doing {
            deed: 0,
            until: self.now + 10_000,
            act: Act::Goes {
                to: (x * U + U / 2, z * U + U / 2),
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

const ROAM: &str = r#"(name: "roam", do: wander(within: 9), again_s: 3600)"#;

/// Walks one towards `(8, 0)` from the origin in a field that `change` changed; where it stopped.
fn walked(change: impl Fn(&Shipped, &mut VoxelWorld)) -> game_voxel::SubBlockPos {
    let (shipped, does) = one(ROAM);
    let mut world = field();
    change(&shipped, &mut world);
    let mut game = Game::new(&shipped, world, feet(0, 0, 0));
    game.mind.rests = vec![u64::MAX];
    game.go(8, 0);
    for _ in 0..40 * TICK_HZ {
        game.tick(&does);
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
    let (shipped, does) = one(r#"(name: "wait", do: stand(s: 1), again_s: 4)"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let mut begins = Vec::new();
    for _ in 0..20 * TICK_HZ {
        let was = game.mind.doing;
        game.tick(&does);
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
    let (shipped, does) = one(r#"(name: "look", do: look_around(s: 30))"#);
    let mut game = Game::new(&shipped, field(), feet(0, 0, 0));
    let mut ways = std::collections::BTreeSet::new();
    for _ in 0..20 * TICK_HZ {
        game.tick(&does);
        ways.insert(game.input.yaw);
        assert_eq!(game.input.buttons, 0);
    }
    assert!(ways.len() > 5, "{ways:?}");
    assert_eq!(game.state.pos, feet(0, 0, 0));
}

/// Nothing to do, and beside what is not loaded: it asks again later, at no tick twice.
#[test]
fn it_always_thinks_again_later() {
    let (shipped, _) = one("");
    for at in [feet(0, 0, 0), feet(-64, 0, 0), feet(900, 0, 0)] {
        let mut game = Game::new(&shipped, field(), at);
        for _ in 0..50 {
            game.think(&[]);
            assert!(game.next > game.now);
            game.now = game.next;
        }
    }
}
