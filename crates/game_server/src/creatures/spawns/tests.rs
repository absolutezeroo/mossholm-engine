//! Where creatures come and where they do not, and that the land gives its own once.

use game_content::worldgen::{WorldgenSettings, load_worldgen};
use game_persistence::CreatureIndex;
use game_sim::HOUR;
use game_sim::VoxelWorld;
use game_voxel::light::blocker_columns;
use game_voxel::{BlockId, ChunkPos};

use super::super::DEFAULT_CREATURE_GROUPS;
use super::super::tests::{Shipped, feet, field, shipped, shipped_with};
use super::*;
use crate::world::{ChunkMessages, SkyFacts};

pub(in crate::creatures) const NOON: u32 = 12 * HOUR;
const STATUE: (&str, &str) = ("statue.ron", r#"(body: "hen")"#);

/// The game's blocks, with one creature that never moves and comes as `says`.
pub(in crate::creatures) struct Game {
    pub shipped: Shipped,
    world: VoxelWorld,
    sky: ServerSky,
    daylight: Daylight,
    danger: u16,
    pub spawns: Spawns,
}

impl Game {
    pub fn new(says: &str) -> Self {
        let text = format!(r#"(creature: "statue", {says})"#);
        Self::of(shipped_with(&[STATUE], &[("some.ron", &text)]))
    }

    pub fn of(shipped: Shipped) -> Self {
        let spawns = spawns(&shipped, 7);
        let mut game = Self {
            shipped,
            world: field(),
            sky: ServerSky::default(),
            daylight: Daylight::DEFAULT,
            danger: 100,
            spawns,
        };
        game.look_up();
        game
    }

    /// The sky learns of the chunks as they are.
    fn look_up(&mut self) {
        self.sky = ServerSky::default();
        for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
            for y in -1..=0 {
                let pos = ChunkPos::new(x, y, z);
                let Some(blocks) = self.world.chunk(pos) else {
                    continue;
                };
                let blockers = blocker_columns(blocks, None, &self.shipped.blocks);
                let mut messages = ChunkMessages::default();
                (self.sky).integrate(pos, blockers, SkyFacts::default(), &mut messages);
            }
        }
    }

    fn site(&self, hour: u32) -> Site<'_> {
        Site {
            land: self.shipped.land(&self.world),
            sky: &self.sky,
            generator: None,
            hour,
            daylight: self.daylight,
            danger: self.danger,
        }
    }

    /// The field is given what is to be with it, as it arrives.
    fn arrives(&self, creatures: &mut Creatures, most: usize) {
        for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
            creatures.arrived(ChunkPos::new(x, 0, z));
        }
        let limits = CreatureLimits {
            most,
            ..CreatureLimits::default()
        };
        for _ in 0..4 {
            let (known, mut pieces) = ((&limits, limits.most), PIECES_PER_TICK);
            let kinds = &self.shipped.kinds;
            creatures.give_land(&self.spawns, kinds, self.site(NOON), known, &mut pieces);
        }
    }

    /// `seconds` go by for a player at the middle of the field who looks towards `yaw`.
    pub fn time(&self, creatures: &mut Creatures, (yaw, hour): (u16, u32), seconds: u32) {
        let players = [Near {
            player: PlayerId::new(1).unwrap(),
            feet: feet(0, 0, 0),
            eyes: 3 * SUB_BLOCK_UNITS / 2,
            yaw,
        }];
        for _ in 0..seconds * TICK_HZ {
            creatures.now += 1;
            let rules = (&self.spawns, &self.shipped.kinds);
            creatures.give_time(&players, rules, self.site(hour), 1000);
        }
    }
}

fn spawns(shipped: &Shipped, seed: u64) -> Spawns {
    let land = include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");
    let land = load_worldgen(land, &shipped.blocks).unwrap();
    spawns_in(MAIN_REALM, shipped, &land, seed)
}

/// What comes in `realm`.
fn spawns_in(realm: &str, shipped: &Shipped, land: &WorldgenSettings, seed: u64) -> Spawns {
    let biomes = WorldBiomes::of(land);
    let all = WorldSpawns::new(
        &shipped.creatures,
        &shipped.kinds,
        &shipped.blocks,
        &biomes,
        seed,
    );
    let file = (realm != MAIN_REALM).then(|| realm.into());
    all.of(Some(&RealmFile(file))).clone()
}

/// The files of a biome share what its land may have, each in proportion; one that names none takes no part.
#[test]
fn the_files_of_a_biome_share_its_land() {
    let says = |one_in: u32, where_: &str| {
        format!(r#"(creature: "statue", with_land: (one_in: {one_in}), where: ({where_}))"#)
    };
    let shipped = shipped_with(
        &[STATUE],
        &[
            ("a.ron", &says(1, r#"biomes: ["core:plains"]"#)),
            (
                "b.ron",
                &says(2, r#"biomes: ["core:plains", "core:forest"]"#),
            ),
            ("c.ron", &says(1, "")),
        ],
    );
    let spawns = spawns(&shipped, 7);
    let mut asked: Vec<(u16, f32)> = spawns.asked.iter().map(|(&at, &all)| (at, all)).collect();
    asked.sort_by(|a, b| a.1.total_cmp(&b.1));
    let [(forest, half), (plains, more)] = asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!((half, more), (0.5, 1.5));
    assert_eq!(spawns.share_of(Some(plains), 75), 0.5);
    // Asked for no more than there is: all of it.
    assert_eq!(spawns.share_of(Some(forest), 50), 1.0);
    assert_eq!(spawns.share_of(Some(plains), 0), 0.0);
    assert_eq!(spawns.share_of(None, 0), 1.0);
}

/// Each realm has its own files, and shares its land between those alone; the main one has those that name none.
#[test]
fn what_comes_in_a_realm_is_what_its_files_say() {
    let says = |more: &str| {
        let land = r#"with_land: (one_in: 1), where: (biomes: ["core:plains"])"#;
        format!(r#"(creature: "statue", {land}{more})"#)
    };
    let shipped = shipped_with(
        &[STATUE],
        &[
            ("a.ron", &says("")),
            ("b.ron", &says(r#", realms: ["deep"]"#)),
            ("c.ron", &says(r#", realms: ["main", "deep"]"#)),
        ],
    );
    let land = include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");
    let land = load_worldgen(land, &shipped.blocks).unwrap();
    let pack = shipped.creatures.spawns().next().unwrap().0;
    let pack = pack.split(':').next().unwrap();
    let of = |realm: &str| {
        let spawns = spawns_in(realm, &shipped, &land, 7);
        let names: Vec<String> = spawns.rules.iter().map(|rule| rule.name.clone()).collect();
        (names, spawns.asked.values().copied().collect::<Vec<_>>())
    };
    let named = |names: &[&str]| -> Vec<String> {
        names.iter().map(|name| format!("{pack}:{name}")).collect()
    };
    assert_eq!(of(MAIN_REALM), (named(&["a", "c"]), vec![2.0]));
    assert_eq!(of(&format!("{pack}:deep")), (named(&["b", "c"]), vec![2.0]));
    assert_eq!(of(&format!("{pack}:void")), (vec![], vec![]));
}

/// None of the game that is kept with the world is gone for good, nor comes without end.
#[test]
fn the_shipped_creatures_that_stay_are_counted_by_region() {
    for (name, says) in shipped().creatures.spawns() {
        if says.leaves.is_none() {
            let population = says.population.unwrap_or_else(|| panic!("{name}"));
            assert!(population.from_beside_s.is_some(), "{name}");
            assert!(says.over_time.is_some(), "{name}");
        }
    }
}

/// What the game's own files ask for has its place by default.
#[test]
fn the_shipped_creatures_have_their_place() {
    let shipped = shipped();
    let spawns = spawns(&shipped, 7);
    assert!(!spawns.asked.is_empty());
    for (&biome, asked) in &spawns.asked {
        let share = spawns.share_of(Some(biome), DEFAULT_CREATURE_GROUPS);
        assert!(share > 0.99, "{biome}: {asked}");
    }
}

pub(in crate::creatures) fn places(creatures: &Creatures) -> Vec<BlockPos> {
    let mut places: Vec<_> = (creatures.all.values())
        .map(|creature| creature.state.pos.block())
        .collect();
    places.sort_by_key(|at| (at.x, at.y, at.z));
    places
}

#[test]
fn the_land_has_its_creatures_once() {
    let game = Game::new("with_land: (one_in: 1, group: (2, 3))");
    let mut creatures = Creatures::default();
    game.arrives(&mut creatures, 1000);
    let there = places(&creatures);
    // Four pieces, two or three in each.
    assert!((8..=12).contains(&there.len()), "{there:?}");
    assert!(there.iter().all(|at| at.y == 0));
    assert!(creatures.land_came.is_empty());

    // It comes again: they are its own already.
    game.arrives(&mut creatures, 1000);
    assert_eq!(places(&creatures), there);

    // Another server, that reads what was given.
    let given: Vec<_> = (there.iter())
        .map(|at| (at.x.div_euclid(64) * 2, at.z.div_euclid(64) * 2))
        .collect();
    let index = CreatureIndex {
        given: (given.iter())
            .map(|&(x, z)| LandGiven {
                spawn: "mossholm_survival:some".to_owned(),
                piece: ColumnKey::main(x, z).unwrap(),
            })
            .collect(),
        ..CreatureIndex::default()
    };
    let mut again = Creatures::stored_as(index, WorldClock::at(0));
    game.arrives(&mut again, 1000);
    assert_eq!(places(&again), []);

    // The same world has the same; another seed, others.
    let mut same = Creatures::default();
    game.arrives(&mut same, 1000);
    assert_eq!(places(&same), there);
    let other = Game {
        spawns: spawns(&game.shipped, 8),
        ..game
    };
    let mut others = Creatures::default();
    other.arrives(&mut others, 1000);
    assert_ne!(places(&others), there);
}

/// The young that come with a group have one of it for a parent, and the others nobody.
#[test]
fn a_group_comes_with_its_young() {
    let files = [
        STATUE,
        (
            "chick.ron",
            r#"(based_on: "statue", grows: (into: "statue", after_s: 9))"#,
        ),
        ("mate.ron", r#"(based_on: "statue")"#),
    ];
    let says = r#"(creature: "statue", with_land: (one_in: 1, group: (2, 2)), with: [(creature: "chick", count: (3, 3)), (creature: "mate")])"#;
    let shipped = shipped_with(&files, &[("some.ron", says)]);
    let mut game = Game {
        spawns: spawns(&shipped, 7),
        world: field(),
        sky: ServerSky::default(),
        daylight: Daylight::DEFAULT,
        danger: 100,
        shipped,
    };
    game.look_up();
    let mut creatures = Creatures::default();
    game.arrives(&mut creatures, 1000);
    let named = |name: &str| game.shipped.kinds.named(name).unwrap();
    let (statue, chick) = (named("statue"), named("chick"));
    let count = |kind| creatures.all.values().filter(|it| it.kind == kind).count();
    assert_eq!(count(statue), 8, "two in each of four pieces");
    assert!(
        count(chick) >= 8 && count(named("mate")) >= 3,
        "but for want of room"
    );
    for creature in creatures.all.values() {
        let mother = creature.row.unwrap().mother;
        assert_eq!(mother.is_some(), creature.kind == chick);
        let Some(mother) = mother else {
            continue;
        };
        let mother = creatures.kept.id_of(mother).unwrap();
        assert_eq!(creatures.all[&mother].kind, statue);
        let known = (&game.shipped.kinds, &game.shipped.bodies);
        let parent = creatures.parent_of(creature, known).unwrap();
        assert_eq!(parent.who, super::super::senses::Other::Creature(mother));
    }
}

/// Land whose top is not loaded, and land for which there is no room, are given theirs later.
#[test]
fn the_land_waits_for_its_ground_and_for_room() {
    let mut game = Game::new("with_land: (one_in: 1)");
    let whole = std::mem::take(&mut game.world);
    game.look_up();
    let mut creatures = Creatures::default();
    game.arrives(&mut creatures, 1000);
    assert_eq!(creatures.counts().0, 0);
    assert!(creatures.land_came.is_empty(), "asked again with a chunk");

    game.world = whole;
    game.look_up();
    game.arrives(&mut creatures, 2);
    assert_eq!(creatures.counts().0, 2);
    assert!(!creatures.land_came.is_empty());
    let limits = CreatureLimits::default();
    let (known, mut pieces) = ((&limits, limits.most), PIECES_PER_TICK);
    let kinds = &game.shipped.kinds;
    creatures.give_land(&game.spawns, kinds, game.site(NOON), known, &mut pieces);
    assert_eq!(creatures.counts().0, 4);
}

#[test]
fn a_piece_without_a_fit_place_is_given_none() {
    for says in [
        r##"on: ["#sand"]"##,
        "height: (4, 90)",
        r#"biomes: ["core:plains"]"#,
        "lit: (0, 7)",
    ] {
        let game = Game::new(&format!("with_land: (one_in: 1), where: ({says})"));
        let mut creatures = Creatures::default();
        game.arrives(&mut creatures, 1000);
        assert_eq!(creatures.counts().0, 0, "{says}");
        // Not looked for again.
        assert_eq!(creatures.land_came, BTreeSet::new());
        let piece = LandGiven {
            spawn: "mossholm_survival:some".to_owned(),
            piece: ColumnKey::main(0, 0).unwrap(),
        };
        assert!(creatures.was_given(&piece), "{says}");
    }
}

/// What grows over the ground asked for is passed, unless the sky must be open.
#[test]
fn a_creature_of_the_ground_does_not_come_on_what_grows_over_it() {
    let grown = |says: &str| {
        let mut game = Game::new(&format!(
            r#"with_land: (one_in: 1), where: (on: ["stone"]{says})"#
        ));
        let planks = (game.shipped.blocks).id_of("mossholm_survival:oak_planks");
        for (x, z) in (-64..64).flat_map(|x| (-64..64).map(move |z| (x, z))) {
            game.world
                .set_block(BlockPos::new(x, 6, z), planks.unwrap());
        }
        game.look_up();
        let mut creatures = Creatures::default();
        game.arrives(&mut creatures, 1000);
        places(&creatures)
    };
    let under = grown("");
    assert_eq!(under.len(), 4);
    assert!(under.iter().all(|at| at.y == 0), "{under:?}");
    assert_eq!(grown(", under_sky: true"), []);
}

/// Over time they come behind who plays, neither too near nor too far, and no more than there may be.
#[test]
fn over_time_they_come_out_of_sight() {
    let game = Game::new("over_time: (every_s: 1, most_near: 5, near: 128, away: (16, 40))");
    let mut creatures = Creatures::default();
    game.time(&mut creatures, (0, NOON), 120);
    assert_eq!(creatures.counts().0, 5);
    for creature in creatures.all.values() {
        let at = creature.state.pos;
        let far = apart(at, feet(0, 0, 0));
        assert!((14.0..=42.0).contains(&far), "{far}");
        // They look towards -Z: only what is behind or well aside comes.
        assert!(turned_from((feet(0, 0, 0), 0), at) > SEEN_ASIDE);
    }
}

#[test]
fn they_come_at_their_hours_and_where_it_is_dark_enough() {
    let count = |says: &str, hour: u32| {
        let game = Game::new(&format!(
            // `near` covers the whole field: two at its ends count for each other.
            "over_time: (every_s: 1, most_near: 5, near: 128, away: (16, 40)), {says}"
        ));
        let mut creatures = Creatures::default();
        game.time(&mut creatures, (0, hour * HOUR), 60);
        creatures.counts().0
    };
    let hours = "hours: (20, 5)";
    assert_eq!((count(hours, 12), count(hours, 23)), (0, 5));
    let dark = "where: (lit: (0, 7))";
    assert_eq!((count(dark, 12), count(dark, 23)), (0, 5));
}

/// What is dangerous comes as the world says, what is not as its file does; in a calm world none does, and those that were
/// there go.
#[test]
fn what_is_dangerous_comes_as_the_world_is() {
    let count = |says: &str, danger: u16| {
        let mut game = Game::new(&format!(
            "over_time: (every_s: 8, most_near: 400, near: 128, away: (16, 40)), leaves: (beyond: 100), {says}"
        ));
        game.danger = danger;
        let mut creatures = Creatures::default();
        game.time(&mut creatures, (0, NOON), 400);
        creatures.counts().0
    };
    let usual = count("dangerous: true", 100);
    assert_eq!(count("", 100), usual);
    assert_eq!(count("", 0), usual);
    assert_eq!(count("dangerous: true", 0), 0);
    let many = count("dangerous: true", 400);
    assert!(usual > 0 && many > 2 * usual, "{usual}, then {many}");

    let game = Game::new(
        "over_time: (every_s: 1, most_near: 3, near: 128, away: (16, 40)), leaves: (beyond: 100), dangerous: true",
    );
    let mut creatures = Creatures::default();
    game.time(&mut creatures, (0, NOON), 60);
    for id in creatures.all.keys().copied().collect::<Vec<_>>() {
        creatures.all.get_mut(&id).unwrap().thinks = Some(0);
    }
    let here = [feet(0, 0, 0)];
    creatures.let_go(&here, false);
    assert_eq!(creatures.counts().0, 3);
    creatures.let_go(&here, true);
    assert_eq!(creatures.counts().0, 0);
}

/// A server that spares its players does so in the hardest world.
#[test]
fn the_server_spares_players_whatever_the_danger() {
    let hard = DangerRules {
        strikes: 150,
        ..DangerRules::PLAIN
    };
    let limits = |strike_players| CreatureLimits {
        strike_players,
        ..CreatureLimits::default()
    };
    assert_eq!([true, false].map(|it| limits(it).strikes(hard)), [150, 0]);
}

/// The dark is what the file of the sky says it is.
#[test]
fn under_a_bright_night_nothing_of_the_dark_comes() {
    let count = |night: u8| {
        let mut game = Game::new(
            "over_time: (every_s: 1, most_near: 5, near: 128, away: (16, 40)), where: (lit: (0, 7))",
        );
        game.daylight.night = night;
        let mut creatures = Creatures::default();
        game.time(&mut creatures, (0, 23 * HOUR), 60);
        creatures.counts().0
    };
    assert_eq!((count(7), count(8)), (5, 0));
}

/// Under something alone: on a field, nowhere; in a hall under it, there.
#[test]
fn those_of_the_deep_come_under_something() {
    let mut game = Game::new(
        "over_time: (every_s: 1, most_near: 3, away: (8, 30)), where: (under_sky: false)",
    );
    let mut creatures = Creatures::default();
    game.time(&mut creatures, (0, NOON), 60);
    assert_eq!(creatures.counts().0, 0);
    let stone = game.shipped.stone();
    for (x, z) in (-64..64).flat_map(|x| (-64..64).map(move |z| (x, z))) {
        for y in -20..-10 {
            let block = if y == -20 { stone } else { BlockId::AIR };
            game.world.set_block(BlockPos::new(x, y, z), block);
        }
    }
    game.time(&mut creatures, (0, NOON), 120);
    assert_eq!(creatures.counts().0, 3);
    assert!(places(&creatures).iter().all(|at| at.y < 0));
}

/// The still fluid of the game that is not hurtful, whole.
const WATER: &str = "mossholm_survival:water[fluid_falling=false,fluid_level=0]";

/// The field under `deep` blocks of water to the east.
fn flooded(game: &mut Game, deep: i32) {
    let water = game.shipped.blocks.id_of(WATER).unwrap();
    for (x, z) in (0..64).flat_map(|x| (-64..64).map(move |z| (x, z))) {
        for y in 0..deep {
            game.world.set_fluid(BlockPos::new(x, y, z), water);
        }
    }
}

/// Those of a fluid come in it, as deep as they swim, and nowhere else, with the land or over time.
#[test]
fn those_of_a_fluid_come_in_it() {
    for says in [
        "with_land: (one_in: 1, group: (2, 3))",
        "over_time: (every_s: 1, most_near: 5, away: (8, 40), group: (1, 2))",
    ] {
        let mut game = Game::new(&format!(r#"{says}, where: (in: ["water"])"#));
        let mut creatures = Creatures::default();
        game.arrives(&mut creatures, 1000);
        game.time(&mut creatures, (0, NOON), 60);
        assert_eq!(places(&creatures), [], "{says}: on dry land");

        flooded(&mut game, 8);
        let mut creatures = Creatures::default();
        game.arrives(&mut creatures, 1000);
        // Towards the west: those of the pool are behind.
        game.time(&mut creatures, (16_384, NOON), 120);
        let there = places(&creatures);
        assert!(there.len() >= 2, "{says}: {there:?}");
        // One to four blocks under the surface, which is an eighth under the top of its cell.
        let is_in = |at: &BlockPos| at.x >= 0 && (3..=6).contains(&at.y);
        assert!(there.iter().all(is_in), "{says}: {there:?}");
    }
    // Too shallow for one that swims a block deep.
    let mut game = Game::new(r#"with_land: (one_in: 1), where: (in: ["water"])"#);
    flooded(&mut game, 1);
    let mut creatures = Creatures::default();
    game.arrives(&mut creatures, 1000);
    assert_eq!(places(&creatures), []);
}

/// Those of a fluid leave the others all the land of their biome, and come whatever they ask for.
#[test]
fn those_of_a_fluid_take_no_land() {
    let of = |place: &str| {
        let says = format!(
            r#"(creature: "statue", with_land: (one_in: 1), where: ({place} biomes: ["core:plains"]))"#
        );
        spawns(&shipped_with(&[STATUE], &[("a.ron", &says)]), 7).asked
    };
    assert_eq!(of("").len(), 1);
    assert!(of(r#"in: ["water"],"#).is_empty());
}

/// Each file of the game finds its creature and all that it names.
#[test]
fn the_files_of_the_game_are_ready() {
    let shipped = shipped();
    let spawns = spawns(&shipped, 1);
    assert_eq!(spawns.rules.len(), shipped.creatures.spawns().len());
    for rule in &spawns.rules {
        let place = &rule.place;
        let there = place.on.as_ref().or(place.fluids.as_ref());
        assert!(
            there.is_some_and(|there| !there.is_empty()),
            "{}",
            rule.name
        );
        assert_ne!(place.biomes, Some(Places::default()), "{}", rule.name);
    }
}
