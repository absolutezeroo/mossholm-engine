//! Creatures that strike: who is killed, who is missed or spared, and what those that are struck, hide or defend their
//! young do.

use game_persistence::StoredTrust;
use game_protocol::PlayerId;
use game_sim::{HOUR, TICK_HZ, VoxelWorld};
use game_voxel::BlockPos;

use super::super::harmed::Attacker;
use super::super::tests::{
    MORNING, Shipped, feet, field, gauge, player, shipped, shipped_and, went,
};
use super::super::{DEFAULT_CREATURE_WAY_PLACES, Over, apart};
use super::*;
use crate::creatures::TickShare;
use crate::mechanisms::HarmKind;

const LIFE: &str = "mossholm_survival:life";
const HUNGER: &str = "mossholm_survival:hunger";
const ANGER: &str = "mossholm_survival:anger";

/// The creatures of these tests. What each strikes with takes 1 of a life.
const FILES: [(&str, &str); 14] = [
    // It goes after its prey until that one is dead, then eats.
    (
        "hunter.ron",
        r#"(
            body: "wolf",
            gauges: {"life": (max: 10, at_min: die), "hunger": (max: 100, start: 0)},
            senses: (smells: 24),
            strikes: {"bite": (harm: "bite", amount: 1, reach: 1)},
            does: [
                (name: "hunt", rank: 1, when: all([knows(who: one_of(["prey", "hider"])), gauge(name: "hunger", under: 40)]),
                    do: attack(who: one_of(["prey", "hider"]), by: "bite", s: 30),
                    then: [act(name: "graze", s: 1), adds(gauge: "hunger", amount: 50)]),
                (name: "wait", do: stand(s: 1)),
            ],
        )"#,
    ),
    // One that strikes twice, and no more.
    (
        "jabber.ron",
        r#"(
            based_on: "hunter",
            does: [(name: "hunt", rank: 1, when: knows(who: one_of(["prey"])),
                do: attack(who: one_of(["prey"]), by: "bite", s: 30, blows: 2), again_s: 3600)],
        )"#,
    ),
    // One blow an attack, and at once the next attack.
    (
        "hasty.ron",
        r#"(body: "wolf", senses: (smells: 24), strikes: {"bite": (harm: "bite", amount: 1, reach: 3, every_s: 2)}, does: [
            (name: "one", do: attack(who: one_of(["prey"]), by: "bite", s: 30, blows: 1)),
            (name: "other", do: attack(who: one_of(["prey"]), by: "bite", s: 30, blows: 1)),
        ])"#,
    ),
    // Far reaching, for blows that are given by hand.
    (
        "striker.ron",
        r#"(body: "wolf", gauges: {"life": (max: 1, at_min: die)},
            strikes: {"bite": (harm: "bite", amount: 1, reach: 3, push: 4)})"#,
    ),
    (
        "prey.ron",
        r#"(body: "cow", gauges: {"life": (max: 5, at_min: die)})"#,
    ),
    // In its hole at once, and for long.
    (
        "hider.ron",
        r#"(body: "cow", gauges: {"life": (max: 5, at_min: die)}, does: [(name: "hide", do: hide(s: 1000))])"#,
    ),
    // It comes back to its home once it is far from it.
    (
        "digger.ron",
        r#"(body: "hen", home: (on: ["stone"]), senses: (hears: 1), does: [
            (name: "back", rank: 1, when: not(home_within(3)), do: go_home()),
            (name: "wait", do: stand(s: 0.5)),
        ])"#,
    ),
    (
        "picky.ron",
        r#"(body: "hen", home: (on: ["dirt"]), does: [(name: "wait", do: stand(s: 0.5))])"#,
    ),
    // It strikes who comes near its young.
    (
        "mother.ron",
        r#"(
            body: "cow",
            gauges: {"life": (max: 10, at_min: die), "anger": (max: 100, start: 0)},
            senses: (smells: 24),
            feels: [(of: one_of(["hunter"]), gauge: "anger", within: 12, each_s: 100, when: knows(who: young, within: 10))],
            strikes: {"ram": (harm: "bite", amount: 1)},
            struck: (trust: -40, gauges: [(gauge: "anger", by: 5)]),
            does: [
                (name: "defend", rank: 1, when: gauge(name: "anger", at_least: 50), do: attack(who: cause("anger"), by: "ram", s: 10)),
                (name: "wait", do: stand(s: 0.5)),
            ],
        )"#,
    ),
    // She strikes only who struck her young, which calls for it.
    (
        "ewe.ron",
        r#"(
            body: "cow",
            gauges: {"life": (max: 10, at_min: die), "anger": (max: 100, start: 0)},
            senses: (sees: (range: 24, angle: 360), hears: 1, smells: 24),
            calls: {"distress": (reaches: 32, about: striker)},
            heeds: [(call: "distress", of: one_of(["lamb"]), gauge: "anger", adds: 80)],
            strikes: {"ram": (harm: "bite", amount: 1)},
            does: [
                (name: "defend", rank: 1, when: gauge(name: "anger", at_least: 50), do: attack(who: cause("anger"), by: "ram", s: 10)),
                (name: "wait", do: stand(s: 0.5)),
            ],
        )"#,
    ),
    (
        "lamb.ron",
        r#"(based_on: "ewe", without: ["does.defend", "strikes"], grows: (into: "ewe", after_s: 600000),
            voice: [(call: "distress", when: harmed_within(4), every_s: (1, 1))])"#,
    ),
    // It throws at players from where it is.
    (
        "slinger.ron",
        r#"(body: "wolf", senses: (smells: 24),
            strikes: {"volley": (throws: (projectile: "arrow", speed: 20, shots: 2), reach: 14, lands_s: 0.3, every_s: 1)},
            does: [(name: "throw", do: attack(who: player, by: "volley", s: 30, blows: 3), again_s: 3600), (name: "wait", do: stand(s: 1))])"#,
    ),
    // It strikes nobody, and pricks who strikes it from near.
    (
        "spiny.ron",
        r#"(body: "cow", gauges: {"life": (max: 10, at_min: die)}, struck: (back: (harm: "bite", amount: 1, within: 2)),
            strikes: {"ram": (harm: "bite", amount: 2)}, does: [(name: "wait", do: stand(s: 1000))])"#,
    ),
    // It goes after players.
    (
        "guard.ron",
        r#"(body: "wolf", senses: (smells: 24), strikes: {"bite": (harm: "bite", amount: 1.5, push: 3)},
            does: [(name: "strike", do: attack(who: player, by: "bite", s: 30))])"#,
    ),
];

/// The first player, standing at `feet`, with nothing in hand.
fn attacker(feet: SubBlockPos) -> Attacker {
    Attacker {
        player: PlayerId::new(1).unwrap(),
        feet,
        eyes: 3 * SUB_BLOCK_UNITS / 2,
        sensed: true,
        with: None,
        more: 0,
    }
}

struct Fight {
    shipped: Shipped,
    world: VoxelWorld,
    creatures: Creatures,
    players: Vec<Met>,
    /// The hour and the sky they live under.
    over: Over<'static>,
    /// Whether nothing harms the players.
    safe: bool,
    struck: Vec<StruckPlayer>,
    /// Those that others killed.
    hunted: Vec<CreatureId>,
}

impl Fight {
    fn new() -> Self {
        let young = [(
            "young.ron",
            r#"(based_on: "prey", grows: (into: "mother", after_s: 600000))"#,
        )];
        let files: Vec<_> = FILES.into_iter().chain(young).collect();
        Self::among(shipped_and(&files))
    }

    /// The creatures of `shipped`, in the morning.
    fn among(shipped: Shipped) -> Self {
        Self {
            shipped,
            world: field(),
            creatures: Creatures::default(),
            players: Vec::new(),
            over: MORNING,
            safe: false,
            struck: Vec::new(),
            hunted: Vec::new(),
        }
    }

    fn put(&mut self, name: &str, x: i32, z: i32) -> CreatureId {
        self.shipped
            .put(&mut self.creatures, &self.world, name, x, z)
    }

    /// As the server does each tick, for `s` seconds.
    fn lives(&mut self, s: u32) {
        for _ in 0..s * TICK_HZ {
            self.tick();
        }
    }

    fn tick(&mut self) {
        let kinds = &self.shipped.kinds;
        let land = self.shipped.land(&self.world);
        self.creatures.meet(self.players.clone(), kinds);
        self.creatures
            .tick(kinds, land, self.over, &mut TickShare::of(100));
        let most = DEFAULT_CREATURE_WAY_PLACES as usize;
        self.creatures.look_now(kinds, land, most);
        let safe = self.safe;
        let struck = self
            .creatures
            .land_blows(kinds, land, &self.shipped.harms, |met| {
                safe && met.kind.is_none()
            });
        self.struck.extend(struck);
        let dying = self.creatures.dying.iter();
        let hunted = dying.filter(|(_, of)| matches!(of, DiesOf::Hunted(_)));
        self.hunted.extend(hunted.map(|(id, _)| *id));
        self.creatures.bury(kinds);
    }

    /// The first strike of each of `by` lands on the other of its pair, all in one tick.
    fn land(&mut self, by: &[(CreatureId, CreatureId)]) {
        let blows = by.iter().map(|&(id, who)| Lands {
            id,
            by: 0,
            who: Other::Creature(who),
        });
        self.creatures.blows = blows.collect();
        let land = self.shipped.land(&self.world);
        let (kinds, harms) = (&self.shipped.kinds, &self.shipped.harms);
        self.creatures.land_blows(kinds, land, harms, |_| false);
    }

    /// In thousandths; `None` for one that is no more.
    fn has(&self, id: CreatureId, name: &str) -> Option<i32> {
        gauge((&self.creatures, &self.shipped.kinds), id, name)
    }

    fn at(&self, id: CreatureId) -> SubBlockPos {
        self.creatures.feet(id).unwrap()
    }

    fn bite(&self) -> HarmKind {
        let mut harms = self.shipped.harms.kinds().iter();
        harms
            .find(|harm| harm.name == "mossholm_survival:bite")
            .unwrap()
            .clone()
    }

    /// `young` is born of `mother`.
    fn born_of(&mut self, young: CreatureId, mother: CreatureId) {
        let key = self.creatures.all[&mother].row.map(|row| row.key);
        let young = self.creatures.all.get_mut(&young).unwrap();
        young.row.as_mut().unwrap().mother = key;
    }
}

#[test]
fn a_hunter_kills_what_it_hunts_and_eats() {
    let mut fight = Fight::new();
    let hunter = fight.put("hunter", 0, 0);
    let prey = fight.put("prey", 10, 0);
    fight.lives(4);
    let life = fight.has(prey, LIFE);
    assert!(life.is_none_or(|life| life < 5000), "{life:?}");
    fight.lives(20);
    assert_eq!(fight.hunted, [prey]);
    assert!(fight.creatures.get(prey).is_none());
    assert_eq!(fight.has(hunter, HUNGER), Some(50_000));
}

/// One of them gave the last blow: the other was after it too, and eats with it.
#[test]
fn a_pack_eats_together() {
    let mut fight = Fight::new();
    let pack = [fight.put("hunter", 0, 0), fight.put("hunter", 0, 4)];
    let prey = fight.put("prey", 8, 2);
    fight.lives(20);
    assert_eq!(fight.hunted, [prey]);
    let fed = pack.map(|id| fight.has(id, HUNGER));
    assert_eq!(fed, [Some(50_000); 2]);
}

#[test]
fn it_is_over_after_so_many_blows() {
    let mut fight = Fight::new();
    fight.put("jabber", 0, 0);
    let prey = fight.put("prey", 6, 0);
    fight.lives(20);
    assert_eq!(fight.has(prey, LIFE), Some(3000));
}

/// One attack after the other: its blows keep their pace.
#[test]
fn another_attack_strikes_no_sooner() {
    let mut fight = Fight::new();
    fight.put("hasty", 0, 0);
    let prey = fight.put("prey", 2, 0);
    fight.lives(4);
    let life = fight.has(prey, LIFE).unwrap();
    assert!(
        (2000..=4000).contains(&life),
        "one blow in two seconds: {life}"
    );
}

/// By where both are as it lands, and by what is between them.
#[test]
fn a_blow_is_missed_from_too_far_and_through_a_wall() {
    let mut fight = Fight::new();
    let striker = fight.put("striker", 0, 0);
    let (near, far) = (fight.put("prey", 3, 0), fight.put("prey", 0, 7));
    fight.land(&[(striker, near), (striker, far)]);
    assert_eq!(
        (fight.has(near, LIFE), fight.has(far, LIFE)),
        (Some(4000), Some(5000))
    );
    let pushed = fight.creatures.all[&near].state.vel;
    assert!(pushed.x > 0, "away from who struck it: {pushed:?}");

    let stone = fight.shipped.stone();
    for (y, z) in (0..4).flat_map(|y| (-3..=3).map(move |z| (y, z))) {
        fight.world.set_block(BlockPos::new(1, y, z), stone);
    }
    fight.land(&[(striker, near)]);
    assert_eq!(fight.has(near, LIFE), Some(4000));
}

/// What a creature struck is told of the harm, and which one did it.
#[test]
fn a_harm_of_another_creature_says_which_struck() {
    let mut fight = Fight::new();
    let striker = fight.put("striker", 0, 0);
    let prey = fight.put("prey", 3, 0);
    fight.creatures.news.clear();
    fight.land(&[(striker, prey)]);
    let told: Vec<_> = (fight.creatures.news.iter())
        .filter_map(|news| match news {
            crate::creatures::CreatureNews::Harmed(told) => {
                Some((told.id, told.by, told.by_creature))
            }
            crate::creatures::CreatureNews::Deed(_) | crate::creatures::CreatureNews::Came(_) => {
                None
            }
        })
        .collect();
    assert_eq!(told, [(prey, None, Some(striker))]);
}

/// Neither thought first: both blows land.
#[test]
fn two_may_kill_each_other() {
    let mut fight = Fight::new();
    let (one, other) = (fight.put("striker", 0, 0), fight.put("striker", 2, 0));
    fight.land(&[(one, other), (other, one)]);
    assert_eq!(fight.creatures.dying.len(), 2);
    assert!(
        fight
            .creatures
            .dying
            .values()
            .all(|of| matches!(of, DiesOf::Hunted(_)))
    );
}

/// Nobody senses it, no blow meets it, and it knows of nothing done to it.
#[test]
fn one_that_hides_is_found_by_nobody() {
    let mut fight = Fight::new();
    let hider = fight.put("hider", 3, 0);
    fight.lives(1);
    let hunter = fight.put("hunter", 0, 0);
    let striker = fight.put("striker", 3, 3);
    fight.lives(10);
    assert_eq!(fight.has(hider, LIFE), Some(5000));
    assert_eq!(fight.at(hunter), feet(0, 0, 0), "it went after nobody");
    fight.land(&[(striker, hider)]);
    assert_eq!(fight.has(hider, LIFE), Some(5000));
    let from = (fight.at(hider), 2 * SUB_BLOCK_UNITS);
    let known = (&fight.shipped.kinds, &fight.shipped.bodies);
    let mut met = fight.creatures.boxes_back(from, 0, known);
    assert!(met.all(|(id, _)| id != hider));
}

#[test]
fn it_comes_back_to_where_it_first_stood() {
    let mut fight = Fight::new();
    let digger = fight.put("digger", 2, 2);
    let picky = fight.put("picky", 2, 10);
    fight.lives(1);
    let home = |fight: &Fight, id| fight.creatures.all[&id].mind.home();
    assert_eq!(home(&fight, digger), Some(feet(2, 0, 2)));
    assert_eq!(home(&fight, picky), None, "on nothing it makes one on");

    went(&mut fight.creatures, digger, 1, feet(20, 0, 2));
    fight.lives(40);
    let far = apart(fight.at(digger), feet(2, 0, 2));
    assert!(far <= 3.0, "{far}");
    assert_eq!(home(&fight, digger), Some(feet(2, 0, 2)));
}

/// It is walled in elsewhere: it makes its home there, and does not try for ever.
#[test]
fn one_with_no_way_home_makes_another() {
    let mut fight = Fight::new();
    let digger = fight.put("digger", 2, 2);
    fight.lives(1);
    let stone = fight.shipped.stone();
    for (x, z) in (-2_i32..=2).flat_map(|x| (-2_i32..=2).map(move |z| (x, z))) {
        if i32::max(x.abs(), z.abs()) == 2 {
            for y in 0..4 {
                fight
                    .world
                    .set_block(BlockPos::new(20 + x, y, 10 + z), stone);
            }
        }
    }
    went(&mut fight.creatures, digger, 1, feet(20, 0, 10));
    fight.lives(60);
    let home = fight.creatures.all[&digger].mind.home().unwrap();
    assert!(apart(home, feet(20, 0, 10)) < 3.0, "{home:?}");
}

/// Beside her young only: a hunter that comes near her alone is nothing to her.
#[test]
fn a_mother_strikes_who_comes_near_her_young() {
    for (is_hers, strikes) in [(true, true), (false, false)] {
        let mut fight = Fight::new();
        let mother = fight.put("mother", 0, 0);
        let young = fight.put("young", 0, 4);
        if is_hers {
            fight.born_of(young, mother);
        }
        let hunter = fight.put("hunter", 9, 0);
        fight.lives(12);
        let life = fight.has(hunter, LIFE);
        assert_eq!(life != Some(10_000), strikes, "{life:?}");
    }
}

/// Its young says by whom it was struck: she goes after that one, whom she feels nothing for by herself.
#[test]
fn a_mother_strikes_who_struck_her_young() {
    let mut fight = Fight::new();
    let (mother, young) = (fight.put("ewe", 0, 0), fight.put("lamb", 0, 4));
    fight.born_of(young, mother);
    fight.players = vec![player(feet(4, 0, 4))];
    fight.lives(5);
    assert_eq!(fight.struck, [], "nobody did anything yet");
    let by = attacker(feet(4, 0, 4));
    let bite = fight.bite();
    let kinds = &fight.shipped.kinds;
    assert!(fight.creatures.harm(young, (&bite, 1000), by, kinds));
    fight.lives(8);
    assert!(!fight.struck.is_empty());
}

/// By a player's blow: it trusts that one less, down to nothing, and feels what its file says.
#[test]
fn one_that_is_struck_trusts_who_did_it_less() {
    let mut fight = Fight::new();
    let mother = fight.put("mother", 0, 0);
    let by = attacker(feet(0, 0, 2));
    let trust = |fight: &mut Fight, value| {
        let trust = StoredTrust {
            player: by.player,
            value,
            seen: 0,
        };
        let creature = fight.creatures.all.get_mut(&mother).unwrap();
        creature.mind.remembers(vec![trust], None);
    };
    let bite = fight.bite();
    for (before, after) in [(90_000, Some(50_000)), (30_000, None)] {
        trust(&mut fight, before);
        let was = fight.has(mother, ANGER).unwrap();
        let kinds = &fight.shipped.kinds;
        assert!(fight.creatures.harm(mother, (&bite, 1000), by, kinds));
        let trusts = fight.creatures.all[&mother].mind.trusts();
        assert_eq!(trusts.first().map(|trust| trust.value), after);
        assert_eq!(fight.has(mother, ANGER), Some(was + 5000));
    }
}

/// What each blow does is handed on, to be done by who keeps the gauges of the players.
#[test]
fn a_player_is_struck_unless_it_is_spared() {
    let strikes = |safe, change: fn(&mut Met)| {
        let mut fight = Fight::new();
        fight.put("guard", 0, 0);
        let mut met = player(feet(5, 0, 0));
        change(&mut met);
        (fight.players, fight.safe) = (vec![met], safe);
        fight.lives(10);
        fight
    };
    let fight = strikes(false, |_| {});
    assert!((3..=10).contains(&fight.struck.len()), "{:?}", fight.struck);
    let harm = fight.shipped.harms.kind("mossholm_survival:bite").unwrap();
    for struck in &fight.struck {
        assert_eq!(struck.player, PlayerId::new(1).unwrap());
        assert_eq!((struck.harm, struck.amount), (harm, 1500));
        assert_eq!(struck.push, 3000);
        assert!(struck.from.0.x < feet(5, 0, 0).x, "from where it stands");
    }

    assert_eq!(strikes(true, |_| {}).struck, [], "nothing harms there");
    let builds = strikes(false, |met| met.is_nothing = true);
    assert_eq!(builds.struck, [], "creatures do not heed it");
}

/// Two of the game's night hounds and a player who stands still.
fn hunted(change: fn(&mut Met)) -> (Fight, [CreatureId; 2]) {
    let mut fight = Fight::among(shipped());
    fight.over = Over::at(22 * HOUR);
    let pack = [(-14, 0), (-14, 3)].map(|(x, z)| fight.put("bramblehound", x, z));
    let mut met = player(feet(0, 0, 0));
    change(&mut met);
    fight.players = vec![met];
    (fight, pack)
}

/// By night they find the player, bite one after the other, and go back out of reach between two: never as many blows as
/// two that stay there would strike. One whom creatures do not heed is left alone.
#[test]
fn night_hounds_run_in_by_turns() {
    let (mut fight, pack) = hunted(|_| {});
    let (mut near, mut far) = (0, 0);
    for _ in 0..60 {
        fight.lives(1);
        for id in pack {
            let away = apart(fight.at(id), feet(0, 0, 0));
            near += u32::from(away < 4.0);
            far += u32::from((6.0..16.0).contains(&away));
        }
    }
    let blows = fight.struck.len();
    assert!((4..40).contains(&blows), "{blows} blows in a minute");
    assert!(near > 0 && far > near, "{near} near, {far} about");

    let (mut builds, _) = hunted(|met| met.is_nothing = true);
    builds.lives(60);
    assert_eq!(builds.struck, []);
}

/// The elder strikes who comes near. With less left, others of the wood come and strike too; with less still, it rages.
#[test]
fn the_elder_fights_by_what_it_has_left() {
    let mut fight = Fight::among(shipped());
    let elder = fight.put("elder", -8, 0);
    fight.players = vec![player(feet(0, 0, 0))];
    let stags = |fight: &Fight| {
        let kind = fight.shipped.kinds.named("young_stag").unwrap();
        let all = fight.creatures.all.values();
        all.filter(|one| one.kind == kind).count()
    };
    let leave = |fight: &mut Fight, left: i32| {
        let by = left - fight.has(elder, LIFE).unwrap();
        let kinds = &fight.shipped.kinds;
        (fight.creatures.add_to_gauge(elder, (LIFE, by), kinds)).unwrap();
    };
    let rages = |fight: &Fight| {
        let mut all = fight.creatures.renews.iter();
        all.any(|(id, status)| *id == elder && &**status == "mossholm_survival:old_rage")
    };
    fight.lives(30);
    assert!(!fight.struck.is_empty());
    assert_eq!(stags(&fight), 0);
    leave(&mut fight, 60_000);
    fight.lives(15);
    assert!((2..=3).contains(&stags(&fight)), "{}", stags(&fight));
    assert!(!rages(&fight));
    leave(&mut fight, 20_000);
    fight.lives(5);
    assert!(rages(&fight));
}

/// Who stands by a lamp is waited for, and not run to.
#[test]
fn night_hounds_keep_out_of_the_light() {
    let sky: &'static _ = Box::leak(Box::new(crate::world::ServerSky::default()));
    let blows = |lamp: bool| {
        let (mut fight, _) = hunted(|_| {});
        fight.over = Over {
            sky: Some(sky),
            ..fight.over
        };
        if lamp {
            let blocks = &fight.shipped.blocks;
            let lamp = (blocks.ids()).find(|&id| blocks.emission(id).red() == 15);
            fight.world.set_block(BlockPos::new(1, 0, 1), lamp.unwrap());
        }
        fight.lives(60);
        fight.struck.len()
    };
    assert!(blows(false) > 0);
    assert_eq!(blows(true), 0);
}

/// From near, and where nothing spares them from the creature's own blows.
#[test]
fn what_has_spines_pricks_who_strikes_it() {
    let struck = |far: i32, safe: bool| {
        let mut fight = Fight::new();
        let spiny = fight.put("spiny", 0, 0);
        (fight.players, fight.safe) = (vec![player(feet(far, 0, 0))], safe);
        let (bite, by) = (fight.bite(), attacker(feet(far, 0, 0)));
        let kinds = &fight.shipped.kinds;
        assert!(fight.creatures.harm(spiny, (&bite, 1000), by, kinds));
        fight.lives(1);
        let took: Vec<i32> = fight.struck.iter().map(|blow| blow.amount).collect();
        took
    };
    assert_eq!(struck(1, false), [1000], "once");
    assert!(struck(5, false).is_empty(), "too far");
    assert!(struck(1, true).is_empty(), "nothing harms there");
}

/// What it does back is no blow: two of them do not answer each other for ever.
#[test]
fn two_with_spines_prick_each_other_once() {
    let mut fight = Fight::new();
    let (one, other) = (fight.put("spiny", 0, 0), fight.put("spiny", 1, 0));
    fight.land(&[(one, other)]);
    fight.lives(2);
    assert_eq!(fight.has(other, LIFE), Some(8000));
    assert_eq!(fight.has(one, LIFE), Some(9000));
}

/// In the morning they run from whom they hunted.
#[test]
fn night_hounds_go_as_the_night_does() {
    let (mut fight, pack) = hunted(|_| {});
    fight.lives(20);
    fight.over = Over::at(6 * HOUR);
    fight.lives(1);
    fight.struck.clear();
    // For good: they do not come back to whom they still remember.
    for _ in 0..4 {
        fight.lives(10);
        assert_eq!(fight.struck, []);
        for id in pack {
            let away = apart(fight.at(id), feet(0, 0, 0));
            assert!(away > 24.0, "{away}");
        }
    }
}

/// One that has little left leaves it there, though the player whom it knows stands near.
#[test]
fn a_night_hound_that_is_nearly_dead_bites_nobody() {
    let (mut fight, [id, other]) = hunted(|_| {});
    let bite = fight.bite();
    for id in [id, other] {
        let by = attacker(feet(0, 0, 0));
        let kinds = &fight.shipped.kinds;
        assert!(fight.creatures.harm(id, (&bite, 10_000), by, kinds));
    }
    // It heals one in twenty seconds.
    fight.lives(15);
    assert_eq!(fight.struck, []);
}

/// What is blind finds who is heard: one that walks near it is struck, one that makes no noise is not.
#[test]
fn what_is_blind_strikes_who_it_hears() {
    // In the shorter time it cannot come so near by chance that it smells who stands there.
    let struck = |loud: f32, s: u32| {
        let mut fight = Fight::among(shipped());
        fight.put("stonehide", 0, 0);
        let mut met = player(feet(12, 0, 0));
        met.loud = loud;
        fight.players = vec![met];
        fight.lives(s);
        fight.struck.len()
    };
    assert!(struck(8.0, 25) > 0);
    assert_eq!(struck(0.0, 8), 0);
}

/// It stops as soon as it is near enough and sees who it is after, and has thrown once it did, whoever that meets.
#[test]
fn one_that_throws_does_so_from_afar() {
    let mut fight = Fight::new();
    let slinger = fight.put("slinger", 0, 0);
    fight.players = vec![player(feet(20, 0, 0))];
    let mut shots = 0;
    for _ in 0..20 * TICK_HZ {
        fight.tick();
        for shot in &fight.creatures.shots {
            assert_eq!(shot.by, slinger);
            assert_eq!(&*shot.throws.projectile, "mossholm_survival:arrow");
            let (from, to) = shot.way;
            assert!(from.y > 0 && to.x > from.x, "{from:?} to {to:?}");
            shots += 1;
        }
    }
    assert_eq!(shots, 3, "as many as its deed says");
    assert_eq!(fight.struck, [], "no blow of its body");
    let far = apart(fight.at(slinger), feet(20, 0, 0));
    assert!((10.0..16.0).contains(&far), "{far}");
}

/// Behind a wall it throws nothing: it comes round it first.
#[test]
fn one_that_throws_does_not_throw_at_a_wall() {
    let mut fight = Fight::new();
    let slinger = fight.put("slinger", 0, 0);
    fight.players = vec![player(feet(8, 0, 0))];
    let stone = fight.shipped.stone();
    for (y, z) in (0..3).flat_map(|y| (-4..=4).map(move |z| (y, z))) {
        fight.world.set_block(BlockPos::new(4, y, z), stone);
    }
    for _ in 0..30 * TICK_HZ {
        fight.tick();
        if !fight.creatures.shots.is_empty() {
            break;
        }
    }
    assert!(!fight.creatures.shots.is_empty(), "it never came round");
    let at = fight.at(slinger).block();
    assert!(at.x >= 4 || at.z.abs() > 2, "{at:?}");
}
