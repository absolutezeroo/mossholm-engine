//! Realms opened and closed on a headless app and a real file: whole when they open, never closed while something of them
//! would be lost, and found again as they were.

use std::time::{Duration, Instant};

use game_content::items::ItemRegistry;
use game_content::modes::RuleSet;
use game_content::realms::{RealmNames, RealmSource, load_realms};
use game_content::worldgen::WorldBiomes;
use game_persistence::{ChunkKey, DbSettings, OwedGive, OwedWhat, WorldDb, WriterThread};
use game_voxel::registry::BlockDef;
use game_voxel::{BlockFlags, BlockId, BlockPos, BlockRegistry, ChunkPos, LandEdge, LocalPos};

use super::*;
use crate::realm::InRealm;
use crate::streaming::{ChunkStream, Interest, StreamingLimits};
use crate::test_support::{TempDir, WriteLock, shipped_content};
use crate::world::{
    ChunkGenerator, ChunkMessages, ChunkSaves, SavedBlocks, SpawnPoint, WorldBlocks,
};

/// Three blocks of stone, the highest at 10.
pub(crate) const FLAT: &str =
    r#"(generation: flat(top: 10, layers: [(block: "mossholm_survival:stone", thick: 3)]))"#;

/// The same, made on demand, for a tick once it is left.
fn on_demand() -> String {
    let flat = FLAT.strip_suffix(')').unwrap();
    format!("{flat}, kept: false, on_end: hold(days: 1), ends_after_s: 0)")
}

/// The realms of one pack, `mymod`.
fn described(files: &[(&str, &str)]) -> PackRealms {
    let manifest = game_content::pack::parse_manifest(
        r#"(id: "mymod", version: "1.0.0", api_version: 1,
            depends: [(id: "mossholm_survival", version: "*")])"#,
    )
    .unwrap();
    let (registry, pack) = shipped_content();
    let names = RealmNames {
        registry: &registry,
        skies: &pack.content.skies,
        dangers: &pack.rules.dangers,
        modes: &pack.content.modes,
        statuses: &pack.rules.statuses,
        scripts: &game_content::realms::RealmScripts::default(),
    };
    let source = RealmSource {
        dir: "content/mymod",
        manifest: &manifest,
        files,
        lands: &[],
        plans: &[],
        changes: &[],
    };
    load_realms(&[source], names).unwrap()
}

/// Those of `files`, in a world whose blocks are `registry`.
pub(crate) fn realms_of(files: &[(&str, &str)], registry: BlockRegistry) -> WorldRealms {
    let maker = LandMaker {
        registry: Arc::new(registry),
        items: shipped_content().1.content.items,
        fluids: BTreeMap::new(),
        skies: shipped_content().1.content.skies,
        biomes: WorldBiomes::default(),
        columns: LandColumns::new(1),
    };
    WorldRealms::new(&described(files), 7, maker).unwrap()
}

/// A server that runs on the file of a folder.
struct Running {
    app: App,
    loads: ChunkLoads,
    writer: WriterThread,
}

const LIMITS: RealmLimits = RealmLimits {
    idle_ticks: 10,
    open_most: 2,
    opening_at_once: 1,
    chunks_most: 10_000,
    modes_never: RuleSet::NONE,
    passage_cooldown_ticks: 30,
    made_per_hour: 3,
    made_per_hour_by_pack: 3,
    made_per_hour_by_player: 3,
    may_destroy: true,
};

impl Running {
    fn new(temp: &TempDir, realms: WorldRealms) -> Self {
        let settings = DbSettings {
            busy_timeout: Duration::from_secs(30),
            ..DbSettings::default()
        };
        let WorldDb {
            client,
            loads,
            writer,
            ..
        } = WorldDb::open(&temp.db(), settings).unwrap();
        let limits = WorldLimits {
            unload_delay_ticks: 5,
            ..WorldLimits::default()
        };
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            crate::schedule::plugin,
            crate::world::plugin,
            crate::opening::plugin,
            plugin,
        ))
        .insert_resource(limits)
        .insert_resource(LIMITS)
        .insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads.clone()))
        .insert_resource(WorldBlocks(SavedBlocks::Any))
        .insert_resource(WorldClock::at(70))
        .insert_resource(realms)
        .init_resource::<Tick>()
        .insert_main(ChunkGenerator::from_fn(|_| {
            game_voxel::ChunkStorage::default()
        }))
        .init_main::<RealmBlocks>()
        .init_main::<ChunkMessages>();
        crate::lying::begin(app.world_mut());
        Self { app, loads, writer }
    }

    fn tick(&mut self) {
        self.app.world_mut().resource_mut::<Tick>().0 += 1;
        self.app.update();
    }

    #[track_caller]
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(self) {
            assert!(Instant::now() < deadline, "never: {what}");
            self.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn ask(&mut self, of: &RealmName) -> Result<RealmState, RealmRefused> {
        let world = self.app.world_mut();
        let (limits, now) = (*world.resource::<RealmLimits>(), *world.resource::<Tick>());
        world.resource_mut::<WorldRealms>().ask(of, &limits, now)
    }

    /// The same, for a script that lets `members` in, or whoever was.
    fn makes(
        &mut self,
        of: &RealmName,
        members: Option<Vec<PlayerId>>,
    ) -> Result<RealmState, RealmRefused> {
        let world = self.app.world_mut();
        let (limits, now) = (*world.resource::<RealmLimits>(), *world.resource::<Tick>());
        let mut realms = world.resource_mut::<WorldRealms>();
        realms.open_for(of, members, &limits, now)
    }

    /// Asks for `of` at each tick until it is open or refused.
    #[track_caller]
    fn comes_to(&mut self, of: &RealmName) -> Result<RealmId, RealmRefused> {
        self.until_open(|running| running.ask(of))
    }

    #[track_caller]
    fn until_open(
        &mut self,
        mut ask: impl FnMut(&mut Self) -> Result<RealmState, RealmRefused>,
    ) -> Result<RealmId, RealmRefused> {
        let mut found = None;
        self.until("it opens, or says why not", |running| {
            found = match ask(running) {
                Ok(RealmState::Opening) => None,
                Ok(RealmState::Open(number)) => Some(Ok(number)),
                Err(why) => Some(Err(why)),
            };
            found.is_some()
        });
        found.unwrap()
    }

    fn entity(&self, number: RealmId) -> Option<Entity> {
        entity_of(self.app.world(), number)
    }

    /// Somebody is in the realm `number`, shown the land around its middle.
    fn enters(&mut self, number: RealmId) -> Entity {
        let interest = Interest::new(2, 1).unwrap();
        let mut stream = ChunkStream::new(&StreamingLimits {
            interest,
            ..StreamingLimits::default()
        });
        stream.chunks_mut().set_centre(HERE);
        let world = self.app.world_mut();
        world.spawn((stream, InRealm(number))).id()
    }

    fn close(self) {
        let Self { app, loads, writer } = self;
        drop((app, loads));
        writer.shutdown().unwrap();
    }
}

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);

fn of_file(name: &str) -> RealmName {
    RealmName::only(format!("mymod:{name}"))
}

/// What the blocks of a chunk owe: recorded, and asked after by nobody but the realm that closes.
fn owes(running: &mut Running, number: RealmId) {
    let give = OwedGive {
        local: LocalPos::default(),
        what: OwedWhat::Container,
    };
    let mut saves = running.app.world_mut().resource_mut::<ChunkSaves>();
    saves.of_mut(number).record_owed(HERE, vec![give]);
}

#[test]
fn a_realm_opens_stays_for_who_is_in_it_and_is_found_again_as_it_was() {
    let temp = TempDir::new("realms", "life");
    let (registry, _) = shipped_content();
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry));
    let arena = of_file("arena");
    assert_eq!(running.ask(&arena), Ok(RealmState::Opening));
    let number = running.comes_to(&arena).unwrap();
    assert!(!number.is_main());
    let realm = running.entity(number).unwrap();
    let spawn = running.app.world().get::<SpawnPoint>(realm).unwrap().0;
    // On the ground, in the middle of its cell.
    assert_eq!(spawn.block(), BlockPos::new(0, 11, 0));
    assert!(running.app.world().get::<Lying>(realm).is_some());

    let somebody = running.enters(number);
    let is_loaded = |running: &Running| {
        let blocks = running.app.world().get::<RealmBlocks>(realm);
        blocks.is_some_and(|blocks| blocks.chunk(HERE).is_some())
    };
    running.until("its land is there", |running| is_loaded(running));
    let blocks = running.app.world().get::<RealmBlocks>(realm).unwrap();
    assert_ne!(blocks.block(BlockPos::new(3, 10, 3)), Some(BlockId::AIR));
    assert_eq!(blocks.block(BlockPos::new(3, 11, 3)), Some(BlockId::AIR));
    // Nobody asks for it any more, and it is no less theirs.
    for _ in 0..4 * LIMITS.idle_ticks {
        running.tick();
    }
    assert_eq!(running.entity(number), Some(realm));

    assert!(running.app.world_mut().despawn(somebody));
    running.until("it closes", |running| running.entity(number).is_none());
    let world = running.app.world_mut();
    assert!(world.get_entity(realm).is_err());
    assert_eq!(world.resource::<WorldRealms>().open().count(), 0);
    // Explored: a later generator does not change what was seen there.
    let chunk = ChunkKey::of(number, HERE).unwrap();
    assert!(running.loads.load_blocking(chunk).unwrap().is_some());

    assert_eq!(running.comes_to(&arena), Ok(number));
    running.close();
}

/// What its file says is its own, and stays; the rest is as in the world, then and after a command.
#[test]
fn a_realm_has_what_its_file_says_and_the_rest_from_the_world() {
    use crate::between_players::PlayersHarmPlayers;
    use crate::danger::WorldDanger;
    use crate::gauges::{BodyRules, RealmGives};
    use crate::inventory::DropsOnDeath;
    use crate::joining::Lent;
    use crate::realm::{begins_as_main, follow};
    use crate::skies::{RealmSky, WorldDay, WorldWeather};
    use game_sim::{HOUR, Skies};

    let temp = TempDir::new("realms", "rules");
    let (registry, pack) = shipped_content();
    let skies = pack.content.skies;
    let (sky, rules) = skies.world().unwrap();
    let says = FLAT.strip_suffix(')').unwrap();
    let night = format!(
        r#"{says}, sky: "{sky}", hour: 0, danger: "mossholm_survival:calm", players_harm: true, on_death: Keep,
            mode: "mossholm_survival:creative", statuses: ["mossholm_survival:aiming"])"#
    );
    let files = [("arena.ron", FLAT), ("night.ron", night.as_str())];
    let mut running = Running::new(&temp, realms_of(&files, registry));
    let world = running.app.world_mut();
    begins_as_main::<WorldDay>(world);
    begins_as_main::<WorldWeather>(world);
    begins_as_main::<WorldDanger>(world);
    begins_as_main::<PlayersHarmPlayers>(world);
    begins_as_main::<DropsOnDeath>(world);
    world.insert_main(WorldDay::first(Some(rules), 0));
    world.insert_main(WorldWeather::first(Some(rules), [3; 32]));
    world.insert_main(WorldDanger::opened(pack.rules.dangers.clone(), None));
    world.insert_main(DropsOnDeath(true));
    world.init_main::<RealmSky>();
    world.insert_resource(Skies(skies.clone()));
    let free = pack.content.modes.number("mossholm_survival:creative");
    world.insert_resource(game_sim::GameModes(pack.content.modes));
    let names = game_sim::GaugeNames::default();
    let bodies = BodyRules::new(Arc::default(), Arc::default(), &names)
        .with_statuses(&pack.rules.statuses, &names);
    let aiming = bodies.statuses.number("mossholm_survival:aiming").unwrap();
    world.insert_resource(bodies);
    (running.app).add_systems(
        Update,
        (follow::<PlayersHarmPlayers>, follow::<WorldDanger>),
    );

    let (arena, night) = (of_file("arena"), of_file("night"));
    let open = |running: &mut Running, of| {
        let number = running.comes_to(of).unwrap();
        // It stays, however long the other one takes to open.
        running.enters(number);
        running.entity(number).unwrap()
    };
    let alike = open(&mut running, &arena);
    let own = open(&mut running, &night);
    let world = running.app.world_mut();
    let day = world.main_state::<WorldDay>().unwrap().clone();
    let weather = world.main_state::<WorldWeather>().unwrap().clone();
    assert_eq!(world.get::<WorldDay>(alike), Some(&day));
    assert_eq!(world.get::<WorldWeather>(alike), Some(&weather));
    assert_eq!(world.get::<RealmSky>(alike), Some(&RealmSky(None)));
    assert_eq!(world.get::<DropsOnDeath>(alike), Some(&DropsOnDeath(true)));
    assert_eq!(world.get::<Lent>(alike), Some(&Lent::default()));
    let lent = world.get::<Lent>(own).unwrap();
    assert_eq!((lent.mode, &lent.set), (free, &None));
    assert!(free.is_some());
    assert_eq!(world.get::<RealmGives>(own).unwrap().0, [aiming]);
    for clock in [0, 1_000_000] {
        let hour = world.get::<WorldDay>(own).unwrap().anchor().hour(clock);
        assert_eq!(hour / HOUR, 0);
    }
    assert_ne!(world.get::<WorldWeather>(own), Some(&weather));
    assert_eq!(world.get::<DropsOnDeath>(own), Some(&DropsOnDeath(false)));

    // As commands do.
    world.insert_main(PlayersHarmPlayers(true));
    let hard = Some("mossholm_survival:hard".to_owned());
    world.insert_main(WorldDanger::opened(pack.rules.dangers, hard));
    running.tick();
    let of = |running: &Running, realm| {
        let world = running.app.world();
        let danger = world.get::<WorldDanger>(realm).unwrap().name();
        let harm = world.get::<PlayersHarmPlayers>(realm).unwrap().0;
        (danger.map(str::to_owned), harm)
    };
    let named = |name: &str| Some(format!("mossholm_survival:{name}"));
    assert_eq!(of(&running, alike), (named("hard"), true));
    assert_eq!(of(&running, own), (named("calm"), true));
    running.app.insert_main(PlayersHarmPlayers(false));
    running.tick();
    assert_eq!(of(&running, alike), (named("hard"), false));
    assert_eq!(of(&running, own), (named("calm"), true));

    // What a command changed in it, over its file, found again the day it opens.
    let world = running.app.world_mut();
    let kept = vec![
        (MetaKey::Danger, "mossholm_survival:hard".to_owned()),
        (MetaKey::PlayersHarmPlayers, "no".to_owned()),
        (MetaKey::DayAnchor, day.record().unwrap()),
        (MetaKey::Weather, "nothing that can be read".to_owned()),
    ];
    let rules = world.resource::<WorldRealms>().described["mymod:night"]
        .rules
        .clone();
    rules.give_kept(&mut world.entity_mut(own), kept, WorldClock::at(0));
    assert_eq!(of(&running, own), (named("hard"), false));
    let hour = running.app.world().get::<WorldDay>(own).unwrap();
    assert_eq!(hour.anchor().hour(0), 0, "its file says the hour");

    // And undone: as its file says, and for the other as in the main one.
    for (realm, asked, name) in [(own, &night, "calm"), (alike, &arena, "hard")] {
        let Ok(RealmState::Open(number)) = running.ask(asked) else {
            panic!("it is not open");
        };
        for key in MetaKey::OF_REALMS {
            follows_again(running.app.world_mut(), number, key);
        }
        let harm = realm == own;
        assert_eq!(of(&running, realm), (named(name), harm));
    }
    running.close();
}

/// Who asks once and goes away keeps nothing open.
#[test]
fn a_realm_nobody_enters_closes_by_itself() {
    let temp = TempDir::new("realms", "lease");
    let (registry, _) = shipped_content();
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry));
    running.ask(&of_file("arena")).unwrap();
    let open = |running: &Running| running.app.world().resource::<WorldRealms>().open().count();
    running.until("it opens", |running| open(running) == 1);
    running.until("it closes", |running| open(running) == 0);
    let known = &running.app.world().resource::<WorldRealms>().known;
    assert!(known.is_empty());
    running.close();
}

/// The writer waits for a lock another program holds: what a realm did is not on disk, and the realm stays until it is,
/// even for rows no chunk waits for.
#[test]
fn a_realm_does_not_close_before_all_it_did_is_on_disk() {
    let temp = TempDir::new("realms", "kept");
    let (registry, _) = shipped_content();
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry));
    let number = running.comes_to(&of_file("arena")).unwrap();
    let lock = WriteLock::hold(&temp.db());
    owes(&mut running, number);
    for _ in 0..6 * LIMITS.idle_ticks {
        running.tick();
    }
    assert!(running.entity(number).is_some(), "nothing of it is on disk");
    lock.release();
    running.until("it closes", |running| running.entity(number).is_none());
    let rows = running.loads.load_realm_blocking(number).unwrap();
    assert_eq!(rows.owed.len(), 1);
    // And it has them when it opens again.
    assert_eq!(running.comes_to(&of_file("arena")), Ok(number));
    let realm = running.entity(number).unwrap();
    let owed = running.app.world().get::<OwedGives>(realm).unwrap();
    assert!(!owed.is_empty());
    running.close();
}

/// Somebody who asks while it waits to close finds it open, the same.
#[test]
fn a_realm_about_to_close_stays_for_who_asks() {
    let temp = TempDir::new("realms", "again");
    let (registry, _) = shipped_content();
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry));
    let arena = of_file("arena");
    let number = running.comes_to(&arena).unwrap();
    let realm = running.entity(number);
    let lock = WriteLock::hold(&temp.db());
    owes(&mut running, number);
    for _ in 0..3 * LIMITS.idle_ticks {
        running.tick();
    }
    assert_eq!(running.ask(&arena), Ok(RealmState::Open(number)));
    lock.release();
    for _ in 0..5 * LIMITS.idle_ticks {
        running.ask(&arena).unwrap();
        running.tick();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(running.entity(number), realm);
    running.close();
}

/// Its pack changed the file since: what was built there stands on the ground it was built on.
#[test]
fn a_realm_keeps_the_land_it_was_made_with() {
    let temp = TempDir::new("realms", "land");
    let (registry, _) = shipped_content();
    let arena = of_file("arena");
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry.clone()));
    let number = running.comes_to(&arena).unwrap();
    running.close();

    let higher = FLAT.replace("top: 10", "top: 40");
    let realms = realms_of(&[("arena.ron", &higher), ("other.ron", &higher)], registry);
    let mut running = Running::new(&temp, realms);
    assert_eq!(running.comes_to(&arena), Ok(number));
    let other = running.comes_to(&of_file("other")).unwrap();
    let ground = [number, other].map(|number| {
        let realm = running.entity(number).unwrap();
        let spawn = running.app.world().get::<SpawnPoint>(realm);
        spawn.unwrap().0.block().y
    });
    assert_eq!(ground, [11, 41]);
    running.close();
}

/// Its land numbers its biomes in an order of its own, and what the packs name there is found by the numbers of all lands.
#[test]
fn the_biomes_of_a_realm_go_by_the_numbers_of_all_lands() {
    use game_content::realms::{Generation, RealmLand as FileLand};
    use game_content::skies::PackSkies;
    use game_worldgen::WorldGenerator;

    let (registry, _) = shipped_content();
    let text = include_str!("../../../../content/mossholm_survival/world/worldgen.ron");
    let land = game_content::worldgen::load_worldgen(text, &registry).unwrap();
    let mut main = land.clone();
    main.biomes.rotate_left(1);
    main.caves.as_mut().unwrap().biomes.rotate_left(1);
    let fluids = game_content::test_support::shipped_fluids();
    let generator = WorldGenerator::with_fluids(5, &land, &registry, &fluids).unwrap();
    let registry = Arc::new(registry);
    let maker = LandMaker {
        registry: Arc::clone(&registry),
        items: ItemRegistry::default(),
        fluids,
        skies: PackSkies::default(),
        biomes: WorldBiomes::of(&main),
        columns: LandColumns::new(1),
    };
    let kept = Generation::Land(FileLand {
        text: text.into(),
        changes: Arc::default(),
        settings: Arc::new(land.clone()),
    });
    let stored = StoredRealm {
        id: RealmId::new(3).unwrap(),
        name: "mymod:deep".to_owned(),
        key: String::new(),
        seed: 5,
        land: StoredLand {
            format: KEPT_GENERATION_FORMAT,
            data: kept.to_kept(LandEdge::WORLD).unwrap().into_bytes().into(),
        },
        generator: GENERATOR_VERSION,
        made: 0,
        ends: None,
        members: Vec::new(),
    };
    let made = maker.make(&stored, &Said::default()).unwrap();
    for (x, z) in [(0, 0), (3_000, -2_000), (-9_000, 7_000)] {
        let own = usize::from(generator.estimate(x, z).biome.0);
        let found = made.generator.biomes_at(BlockPos::new(x, 60, z)).surface;
        let name = maker.biomes.surface_names().nth(found.unwrap().into());
        assert_eq!(name, Some(land.biomes[own].name.as_str()));
        assert_ne!(usize::from(found.unwrap()), own);
    }
}

/// Its land is made of a block no pack has any more: it stays shut and says why, and nothing else suffers from it.
#[test]
fn a_realm_whose_land_cannot_be_made_says_why() {
    let temp = TempDir::new("realms", "gone");
    let (registry, _) = shipped_content();
    let arena = of_file("arena");
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry));
    let number = running.comes_to(&arena).unwrap();
    running.close();

    let air = BlockDef {
        name: "mossholm:air".to_owned(),
        flags: BlockFlags::default(),
        color: [0; 3],
    };
    let bare = BlockRegistry::new(vec![air]).unwrap();
    let void = "(generation: empty, arrival: (4, 64, -3))";
    let files = [("arena.ron", FLAT), ("void.ron", void)];
    let mut running = Running::new(&temp, realms_of(&files, bare));
    let Err(RealmRefused::Broken(why)) = running.comes_to(&arena) else {
        panic!("it opened");
    };
    assert!(why.contains("no block `mossholm_survival:stone`"), "{why}");
    assert_eq!(running.entity(number), None);
    let void = running.comes_to(&of_file("void")).unwrap();
    let realm = running.entity(void).unwrap();
    let spawn = running.app.world().get::<SpawnPoint>(realm).unwrap().0;
    assert_eq!(spawn.block(), BlockPos::new(4, 64, -3));
    running.close();
}

#[test]
fn a_realm_is_refused_to_whom_it_cannot_be_given() {
    let temp = TempDir::new("realms", "refused");
    let (registry, _) = shipped_content();
    let free = FLAT.strip_suffix(')').unwrap();
    let free = format!(r#"{free}, mode: "mossholm_survival:creative")"#);
    let (flat, many) = (("flat.ron", FLAT), on_demand());
    let files = [flat, ("arena.ron", &many), ("free.ron", free.as_str())];
    let mut running = Running::new(&temp, realms_of(&files, registry));
    let arena = keyed;
    assert_eq!(running.ask(&of_file("arena")), Err(RealmRefused::OnDemand));
    let flat = RealmName {
        key: "a".to_owned(),
        ..of_file("flat")
    };
    assert_eq!(running.ask(&flat), Err(RealmRefused::HasNoKey));
    let none = of_file("none");
    assert_eq!(
        running.ask(&none),
        Err(RealmRefused::Unknown("mymod:none".to_owned()))
    );
    // Neither its mode nor its statuses change a rule that the server keeps.
    let world = running.app.world_mut();
    let never = RuleSet::NONE.and("fly").unwrap();
    world.resource_mut::<RealmLimits>().modes_never = never;
    assert_eq!(
        running.ask(&of_file("free")),
        Err(RealmRefused::NeverLent("fly"))
    );
    let realms = running.app.world().resource::<WorldRealms>();
    let said = realms.state_of("mymod:free").unwrap();
    assert_eq!(said, Err(RealmRefused::NeverLent("fly")));

    let long = running.ask(&arena(&"k".repeat(65)));
    assert!(matches!(long, Err(RealmRefused::Broken(_))), "{long:?}");

    // Two of one file are two realms, one on its way at a time; a third has no room.
    assert_eq!(running.makes(&arena("a"), None), Ok(RealmState::Opening));
    assert_eq!(running.makes(&arena("b"), None), Ok(RealmState::Opening));
    assert_eq!(running.ask(&arena("c")), Err(RealmRefused::TooMany));
    let mut open = Vec::new();
    running.until("both open", |running| {
        let on_their_way = |realms: &WorldRealms| {
            let known = realms.known.values();
            known.filter(|known| known.stage.is_on_its_way()).count()
        };
        assert!(on_their_way(running.app.world().resource::<WorldRealms>()) <= 1);
        open = [arena("a"), arena("b")]
            .map(|name| running.ask(&name).unwrap())
            .into_iter()
            .filter(|state| matches!(state, RealmState::Open(_)))
            .collect();
        open.len() == 2
    });
    assert_ne!(open[0], open[1]);

    // Those that are open hold as much as they may, until a tick finds that they do not.
    let world = running.app.world_mut();
    world.resource_mut::<RealmLimits>().open_most = 9;
    world.resource_mut::<WorldRealms>().chunks = LIMITS.chunks_most;
    assert_eq!(running.ask(&arena("c")), Err(RealmRefused::TooMuchLand));
    assert_eq!(running.ask(&arena("a")), Ok(open[0]), "it is open");
    running.tick();
    assert_eq!(running.ask(&arena("c")), Ok(RealmState::Opening));
    running.close();
}

fn keyed(key: &str) -> RealmName {
    RealmName {
        key: key.to_owned(),
        ..of_file("arena")
    }
}

/// The numbers of the realms that ended.
#[derive(Resource, Default)]
struct Ended(Vec<u32>);

fn on_demand_at(temp: &TempDir) -> Running {
    let (registry, _) = shipped_content();
    let realms = realms_of(&[("arena.ron", &on_demand())], registry);
    let mut running = Running::new(temp, realms);
    (running.app.init_resource::<Ended>()).add_observer(
        |ended: On<'_, '_, ending::RealmEnded>, mut all: ResMut<'_, Ended>| {
            all.0.push(ended.0.id.get());
        },
    );
    running
}

/// Who goes back to one that is no more, or is found there, has none made: a script of its pack alone does.
#[test]
fn a_realm_made_on_demand_is_made_by_who_makes_it() {
    let temp = TempDir::new("realms", "found");
    let mut running = on_demand_at(&temp);
    let arena = keyed("a");
    assert_eq!(running.comes_to(&arena), Err(RealmRefused::Gone));
    let made = running.until_open(|running| running.makes(&arena, None));
    assert!(made.is_ok(), "{made:?}");
    assert_eq!(running.comes_to(&arena), made);
    running.close();
}

/// One that is ended leaves its key at once: who asks for it again, in the same tick, is given another, and the first goes.
#[test]
fn a_realm_that_was_ended_is_not_found_again() {
    let temp = TempDir::new("realms", "ended");
    let mut running = on_demand_at(&temp);
    let arena = keyed("a");
    let opens = |running: &mut Running| {
        let open = running.until_open(|running| match running.makes(&keyed("a"), None) {
            // Until it is closed.
            Err(RealmRefused::Ending) => Ok(RealmState::Opening),
            said => said,
        });
        open.unwrap()
    };
    let first = opens(&mut running);
    let ends = |running: &mut Running| {
        let mut realms = running.app.world_mut().resource_mut::<WorldRealms>();
        assert!(realms.end(&keyed("a")));
    };
    ends(&mut running);
    let second = opens(&mut running);
    assert_ne!(first, second);
    // Closed for a while, then ended and asked for at once.
    running.until("it closes", |running| running.entity(second).is_none());
    ends(&mut running);
    let third = opens(&mut running);
    assert!(![first, second].contains(&third));
    running.until("both are gone", |running| {
        running.app.world().resource::<Ended>().0.len() == 2
    });
    let ended = &running.app.world().resource::<Ended>().0;
    assert_eq!(*ended, [first.get(), second.get()]);
    assert_eq!(running.comes_to(&arena), Ok(third));
    running.close();
}

/// Who goes in and out uses up what a player may have made, and leaves the others theirs, be it of the same realm.
#[test]
fn a_player_has_so_many_realms_made_and_no_more() {
    let temp = TempDir::new("realms", "often");
    let mut running = on_demand_at(&temp);
    let world = running.app.world_mut();
    *world.resource_mut::<RealmLimits>() = RealmLimits {
        made_per_hour: 9,
        made_per_hour_by_pack: 9,
        made_per_hour_by_player: 1,
        ..LIMITS
    };
    let made = |running: &mut Running, player: u32| {
        let makes = MadeFor::Player {
            player: PlayerId::new(player).unwrap(),
            alone: false,
        };
        running.until_open(|running| {
            let world = running.app.world_mut();
            let (limits, now) = (*world.resource::<RealmLimits>(), *world.resource::<Tick>());
            let mut realms = world.resource_mut::<WorldRealms>();
            match realms.wants((&keyed("a"), makes), &limits, now) {
                Err(RealmRefused::Ending) => Ok(RealmState::Opening),
                said => said,
            }
        })
    };
    let first = made(&mut running, 1).unwrap();
    let ends = |running: &mut Running| {
        let mut realms = running.app.world_mut().resource_mut::<WorldRealms>();
        assert!(realms.end(&keyed("a")));
    };
    ends(&mut running);
    assert_eq!(made(&mut running, 1), Err(RealmRefused::TooManyMade));
    // The same key is asked for by another, once it is tried again.
    let second = running.until_open(|running| {
        let world = running.app.world_mut();
        let (limits, now) = (*world.resource::<RealmLimits>(), *world.resource::<Tick>());
        let makes = MadeFor::Player {
            player: PlayerId::new(2).unwrap(),
            alone: false,
        };
        let mut realms = world.resource_mut::<WorldRealms>();
        match realms.wants((&keyed("a"), makes), &limits, now) {
            Err(why) if why.passes() => Ok(RealmState::Opening),
            said => said,
        }
    });
    assert_ne!(second.unwrap(), first);
    running.close();
}

#[derive(Resource, Default)]
struct Refused(Vec<RealmRefused>);

/// One that could not be made for now is still for those alone whom it was asked for, and its refusal is told.
#[test]
fn a_realm_for_some_players_stays_so_while_it_waits() {
    let temp = TempDir::new("realms", "members");
    let mut running = on_demand_at(&temp);
    (running.app.init_resource::<Refused>()).add_observer(
        |refused: On<'_, '_, RealmNotOpened>, mut all: ResMut<'_, Refused>| {
            all.0.push(refused.why.clone());
        },
    );
    let limits = |running: &mut Running, most: usize| {
        let world = running.app.world_mut();
        world.resource_mut::<RealmLimits>().made_per_hour = most;
    };
    limits(&mut running, 0);
    let arena = keyed("a");
    let list = || Some(vec![PlayerId::FIRST]);
    let said = running.until_open(|running| running.makes(&arena, list()));
    assert_eq!(said, Err(RealmRefused::TooManyMade));
    running.tick();
    let told = &running.app.world().resource::<Refused>().0;
    assert_eq!(*told, [RealmRefused::TooManyMade]);
    limits(&mut running, 3);
    // No script says who, from then on. This world knows no player yet: the list is not forgotten if it is refused for that, where a
    // realm without one would open.
    let said = running.until_open(|running| match running.ask(&arena) {
        Err(RealmRefused::TooManyMade) => Ok(RealmState::Opening),
        said => said,
    });
    let Err(why) = said else {
        panic!("it is anybody's");
    };
    assert!(why.to_string().contains("the world does not know"), "{why}");
    running.close();
}

/// One whose land cannot be made any more still ends, and gives back what is there.
#[test]
fn a_realm_that_does_not_open_ends_all_the_same() {
    let temp = TempDir::new("realms", "lost");
    let mut running = on_demand_at(&temp);
    let arena = keyed("a");
    let number = running
        .until_open(|running| running.makes(&arena, None))
        .unwrap();
    running.close();

    // Another block has the place of the one it is made of.
    let of = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    };
    let gone = vec![
        of("mossholm:air", BlockFlags::default()),
        of("mossholm_survival:stone", BlockFlags::UNKNOWN_BLOCK),
    ];
    let gone = BlockRegistry::new(gone).unwrap();
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", &on_demand())], gone));
    (running.app.init_resource::<Ended>()).add_observer(
        |ended: On<'_, '_, ending::RealmEnded>, mut all: ResMut<'_, Ended>| {
            all.0.push(ended.0.id.get());
        },
    );
    let refused = running.comes_to(&arena);
    assert!(
        matches!(refused, Err(RealmRefused::Broken(_))),
        "{refused:?}"
    );
    // As if a minute had passed.
    running.until("it ends", |running| {
        let mut realms = running.app.world_mut().resource_mut::<WorldRealms>();
        realms.endings.wait = 0;
        !running.app.world().resource::<Ended>().0.is_empty()
    });
    assert_eq!(running.app.world().resource::<Ended>().0, [number.get()]);
    running.close();
}

/// What the world keeps of a block that no pack has any more is its number alone: the realm made of it stays shut.
#[test]
fn a_block_that_is_gone_makes_no_land() {
    let gone = |name: &str| BlockDef {
        name: name.to_owned(),
        flags: BlockFlags::UNKNOWN_BLOCK,
        color: [0; 3],
    };
    let air = BlockDef {
        flags: BlockFlags::default(),
        ..gone("mossholm:air")
    };
    const STONE: &str = "mossholm_survival:stone";
    let registry = BlockRegistry::new(vec![air, gone(STONE)]).unwrap();
    assert!(game_content::realms::block_named(&registry, STONE).is_err());
    let (registry, _) = shipped_content();
    let stone = game_content::realms::block_named(&registry, STONE);
    assert_eq!(stone.ok(), registry.id_of(STONE));
}

/// What players would do there would be lost.
#[test]
fn no_realm_opens_once_the_saves_are_halted() {
    let temp = TempDir::new("realms", "halted");
    let (registry, _) = shipped_content();
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry));
    let mut saves = running.app.world_mut().resource_mut::<ChunkSaves>();
    saves.halt("a test");
    let arena = of_file("arena");
    assert_eq!(running.comes_to(&arena), Err(RealmRefused::Unsaved));
    running.close();
}

/// Nobody goes where a pack that guards does not, be the realm open or not; who is there stays.
#[test]
fn a_realm_lets_nobody_in_without_its_guards() {
    let temp = TempDir::new("realms", "guards");
    let (registry, _) = shipped_content();
    let guards = RealmGuards(vec!["claims".to_owned()]);
    let realms = realms_of(&[("arena.ron", FLAT)], registry).guarded_by(&guards);
    let mut running = Running::new(&temp, realms);
    let arena = of_file("arena");
    let unguarded = || Err(RealmRefused::Unguarded("claims".to_owned()));
    let guarding = |running: &mut Running, packs: &[&str]| {
        let packs = packs.iter().map(|&pack| pack.to_owned()).collect();
        let world = running.app.world_mut();
        world.resource_mut::<WorldRealms>().set_guarding(packs);
    };
    assert_eq!(running.ask(&arena), unguarded());
    guarding(&mut running, &["other"]);
    assert_eq!(running.ask(&arena), unguarded());
    guarding(&mut running, &["claims", "other"]);
    let number = running.comes_to(&arena).unwrap();
    // One of its scripts is stopped.
    guarding(&mut running, &["other"]);
    assert_eq!(running.ask(&arena), unguarded());
    let world = running.app.world();
    let said = world.resource::<WorldRealms>().state_of("mymod:arena");
    assert_eq!(said, Some(unguarded()));
    running.tick();
    assert!(
        running.entity(number).is_some(),
        "it does not close for that"
    );
    guarding(&mut running, &["claims"]);
    assert_eq!(running.ask(&arena), Ok(RealmState::Open(number)));
    running.close();
}

/// A number names one stack, in whatever realm it lies: clients and scripts are told of it by nothing else.
#[test]
fn the_stacks_of_a_realm_that_opens_are_counted_with_the_others() {
    let temp = TempDir::new("realms", "stacks");
    let (registry, _) = shipped_content();
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry));
    let puts = |lying: Option<Mut<'_, Lying>>, slot| {
        let lies = crate::lying::tests::lies(4, 0, slot);
        lying.unwrap().put(lies, false).unwrap()
    };
    let first = puts(running.app.world_mut().main_state_mut(), 0);
    let number = running.comes_to(&of_file("arena")).unwrap();
    let realm = running.entity(number).unwrap();
    let there = puts(running.app.world_mut().get_mut(realm), 0);
    let here = puts(running.app.world_mut().main_state_mut(), 1);
    assert!(first != there && there != here && first != here);
    running.close();
}

/// The server stops while one opens, whatever it waits for: the next start finds the file sound.
#[test]
fn a_realm_may_be_left_half_way() {
    let temp = TempDir::new("realms", "half-way");
    let (registry, _) = shipped_content();
    let arena = of_file("arena");
    for ticks in 0..4 {
        let realms = realms_of(&[("arena.ron", FLAT)], registry.clone());
        let mut running = Running::new(&temp, realms);
        running.ask(&arena).unwrap();
        for _ in 0..ticks {
            running.tick();
        }
        running.close();
    }
    let mut running = Running::new(&temp, realms_of(&[("arena.ron", FLAT)], registry));
    let first = running.comes_to(&arena).unwrap();
    assert_eq!(first.get(), 1, "one was made, however often it was begun");
    running.close();
}

/// What is kept of a realm elsewhere than on its entity goes with it, and the main one never closes.
#[test]
fn what_is_kept_by_realm_is_forgotten_as_it_closes() {
    let mut app = App::new();
    app.insert_main(RealmBlocks::default());
    let number = RealmId::new(3).unwrap();
    crate::realm::open_realm(app.world_mut(), number);
    app.add_systems(
        Update,
        |realms: Realms<'_, '_, &'static RealmBlocks>,
         mut kept: Local<'_, BTreeMap<RealmId, u8>>,
         mut seen: Local<'_, u32>| {
            realms.forget_closed(&mut kept);
            *seen += 1;
            // Another opened meanwhile: there are as many as before.
            let were: Vec<u32> = kept.keys().map(|realm| realm.get()).collect();
            assert_eq!(were, if *seen == 1 { vec![] } else { vec![0] });
            for &number in &*realms.numbers() {
                kept.insert(number, 1);
            }
            assert_eq!(kept.len(), 2);
        },
    );
    app.update();
    let world = app.world_mut();
    assert!(crate::realm::close_realm(world, number));
    assert!(!crate::realm::close_realm(world, number), "once");
    assert!(!crate::realm::close_realm(world, RealmId::MAIN));
    crate::realm::open_realm(world, RealmId::new(4).unwrap());
    app.update();
}
