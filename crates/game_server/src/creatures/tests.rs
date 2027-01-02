//! The store of creatures: who is stepped, who thinks, and that its lists agree.

use game_content::bodies::{BodyNoise, BodyNoises};
use game_content::creatures::{
    CreatureSenses, CreatureSource, FluidWays, PackCreatures, load_creatures,
};
use game_content::pack_rules::{HarmSource, load_harms};
use game_content::test_support::{
    GAME_CREATURE_FILES, GAME_CREATURE_TAG_FILES, GAME_DIR, GAME_HARM_FILES, GAME_PACK_ID,
    GAME_SPAWN_FILES,
};
use game_sim::HOUR;
use game_voxel::{BlockId, ChunkStorage, LocalPos};

use super::senses::{Loudness, MOST_HEARD, reach};
use super::*;
use crate::mechanisms::{FlowRules, TouchRules};
use crate::realm::{MainState as _, open_realm};

const U: i32 = SUB_BLOCK_UNITS;

/// The game's own content, as the server reads it.
pub(crate) struct Shipped {
    pub blocks: BlockRegistry,
    pub items: game_content::items::ItemRegistry,
    pub bodies: Bodies,
    pub creatures: PackCreatures,
    pub kinds: Kinds,
    pub harms: TouchRules,
}

pub(crate) fn shipped() -> Shipped {
    shipped_with(&GAME_CREATURE_FILES[..], &GAME_SPAWN_FILES[..])
}

/// The game's blocks and bodies, with the creatures of `files`.
pub(crate) fn shipped_and<S: AsRef<str>>(files: &[(S, S)]) -> Shipped {
    shipped_with(files, &[])
}

/// The same, that come as `spawns` says.
pub(super) fn shipped_with<S: AsRef<str>>(files: &[(S, S)], spawns: &[(&str, &str)]) -> Shipped {
    let loaded = game_content::test_support::shipped();
    let files: Vec<(&str, &str)> = (files.iter())
        .map(|(name, text)| (name.as_ref(), text.as_ref()))
        .collect();
    let source = CreatureSource {
        dir: GAME_DIR,
        manifest: loaded.manifest(GAME_PACK_ID).unwrap(),
        files: &files,
        changes: &[],
        tags: &GAME_CREATURE_TAG_FILES[..],
        spawns,
    };
    let items = game_content::test_support::shipped_item_tags(&loaded);
    let creatures = load_creatures(&[source], &loaded, &items).unwrap();
    let bodies = Bodies::of_packs(&loaded.bodies).unwrap();
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest: loaded.manifest(GAME_PACK_ID).unwrap(),
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    let (rules, blocks) = (&loaded.rules, &loaded.registry);
    let touch = TouchRules::new(&rules.touch, &harms, blocks);
    let flow = FlowRules::new(&rules.fluids, &rules.floodable, blocks);
    let perils = what_hurts(blocks, (&flow, &touch));
    let loud = HowLoud::new(&rules.noises, &bodies);
    Shipped {
        kinds: Kinds::new(
            &creatures,
            (Some(&bodies), &loud),
            (Some(blocks), Some(&loaded.items)),
            &perils,
        ),
        blocks: loaded.registry,
        items: loaded.items,
        bodies,
        creatures,
        harms: touch,
    }
}

impl Shipped {
    pub fn land<'a>(&'a self, world: &'a VoxelWorld) -> Land<'a> {
        Land {
            world,
            blocks: &self.blocks,
            bodies: &self.bodies,
        }
    }

    pub fn stone(&self) -> BlockId {
        self.blocks.id_of("mossholm_survival:stone").unwrap()
    }

    /// One of `name` on the floor of [`field`] at the middle of the cell `(x, z)`.
    pub fn put(
        &self,
        creatures: &mut Creatures,
        world: &VoxelWorld,
        name: &str,
        x: i32,
        z: i32,
    ) -> CreatureId {
        self.put_at(creatures, world, name, feet(x, 0, z))
    }

    pub fn put_at(
        &self,
        creatures: &mut Creatures,
        world: &VoxelWorld,
        name: &str,
        at: SubBlockPos,
    ) -> CreatureId {
        let id = self.kinds.named(name).unwrap();
        let kind = (id, self.kinds.get(id).unwrap());
        creatures.make(kind, at, self.land(world), 100).unwrap()
    }

    /// Whether those of `name` are at home in a fluid.
    fn lives_in_a_fluid(&self, name: &str) -> bool {
        let id = self.kinds.named(name).unwrap();
        self.kinds.get(id).unwrap().rules.ground.fluids == FluidWays::Lives
    }
}

pub(crate) fn feet(x: i32, y: i32, z: i32) -> SubBlockPos {
    SubBlockPos::new(x * U + U / 2, y * U, z * U + U / 2)
}

/// Four chunks a side around the origin, whose floor is at height 0.
pub(crate) fn field() -> VoxelWorld {
    let stone = game_content::test_support::shipped_registry()
        .id_of("mossholm_survival:stone")
        .unwrap();
    let mut world = VoxelWorld::default();
    for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
        for y in -1..=0 {
            world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
        }
    }
    for (x, z) in (-64..64).flat_map(|x| (-64..64).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, -1, z), stone);
    }
    world
}

/// [`field`] under `deep` blocks of the game's still water.
pub(super) fn sea(shipped: &Shipped, deep: u16) -> VoxelWorld {
    let water = "mossholm_survival:water[fluid_falling=false,fluid_level=0]";
    let water = shipped.blocks.id_of(water).unwrap();
    let mut world = field();
    for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
        let fluid = |at: LocalPos| if at.y() < deep { water } else { BlockId::AIR };
        world.insert_fluid_layer(ChunkPos::new(x, 0, z), ChunkStorage::from_fn(fluid));
    }
    world
}

/// Eight in the morning: all of the game's are awake, but those of the night.
pub(super) const MORNING: Over<'static> = Over::at(8 * HOUR);

/// Each list says the same as the creatures themselves.
fn agrees(creatures: &Creatures) {
    let there = creatures.chunks.values().flat_map(BTreeMap::values);
    assert_eq!(
        there.clone().map(BTreeSet::len).sum::<usize>(),
        creatures.all.len()
    );
    assert!(there.clone().all(|ids| !ids.is_empty()));
    assert!(creatures.chunks.values().all(|kinds| !kinds.is_empty()));
    let mut thinks = BTreeSet::new();
    for (&id, creature) in &creatures.all {
        assert_eq!(creature.chunk, creature.state.pos.block().chunk());
        assert!(creatures.chunks[&creature.chunk][&creature.kind].contains(&id));
        thinks.extend(creature.thinks.map(|at| (at, id)));
    }
    assert_eq!(creatures.thinks, thinks);
    assert!(
        creatures
            .moving
            .keys()
            .all(|id| creatures.all.contains_key(id))
    );
}

/// What `id` has of its gauge `name`, in thousandths; `None` for one that is no more.
pub(crate) fn gauge(
    (creatures, kinds): (&Creatures, &Kinds),
    id: CreatureId,
    name: &str,
) -> Option<i32> {
    let creature = creatures.get(id)?;
    let rules = &kinds.get(creature.kind)?.rules;
    let number = rules.measures.iter().position(|(it, _)| **it == *name)?;
    Some(creature.mind.gauge(rules, number, creatures.now))
}

/// `id` left where it is `ago` ticks ago, and is at `to` since, in the same chunk.
pub(crate) fn went(creatures: &mut Creatures, id: CreatureId, ago: u64, to: SubBlockPos) {
    creatures.now += 100;
    let left = creatures.now - ago;
    let creature = creatures.all.get_mut(&id).unwrap();
    let state = &mut creature.state;
    assert_eq!(state.pos.block().chunk(), to.block().chunk());
    creature.trail.leaves(left, state.pos, state.posture);
    state.pos = to;
}

/// Hears nothing: a tick whose news were told.
fn told(creatures: &mut Creatures) {
    creatures.changed.clear();
    creatures.acted.clear();
    creatures.marked.clear();
    creatures.called.clear();
    creatures.hurt.clear();
    creatures.gone.clear();
    creatures.died.clear();
}

/// Those of `names` that went nowhere in five minutes in `world`, from `y` blocks over its floor, at the hour of `over`, each
/// alone: one that hides from another goes nowhere. None leaves the ground.
fn stay<'a>(
    shipped: &Shipped,
    names: &[&'a str],
    (world, y): (&VoxelWorld, i32),
    over: Over<'static>,
) -> Vec<&'a str> {
    let goes = |name: &str| {
        let mut creatures = Creatures::default();
        let id = shipped.put_at(&mut creatures, world, name, feet(0, y, 0));
        let from = creatures.get(id).unwrap().state.pos;
        let mut went = false;
        for _ in 0..300 * TICK_HZ {
            creatures.tick(
                &shipped.kinds,
                shipped.land(world),
                over,
                &mut TickShare::of(100),
            );
            agrees(&creatures);
            let at = creatures.get(id).unwrap().state.pos;
            assert!(at.y >= 0, "{name} is under the floor");
            went |= (at.x - from.x).abs().max((at.z - from.z).abs()) > U / 2;
        }
        went
    };
    (names.iter().copied()).filter(|name| !goes(name)).collect()
}

/// Five minutes are enough for each to go somewhere: in the morning, or at night for those that sleep by day; and in the water
/// for those that go nowhere out of it.
#[test]
fn a_creature_lives_by_itself_and_stays_on_its_ground() {
    const NIGHT: Over<'static> = Over::at(22 * HOUR);
    let shipped = shipped();
    let names: Vec<&str> = (shipped.creatures.iter()).map(|(name, _)| name).collect();
    let land = field();
    let sleep = stay(&shipped, &names, (&land, 0), MORNING);
    assert!(sleep.len() < names.len() / 3, "{sleep:?}");
    let stayed = stay(&shipped, &sleep, (&land, 0), NIGHT);
    let (fish, stayed): (Vec<&str>, Vec<&str>) =
        (stayed.into_iter()).partition(|name| shipped.lives_in_a_fluid(name));
    assert!(stayed.is_empty(), "{stayed:?}");
    assert!(!fish.is_empty());
    let stayed = stay(&shipped, &fish, (&sea(&shipped, 10), 4), MORNING);
    assert!(stayed.is_empty(), "in the water: {stayed:?}");
}

/// The same creatures in the same world do the same.
#[test]
fn what_they_do_comes_from_their_numbers_and_the_ticks() {
    let (shipped, world) = (shipped(), field());
    let run = || {
        let mut creatures = Creatures::default();
        for x in 0..5 {
            shipped.put(&mut creatures, &world, "rabbit", 3 * x, 0);
        }
        for _ in 0..600 {
            creatures.tick(
                &shipped.kinds,
                shipped.land(&world),
                MORNING,
                &mut TickShare::of(100),
            );
        }
        creatures
    };
    let once = run();
    assert_eq!(once, run());
    let places: BTreeSet<_> = (once.all.values())
        .map(|creature| (creature.state.pos.x, creature.input.yaw))
        .collect();
    assert_eq!(places.len(), 5, "each has its own mind");
}

#[test]
fn one_that_stands_is_not_stepped_until_its_ground_changes() {
    let shipped = shipped_and(&[("statue.ron", r#"(body: "cow")"#)]);
    let mut world = field();
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "statue", 0, 0);
    let ticks = |creatures: &mut Creatures, world: &VoxelWorld| {
        for _ in 0..40 {
            creatures.tick(
                &shipped.kinds,
                shipped.land(world),
                MORNING,
                &mut TickShare::of(100),
            );
        }
    };
    ticks(&mut creatures, &world);
    assert_eq!(creatures.counts(), (1, 0));
    told(&mut creatures);
    ticks(&mut creatures, &world);
    assert!(
        creatures.changed.is_empty(),
        "nothing is told of one at rest"
    );

    // Far from it, then under it.
    creatures.wake_around([BlockPos::new(9, -1, 0)]);
    assert_eq!(creatures.counts(), (1, 0));
    for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
        let cell = BlockPos::new(x, -1, z);
        world.set_block(cell, BlockId::AIR);
        world.set_block(BlockPos::new(x, -2, z), shipped.stone());
        creatures.wake_around([cell]);
    }
    assert_eq!(creatures.counts(), (1, 1));
    ticks(&mut creatures, &world);
    assert_eq!(creatures.get(id).unwrap().state.pos, feet(0, -1, 0));
    assert_eq!(creatures.counts(), (1, 0));
    assert!(creatures.changed.contains(&id), "told where it stopped");
}

/// Past what is looked at cell by cell, all of the chunks that changed wake, and no other.
#[test]
fn many_changes_at_once_wake_their_chunks() {
    let shipped = shipped_and(&[("statue.ron", r#"(body: "cow")"#)]);
    let world = field();
    let mut creatures = Creatures::default();
    for x in [2, 28, -40] {
        shipped.put(&mut creatures, &world, "statue", x, 16);
    }
    for _ in 0..40 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    let cell = BlockPos::new(15, -1, 16);
    creatures.wake_around([cell]);
    assert_eq!(creatures.counts(), (3, 0));
    creatures.wake_around(std::iter::repeat_n(cell, MOST_LOOKED_AROUND + 1));
    assert_eq!(creatures.counts(), (3, 2));
}

/// Only those around the block put down are looked at.
#[test]
fn a_block_asks_the_creatures_around_it() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "cow", 0, 0);
    let near = |x| {
        creatures
            .boxes_near(BlockPos::new(x, 0, 0), &shipped.kinds, &shipped.bodies)
            .count()
    };
    assert_eq!((near(0), near(-3), near(60)), (1, 1, 0));
    assert_eq!(near(i32::MAX), 0);
}

#[test]
fn one_far_from_every_player_waits_for_them() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "hen", 0, 0);
    let far = ChunkPos::new(6, 0, 0);
    creatures.look_who_lives(&[far], 5);
    agrees(&creatures);
    let was = creatures.get(id).unwrap().state;
    for _ in 0..900 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    assert_eq!(creatures.get(id).unwrap().state, was);
    assert_eq!(creatures.counts(), (1, 0));
    // However high the player is.
    creatures.look_who_lives(&[far, ChunkPos::new(3, 9, -4)], 5);
    agrees(&creatures);
    assert_eq!(creatures.counts(), (1, 1));
}

#[test]
fn past_the_cap_they_move_in_turn() {
    let shipped = shipped_and(&[(
        "runner.ron",
        r#"(body: "hen", does: [(name: "run", do: wander(within: 30, pace: run))])"#,
    )]);
    let world = field();
    let mut creatures = Creatures::default();
    let ids: Vec<_> = (0..6)
        .map(|x| shipped.put(&mut creatures, &world, "runner", 6 * x - 18, 0))
        .collect();
    let at = |creatures: &Creatures| -> Vec<_> {
        ids.iter()
            .map(|&id| creatures.get(id).unwrap().state.pos)
            .collect()
    };
    let from = at(&creatures);
    for _ in 0..90 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(2),
        );
    }
    for (from, to) in from.iter().zip(at(&creatures)) {
        assert_ne!(*from, to);
    }
}

#[test]
fn there_is_none_where_there_is_no_room_nor_past_the_most() {
    let (shipped, mut world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.kinds.named("cow").unwrap();
    let kind = (id, shipped.kinds.get(id).unwrap());
    world.set_block(BlockPos::new(0, 1, 0), shipped.stone());
    let mut make = |x, most| creatures.make(kind, feet(x, 0, 0), shipped.land(&world), most);
    assert_eq!(make(0, 9), Err(NotMade::NoRoom));
    assert_eq!(make(900, 9), Err(NotMade::NoRoom));
    assert!(make(5, 1).is_ok());
    assert_eq!(make(9, 1), Err(NotMade::TooMany));
}

#[test]
fn a_chunk_that_leaves_takes_its_creatures() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let gone = shipped.put(&mut creatures, &world, "cow", 5, 5);
    let stays = shipped.put(&mut creatures, &world, "cow", -5, 5);
    creatures.unload(ChunkPos::new(0, 0, 0), &shipped.kinds);
    agrees(&creatures);
    assert!(creatures.get(gone).is_none() && creatures.get(stays).is_some());
    assert_eq!(creatures.gone, [gone]);
    assert!(!creatures.changed.contains(&gone));
}

#[test]
fn a_place_is_found_on_the_ground_near_the_one_asked_for() {
    let (shipped, mut world) = (shipped(), field());
    let kind = shipped
        .kinds
        .get(shipped.kinds.named("cow").unwrap())
        .unwrap();
    for y in 0..3 {
        world.set_block(BlockPos::new(4, y, 0), shipped.stone());
    }
    let near = |x, y| floor_near(shipped.land(&world), kind, BlockPos::new(x, y, 0));
    assert_eq!(near(0, 0), Some(feet(0, 0, 0)));
    assert_eq!(near(0, 7), Some(feet(0, 0, 0)));
    assert_eq!(near(4, 0), Some(feet(4, 3, 0)));
    assert_eq!(near(0, 20), None);
    assert_eq!(near(900, 0), None);
}

/// A player that walks at `feet`.
pub(super) fn player(feet: SubBlockPos) -> Met {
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

/// A creature that fears players, and one that stands.
const TIMID: &str = r#"(
    body: "cow",
    gauges: {"fear": (max: 100, start: 0, changes: [(each_s: -10)])},
    senses: (sees: (range: 16), hears: 1),
    feels: [(of: player, gauge: "fear", within: 10, each_s: 100, at_once: 10)],
    does: [
        (name: "run", rank: 10, when: gauge(name: "fear", at_least: 50),
            while: gauge(name: "fear", at_least: 15), do: flee(from: cause("fear"), to: 20)),
        (name: "watch", rank: 1, when: knows(who: player, within: 16), do: look_at(who: player, s: 2)),
        (name: "graze", do: act(name: "graze", s: 60)),
    ],
)"#;

/// How far a timid creature at the origin is from a player at `(5, 0)` after `s` seconds, `change` made to the
/// player first.
fn away_after(s: u32, change: impl Fn(&mut Met)) -> f32 {
    let shipped = shipped_and(&[("timid.ron", TIMID)]);
    let world = field();
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "timid", 0, 0);
    let mut met = player(feet(5, 0, 0));
    change(&mut met);
    for _ in 0..s * TICK_HZ {
        creatures.meet(vec![met], &shipped.kinds);
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
        agrees(&creatures);
    }
    apart(creatures.get(id).unwrap().state.pos, met.feet)
}

#[test]
fn it_runs_from_who_it_fears_until_it_is_far() {
    let away = away_after(20, |_| {});
    assert!(away >= 14.0, "{away} blocks away");
}

#[test]
fn a_player_who_builds_freely_is_watched_and_not_feared() {
    let away = away_after(20, |met| met.is_nothing = true);
    assert!((4.0..6.0).contains(&away), "{away} blocks away");
}

/// What it does shows at once, once for each change, and what it looks at with it.
#[test]
fn what_it_does_is_kept_to_be_told_when_it_changes() {
    let shipped = shipped_and(&[("timid.ron", TIMID)]);
    let world = field();
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "timid", 0, 0);
    let ticks = |creatures: &mut Creatures, players: &[Met]| {
        let mut acted = 0;
        for _ in 0..TICK_HZ {
            creatures.meet(players.to_vec(), &shipped.kinds);
            creatures.tick(
                &shipped.kinds,
                shipped.land(&world),
                MORNING,
                &mut TickShare::of(100),
            );
            acted += creatures.acted.len();
            told(creatures);
        }
        acted
    };
    assert_eq!(ticks(&mut creatures, &[]), 1);
    let act = |creatures: &Creatures| {
        let shown = &creatures.get(id).unwrap().shown;
        (
            shown.act.as_ref().map(|act| act.as_str().to_owned()),
            shown.looks_at,
        )
    };
    assert_eq!(act(&creatures), (Some("graze".to_owned()), None));
    let mut met = player(feet(5, 0, 0));
    met.is_nothing = true;
    assert_eq!(ticks(&mut creatures, &[met]), 1);
    assert_eq!(act(&creatures), (None, Some(met.who)));
}

/// How far each body is heard is for its file to say, and a value it leaves out is what it was before one could.
#[test]
fn a_body_is_as_loud_as_its_file_says() {
    let bodies = shipped().bodies;
    let noise = BodyNoise {
        step: Some(U / 2),
        run: None,
        work: Some(40 * U),
    };
    let noises = [
        ("mossholm_survival:cow".to_owned(), noise),
        ("nobody:here".to_owned(), noise),
    ];
    let loud = HowLoud::new(&BodyNoises::from(noises), &bodies);
    let cow = loud.of(bodies.named("cow").unwrap());
    assert_eq!((cow.step, cow.run, cow.work), (0.5, 16.0, 40.0));
    let plain = Loudness::DEFAULT;
    assert_eq!((plain.step, plain.run, plain.work), (8.0, 16.0, 24.0));
    assert_eq!(loud.of(bodies.named("wolf").unwrap()), plain);
    assert_eq!(loud.of_player(None, &bodies), plain);
    let of_cow = BodyState {
        body: bodies.named("cow").unwrap(),
        ..BodyState::default()
    };
    assert_eq!(loud.of_player(Some(&of_cow), &bodies), cow);
    assert_eq!((loud.loudest(), HowLoud::default().loudest()), (40.0, 24.0));

    let on_ground = |prev_buttons: u8| MoveState {
        on_ground: true,
        prev_buttons,
        ..MoveState::default()
    };
    let (goes, stands) = (SimVel(SubBlockPos::new(9, 0, 0)), SimVel::default());
    assert_eq!(cow.moved(goes, &on_ground(0)), 0.5);
    assert_eq!(cow.moved(goes, &on_ground(MoveInput::SPRINT)), 16.0);
    assert_eq!(cow.moved(goes, &on_ground(MoveInput::SNEAK)), 0.0);
    assert_eq!(cow.moved(stands, &on_ground(0)), 0.0);
    assert_eq!(cow.moved(goes, &MoveState::default()), 0.0, "in the air");
}

/// One looks no farther than the loudest noise there is, and never past a bound.
#[test]
fn it_looks_as_far_as_the_loudest_noise() {
    let hears = |hears| CreatureSenses {
        hears,
        ..CreatureSenses::default()
    };
    assert_eq!(reach(&hears(1.0), 24.0), 24.0);
    assert_eq!(reach(&hears(1.0), 48.0), 48.0);
    assert_eq!(reach(&hears(3.0), 24.0), MOST_HEARD);
    assert_eq!(reach(&hears(3.0), 48.0), MOST_HEARD);
}

/// A block broken is heard from farther than a step, as far as the body of who breaks it says.
#[test]
fn who_is_at_work_is_heard_from_far() {
    assert!(hears_work_at_20_blocks(24.0));
    assert!(!hears_work_at_20_blocks(16.0));
}

/// Whether one that hears at 1 knows of a player who breaks a block 20 blocks away, which is heard at `works`.
fn hears_work_at_20_blocks(works: f32) -> bool {
    let file = TIMID.replace("sees: (range: 16), ", "");
    let shipped = shipped_and(&[("timid.ron", &file[..])]);
    let world = field();
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "timid", 0, 0);
    let mut met = player(feet(20, 0, 0));
    (met.loud, met.works) = (0.0, works);
    let knows = |creatures: &Creatures| {
        let land = shipped.land(&world);
        let lines = creatures.why(id, &shipped.kinds, land, MORNING).unwrap();
        lines.iter().any(|line| line.starts_with("knows a player"))
    };
    for _ in 0..90 {
        creatures.meet(vec![met], &shipped.kinds);
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    assert!(!knows(&creatures));
    creatures.hear_work(PlayerId::new(1).unwrap());
    for _ in 0..8 {
        creatures.meet(vec![met], &shipped.kinds);
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    knows(&creatures)
}

/// Both ways: a hunter follows what it hunts, which runs from it.
#[test]
fn one_kind_is_moved_by_another() {
    let hunter = r#"(body: "wolf", senses: (smells: 30),
        does: [(name: "stalk", do: approach(who: one_of(["hunted"]), stops: 2))])"#;
    let hunted = r#"(body: "cow",
        gauges: {"fear": (max: 100, start: 0, changes: [(each_s: -10)])},
        senses: (smells: 12),
        feels: [(of: one_of(["hunter"]), gauge: "fear", within: 12, each_s: 200)],
        does: [(name: "run", when: gauge(name: "fear", at_least: 20), do: flee(from: cause("fear"), to: 16))])"#;
    let shipped = shipped_and(&[("hunted.ron", hunted), ("hunter.ron", hunter)]);
    let world = field();
    let mut creatures = Creatures::default();
    let prey = shipped.put(&mut creatures, &world, "hunted", 0, 0);
    let hunter = shipped.put(&mut creatures, &world, "hunter", 20, 0);
    let at = |creatures: &Creatures, id| creatures.get(id).unwrap().state.pos;
    let from = (at(&creatures, prey), at(&creatures, hunter));
    for _ in 0..20 * TICK_HZ {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    let to = (at(&creatures, prey), at(&creatures, hunter));
    assert!(to.1.x < from.1.x - 4 * U, "the hunter did not come: {to:?}");
    assert!(apart(from.0, to.0) > 3.0, "it did not run: {to:?}");
}

#[test]
fn the_nearest_one_aimed_at_is_found() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let near = shipped.put(&mut creatures, &world, "cow", 0, -3);
    shipped.put(&mut creatures, &world, "cow", 0, -8);
    let eyes = [0.5, 0.8, 0.5];
    let aimed =
        |way, reach| creatures.aimed_at((eyes, way), reach, (&shipped.kinds, &shipped.bodies));
    let (id, far) = aimed([0.0, 0.0, -1.0], 20.0).unwrap();
    assert_eq!(id, near);
    assert!((1.0..3.5).contains(&far), "{far}");
    assert_eq!(aimed([0.0, 0.0, -1.0], 0.5), None);
    assert_eq!(aimed([0.0, 0.0, 1.0], 20.0), None);
}

/// What [`step_creatures`] asks, with a cow in the main realm and one in the realm of that entity, both in the middle of
/// the same field, and a player beside each of those `there`.
fn two_realms(players: &[RealmId]) -> (App, Entity) {
    let shipped = shipped();
    let mut app = App::new();
    let number = RealmId::new(3).unwrap();
    Creatures::begin(app.world_mut(), Creatures::default());
    let other = open_realm(app.world_mut(), number);
    for (realm, is_main) in [(number, false), (RealmId::MAIN, true)] {
        let world = field();
        let mut creatures = if is_main {
            app.take_main::<Creatures>()
        } else {
            app.world_mut()
                .entity_mut(other)
                .take::<Creatures>()
                .unwrap()
        };
        shipped.put(&mut creatures, &world, "cow", 2, 2);
        if is_main {
            app.insert_main(RealmBlocks(world)).insert_main(creatures);
        } else {
            let land = (RealmBlocks(world), creatures);
            app.world_mut().entity_mut(other).insert(land);
        }
        if players.contains(&realm) {
            let session = SessionPlayer {
                player: PlayerId::new(1 + u32::from(is_main)).unwrap(),
                session: game_persistence::PlayerSession::FIRST,
            };
            app.world_mut().spawn((
                session,
                InRealm(realm),
                SimPos(feet(0, 0, 0)),
                SimVel::default(),
                MoveState::default(),
            ));
        }
    }
    app.insert_resource(Blocks(shipped.blocks))
        .insert_resource(shipped.bodies)
        .insert_resource(shipped.kinds)
        .init_resource::<HowLoud>()
        .init_resource::<CreatureLimits>()
        .init_resource::<BodyRules>()
        .init_resource::<StruckPlayers>()
        .add_systems(Update, step_creatures);
    (app, other)
}

/// What `of` says of the creatures of the main realm, then of those of `other`.
fn of_both<T>(app: &App, other: Entity, of: impl Fn(&Creatures) -> T) -> [T; 2] {
    let world = app.world();
    let both = [
        world.main_state::<Creatures>(),
        world.get::<Creatures>(other),
    ];
    both.map(|creatures| of(creatures.unwrap()))
}

/// A player stands at the same place of another realm: the creature beside that place lives there alone.
#[test]
fn a_creature_lives_by_the_players_of_its_realm() {
    let (mut app, other) = two_realms(&[RealmId::new(3).unwrap()]);
    for _ in 0..=NEAR_EVERY {
        app.update();
    }
    let lives = of_both(&app, other, |creatures| creatures.thinks.len());
    assert_eq!(lives, [0, 1]);
    let met = of_both(&app, other, |creatures| creatures.players.len());
    assert_eq!(met, [0, 1]);
}

/// A tick moves one: that of the one realm, then that of the other.
#[test]
fn the_realms_share_the_creatures_moved_in_a_tick() {
    let (mut app, other) = two_realms(&[RealmId::MAIN, RealmId::new(3).unwrap()]);
    app.insert_resource(CreatureLimits {
        moved_per_tick: 1,
        ..CreatureLimits::default()
    });
    for moved in 1..=2 {
        app.update();
        let stepped = of_both(&app, other, |creatures| creatures.stepped.is_some());
        assert_eq!(stepped.iter().filter(|&&stepped| stepped).count(), moved);
    }
}

/// Six at most in the two realms, three here and two there: three more may come here, for four there.
#[test]
fn the_realms_share_how_many_there_may_be() {
    let (shipped, world) = (shipped(), field());
    let mut here = Creatures::default();
    for x in 0..3 {
        shipped.put(&mut here, &world, "cow", 4 * x, 0);
    }
    assert_eq!(here.most_here(5, 6), 4);
    assert_eq!(Creatures::default().most_here(3, 6), 3);
    assert_eq!(here.most_here(9, 6), 0);
}
