//! What a death says of what led to it, by the shipped content: harms at once and as time passed, added up and the
//! last first, the protections that ended, what its player may not see, and how far back it goes.

use game_content::blocks::{PackSource, load_packs};
use game_content::pack::parse_manifest;
use game_content::pack_rules::{HarmSource, StatusSource, load_harms, load_statuses};
use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
use game_sim::{Doing, GaugeNames, Move, Sway};

use super::super::harm::Hit;
use super::super::news::Source;
use super::*;
use crate::mechanisms::{FlowRules, TouchRules};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;
const HARMS: [(&str, &str); 4] = [
    ("blow.ron", r#"(takes_from: "m:life")"#),
    ("poison.ron", r#"(takes_from: "m:life")"#),
    ("thirst.ron", r#"(takes_from: "m:life")"#),
    ("dread.ron", r#"(takes_from: "m:calm")"#),
];
const STATUSES: [(&str, &str); 2] = [
    ("shell.ron", r#"(lasts_s: 9, resists: {"m:blow": 50})"#),
    ("warm.ron", r#"(lasts_s: 9, resists: {"m:dread": 50})"#),
];
const S: u64 = TICK_HZ as u64;

/// One player's gauges, 20 of life, of a pack where `shown` says who is told of it.
struct Game {
    gauges: Gauges,
    bodies: BodyRules,
    player: PlayerGauges,
    life: usize,
    calm: usize,
}

impl Game {
    fn new(shown: &str) -> Self {
        let engine = PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &ENGINE_BLOCK_FILES,
            tag_files: &[],
            item_files: &[],
            item_change_files: &[],
            projectile_files: &[],
            body_files: &[],
            body_change_files: &[],
            screen_files: &[],
            sky_files: &[],
            gauge_files: &[],
            gauge_change_files: &[],
            mode_files: &[],
            mode_change_files: &[],
            hand_files: &[],
        };
        let life = format!(
            r#"(max: 20, at_min: die, shown_to: {shown}, changes: [
                (each_s: -2, when: breathless, harm: "m:thirst"),
            ])"#
        );
        let pack = PackSource {
            dir: "content/m",
            manifest: MANIFEST,
            block_files: &[],
            gauge_files: &[("life.ron", life.as_str()), ("calm.ron", "(max: 20)")],
            ..engine
        };
        let loaded = load_packs(&[engine, pack]).unwrap();
        let manifest = parse_manifest(MANIFEST).unwrap();
        let harms = HarmSource {
            dir: "content/m",
            manifest: &manifest,
            files: &HARMS,
        };
        let harms = load_harms(&[harms], &loaded).unwrap();
        let statuses = StatusSource {
            dir: "content/m",
            manifest: &manifest,
            files: &STATUSES,
            changes: &[],
        };
        let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
        let touch = TouchRules::new(&loaded.rules.touch, &harms, &loaded.registry);
        let names = GaugeNames(loaded.gauges.table());
        let bodies = BodyRules::new(FlowRules::default().into(), touch.into(), &names)
            .with_statuses(&statuses, &names);
        let gauges = Gauges::new(&loaded.gauges);
        let player = PlayerGauges::entering(&gauges, &names, &[], 0);
        let [life, calm] = ["m:life", "m:calm"].map(|name| names.number(name).unwrap());
        Self {
            gauges,
            bodies,
            player,
            life,
            calm,
        }
    }

    fn go(&mut self, doing: Doing, now: u64) {
        self.player.go(&self.bodies, &self.gauges, doing, now);
    }

    fn harm(&mut self, name: &str, amount: i32, now: u64) {
        let hit = Hit {
            kind: self.bodies.touch.kind(name).unwrap(),
            amount,
            every: 0,
            source: Source::Block,
        };
        let PlayerGauges { held, harmed, .. } = &mut self.player;
        harmed.take(&self.bodies, &self.gauges, held, hit, now, false);
    }

    fn status(&self, name: &str) -> u16 {
        self.bodies.statuses.number(name).unwrap()
    }

    /// What is said of its death at `now`: a harm and how much it took, or the status that ended and nothing.
    fn told(&mut self, now: u64, seconds: u32) -> Vec<(String, Option<u32>, u16)> {
        let killer = (self.player).dies(&self.bodies, &self.gauges, now).unwrap();
        let recap = DeathRecap::of_seconds(seconds);
        let lines = (self.player).led_to_death(&self.bodies, &self.gauges, &killer, (now, recap));
        let line = |line: &DeathLine| match &line.what {
            DeathPart::Harm { harm, taken } => (harm.as_str().to_owned(), Some(*taken), line.ago_s),
            DeathPart::Ended { status } => (status.as_str().to_owned(), None, line.ago_s),
        };
        lines.as_slice().iter().map(line).collect()
    }
}

fn harm(name: &str, taken: u32, ago_s: u16) -> (String, Option<u32>, u16) {
    (format!("m:{name}"), Some(taken), ago_s)
}

/// Poisoned, struck twice with a protection that ends in between, and out of breath until nothing is left: what each
/// took makes up all there was, the one that killed first.
#[test]
fn a_death_says_what_led_to_it_the_last_first() {
    let mut game = Game::new("owner");
    let poison = Move {
        gauge: game.life,
        each_s: -500,
        harm: Some("m:poison".into()),
    };
    let sway = Sway {
        moves: vec![poison],
        ..Sway::default()
    };
    game.gauges.set_sway(&mut game.player.held, sway, 0);
    game.go(Doing::default(), 0);
    game.harm("m:blow", 2_000, S);
    game.go(Doing::default(), S + 1);
    let shell = game.status("m:shell");
    game.player.harmed.past.ended(shell, 2 * S);
    game.harm("m:blow", 3_000, 3 * S);
    game.go(Doing::default(), 3 * S + 1);
    // Four seconds of poison, and then it is over.
    game.gauges
        .set_sway(&mut game.player.held, Sway::default(), 4 * S);
    game.go(Doing::BREATHLESS, 4 * S);
    // 13 left, by 2 a second.
    let dead = 4 * S + 13 * S / 2;
    for now in 4 * S..dead {
        game.go(Doing::BREATHLESS, now);
        assert!(!game.player.emptied(&game.gauges, now), "{now}");
    }
    assert_eq!(
        game.told(dead, 30),
        [
            harm("thirst", 13_000, 0),
            harm("poison", 2_000, 6),
            harm("blow", 5_000, 7),
            ("m:shell".to_owned(), None, 8),
        ]
    );
    // As far back as the server says, and nothing at 0.
    assert_eq!(game.told(dead, 6), [harm("thirst", 13_000, 0)]);
    assert!(game.told(dead, 0).is_empty());
}

/// A gauge with nothing left gives no more, however long the harm goes on.
#[test]
fn what_is_taken_stops_where_nothing_is_left() {
    let mut game = Game::new("owner");
    game.go(Doing::BREATHLESS, 0);
    assert_eq!(game.told(25 * S, 30), [harm("thirst", 20_000, 15)]);
}

#[test]
fn a_gauge_kept_from_its_player_tells_nothing() {
    let mut game = Game::new("nobody");
    game.harm("m:blow", 20_000, S);
    assert!(game.told(S, 30).is_empty());
}

/// What took from another gauge did not kill, and neither did the end of what protected from it.
#[test]
fn what_has_nothing_to_do_with_the_death_is_left_out() {
    let mut game = Game::new("owner");
    game.harm("m:dread", 5_000, 1);
    let calm = game.gauges.value(&game.player.held, game.calm, 1);
    assert_eq!(calm, Some(15_000));
    let warm = game.status("m:warm");
    game.player.harmed.past.ended(warm, 2);
    // One that is there again protects.
    let shell = game.status("m:shell");
    game.player.harmed.past.ended(shell, 2);
    game.player.harmed.past.protects(shell);
    game.harm("m:blow", 20_000, 3);
    assert_eq!(game.told(3, 30), [harm("blow", 20_000, 0)]);
}

/// Nothing may have to be worked out for minutes: a harm that goes on meanwhile is one harm.
#[test]
fn a_harm_that_goes_on_for_long_is_counted_whole() {
    let mut past = Past {
        goes_on: vec![GoesOn {
            kind: 1,
            takes: 250,
            until: None,
        }],
        ..Past::default()
    };
    past.count(20 * S);
    past.count(80 * S);
    let took: Vec<_> = (past.took.iter())
        .map(|one| (one.parts / PARTS, one.at))
        .collect();
    assert_eq!(took, [(20_000, 80 * S)]);
}

/// Killed by a blow, it waits beside a chunk that is not there: what went on took nothing more.
#[test]
fn nothing_is_taken_after_what_killed() {
    let mut game = Game::new("owner");
    game.go(Doing::BREATHLESS, 0);
    game.harm("m:blow", 20_000, S);
    let told = game.told(5 * S, 30);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.contains(&harm("blow", 18_000, 4)), "{told:?}");
    assert!(told.contains(&harm("thirst", 2_000, 4)), "{told:?}");
}

#[test]
fn a_harm_that_comes_again_much_later_is_counted_anew_and_few_are_kept() {
    let mut past = Past::default();
    past.took(1, 2_000, 0);
    past.took(1, 3_000, APART);
    past.took(1, 4_000, 2 * APART + 1);
    let of = |past: &Past| {
        past.took
            .iter()
            .map(|one| one.parts / PARTS)
            .collect::<Vec<_>>()
    };
    assert_eq!(of(&past), [4_000]);
    for kind in 2..100 {
        past.took(kind, 1, 2 * APART + 1);
        past.ended(kind, 2 * APART + 1);
    }
    assert_eq!((past.took.len(), past.ended.len()), (MOST, MOST));
    assert_eq!(past.took.last().unwrap().kind, 99);
    past.took(5, 0, 2 * APART + 2);
    assert_eq!(past.took.len(), MOST, "nothing taken, nothing kept");
}
