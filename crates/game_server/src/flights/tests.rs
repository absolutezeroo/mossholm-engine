//! Drawing, throwing and flying in a headless app: what a client may not do, what is taken, what a flight strikes and
//! where its stack is at each moment.

use crate::realm::{InRealm, MainState as _, RealmBlocks, open_realm};
use std::num::NonZeroU16;

use game_content::items::{Drawn, ItemRegistry, ItemType, ThrownItems, Throws};
use game_content::pack::parse_manifest;
use game_content::pack_rules::{HarmSource, StatusSource, load_harms, load_statuses};
use game_content::projectiles::{Bounces, Flight, FlightTable, PackProjectiles, ProjectileRules};
use game_content::test_support::{
    GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, GAME_STATUS_FILES, shipped,
};
use game_net::{Act, PlayerAction};
use game_persistence::{
    IdentityProvider, ItemOp, PlayerSession, RealmId, StoredGrants, StoredStack,
};
use game_protocol::{ItemId, MoveInput};
use game_sim::{
    Blocks, GaugeNames, Gauges, Items, MoveState, PlayerInput, SimPos, SimVel, Statuses, Tick,
    VoxelWorld,
};
use game_voxel::SUB_BLOCK_UNITS;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::*;
use crate::between_players::PlayersHarmPlayers;
use crate::creatures::tests::{Shipped, feet, field, gauge, shipped_and};
use crate::creatures::{CreatureJudge, LetsTouch, Touching};
use crate::creatures::{Creatures, Kinds};
use crate::drawing::{DrawJudge, Drawing, Handles, Handling, LetsDraw, Releases};
use crate::edit::EditLimits;
use crate::effects::{ParticlesAsked, SoundsAsked};
use crate::gauges::{BodyRules, GaugeRules, PlayerGauges};
use crate::inventory::{
    Answer, Draws, Inventory, InventoryLimits, ItemIds, LyingStacks, SelectedSlot, improve,
    improving,
};
use crate::lying::{Lying, LyingLimits};
use crate::mechanisms::{FlowRules, TouchRules};
use crate::player_interest::PlayerInterest;
use crate::protected::{Area, AreaRules};
use crate::rights::ServerRights;
use crate::session::{SessionPlayer, Sessions};
use crate::trail::PlayerTrail;
use crate::world::{ChunkSaves, WorldClock};

const LIFE: &str = "mossholm_survival:life";
/// Drawn in 15 ticks, from the 3rd on; takes sticks.
const BOW: &str = "mossholm_survival:stone_sword";
/// Thrown itself at once.
const STICK: &str = "mossholm_survival:stick";
const BOW_TYPE: Drawn = Drawn {
    least_ms: 100,
    full_ms: 500,
};
/// In front of the player, at six blocks.
const FAR: (i32, i32) = (0, -6);

struct Game {
    app: App,
    player: Entity,
    link: Entity,
    creatures: Vec<CreatureId>,
}

/// What a projectile that takes 6 does, and `more`.
fn dart(more: &str) -> String {
    format!(r#"(strikes: Some((harm: "mossholm_survival:blow", amount: 6)), {more})"#)
}

impl Game {
    /// A player in the middle of the field that looks north and holds a bow, then ten sticks, then a bow; a creature with
    /// 100 of life at each of the places, and sticks that fly straight as `rules` say.
    fn new(places: &[(i32, i32)], rules: &str) -> Self {
        let there = shipped_and(&[(
            "dummy.ron",
            r#"(body: "cow", gauges: {"life": (max: 100, at_min: die)})"#,
        )]);
        let world = field();
        let mut all = Creatures::default();
        let creatures = (places.iter())
            .map(|&(x, z)| there.put(&mut all, &world, "dummy", x, z))
            .collect();
        let Shipped {
            blocks,
            bodies,
            kinds,
            ..
        } = there;
        let loaded = shipped();
        let manifest = parse_manifest(GAME_MANIFEST).unwrap();
        let harms = HarmSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_HARM_FILES,
        };
        let harms = load_harms(&[harms], &loaded).unwrap();
        let statuses = StatusSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_STATUS_FILES,
            changes: &[],
        };
        let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
        let touch = TouchRules::new(&loaded.rules.touch, &harms, &blocks);
        let names = GaugeNames(loaded.gauges.table());
        let bodies_of = BodyRules::new(FlowRules::default().into(), touch.into(), &names)
            .with_statuses(&statuses, &names);

        let implicit = ron::extensions::Extensions::IMPLICIT_SOME;
        let options = ron::Options::default().with_default_extension(implicit);
        let rules: ProjectileRules = options.from_str(rules).unwrap();
        let bounces = match rules.on_block {
            game_content::projectiles::OnBlock::Bounces { percent, times } => {
                Some(Bounces { percent, times })
            }
            _ => None,
        };
        let flight = Flight {
            gravity: 0,
            drag: 0,
            size: 400,
            lasts_ms: 2_000,
            bounces,
            through: Vec::new(),
            shows: None,
        };
        let flights = FlightTable::new(vec![("a:dart".to_owned(), flight)]).unwrap();
        let packs = PackProjectiles::of([("a:dart".to_owned(), rules)]);
        let does = FlightRules::new(&packs, &ThrownItems::default(), &bodies_of);
        let stick = loaded.items.id_of(STICK).unwrap();
        let types: Vec<ItemType> = (loaded.items.iter())
            .map(|(_, item)| {
                let mut item = item.clone();
                if item.name == BOW {
                    item.drawn = Some(BOW_TYPE);
                    item.throws = Some(Throws {
                        takes: vec![stick],
                        speed: 60_000,
                    });
                }
                if item.name == STICK {
                    item.projectile = Some(0);
                    item.throws = Some(Throws {
                        takes: Vec::new(),
                        speed: 60_000,
                    });
                }
                item
            })
            .collect();
        let items = ItemRegistry::new(types, &blocks).unwrap();
        let items = items.with_flights(flights).unwrap();

        let server = ServerRights::builtin();
        let rights = server.rights_with(IdentityProvider::DevClient, &StoredGrants::default(), 0);
        let mut app = App::new();
        app.insert_resource(does)
            .insert_resource(bodies_of)
            .insert_resource(Items(items))
            .insert_resource(Blocks(blocks))
            .insert_resource(bodies)
            .insert_resource(kinds)
            .insert_main(RealmBlocks(world))
            .insert_main(all)
            .insert_resource(server)
            .insert_resource(Tick(1))
            .insert_resource(WorldClock::at(1))
            .insert_resource(GaugeRules(Gauges::new(&loaded.gauges)))
            .insert_resource(names)
            .insert_resource(ItemIds::of(1000..2000))
            .init_main::<PlayersHarmPlayers>()
            .init_resource::<PlayerInterest>()
            .init_resource::<InventoryLimits>()
            .init_resource::<ChunkSaves>()
            .init_resource::<EditLimits>()
            .init_resource::<FlightLimits>()
            .init_main::<Flights>()
            .init_resource::<Releases>()
            .init_main::<Lying>()
            .init_resource::<LyingLimits>()
            .init_main::<LyingStacks>()
            .init_main::<ParticlesAsked>()
            .init_main::<SoundsAsked>()
            .add_systems(
                FixedPostUpdate,
                (crate::drawing::draw, way::fly, shoot::shoot, thrown::throw).chain(),
            );
        let link = app.world_mut().spawn(rights).id();
        let player = archer(app.world_mut(), link, (1, (0, 0), 0));
        if !places.is_empty() {
            // Down to the middle of bodies lower than its eyes, some blocks away.
            let down = MoveInput {
                pitch: -12,
                ..MoveInput::default()
            };
            app.world_mut().entity_mut(player).insert(PlayerInput(down));
        }
        Self {
            app,
            player,
            link,
            creatures,
        }
    }

    fn now(&self) -> Tick {
        *self.app.world().resource::<Tick>()
    }

    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            let now = Tick(self.now().0 + 1);
            self.app
                .insert_resource(now)
                .insert_resource(WorldClock::at(now.0.into()));
            self.app.world_mut().run_schedule(FixedPostUpdate);
        }
    }

    fn drawing(&mut self) -> Mut<'_, Drawing> {
        self.app.world_mut().get_mut(self.player).unwrap()
    }

    /// The client holds the use of `name`, answered at the next tick.
    fn begin(&mut self, name: &str) {
        let now = self.now();
        let kind = self.app.world().resource::<Items>().id_of(name);
        self.drawing().ask(now, kind);
        self.ticks(1);
    }

    fn let_go(&mut self) {
        let now = self.now();
        self.drawing().let_go(now);
        self.ticks(1);
    }

    /// Draws the bow for `ticks`, and lets go.
    fn shoot(&mut self, ticks: u32) {
        self.begin(BOW);
        self.ticks(ticks - 1);
        self.let_go();
    }

    fn holds(&mut self, slot: u16) {
        let world = self.app.world_mut();
        world.entity_mut(self.player).insert(SelectedSlot(slot));
    }

    /// How many sticks its player carries, and the uses taken from its first bow.
    fn has(&self) -> (u16, u16) {
        let inventory = self.app.world().get::<Inventory>(self.player).unwrap();
        let sticks = (inventory.iter()).filter(|(_, held)| held.name == STICK);
        let sticks = sticks.map(|(_, held)| held.quantity.get()).sum();
        (sticks, inventory.get(0).unwrap().wear)
    }

    fn flying(&self) -> usize {
        self.app.world().main_state::<Flights>().unwrap().len()
    }

    /// What lies in the world: how many of each, where, and whether it is stuck.
    fn lying(&self) -> Vec<(u16, BlockPos, bool)> {
        let lying = self.app.world().main_state::<Lying>().unwrap();
        let far = BlockPos::new(60, 30, 60);
        let near = BlockPos::new(-60, -30, -60);
        let found = lying.within(near, far).into_iter();
        found
            .filter_map(|id| lying.get(id))
            .map(|lies| (lies.count.get(), lies.body.cell(), lies.stuck.is_some()))
            .collect()
    }

    fn took(&self) -> Vec<i32> {
        let world = self.app.world();
        let (all, kinds) = (
            world.main_state::<Creatures>().unwrap(),
            world.resource::<Kinds>(),
        );
        let left = |id: &CreatureId| gauge((all, kinds), *id, LIFE).unwrap();
        (self.creatures.iter())
            .map(|id| 100 - left(id) / 1000)
            .collect()
    }

    fn life(&self, player: Entity) -> i32 {
        let world = self.app.world();
        let number = world.resource::<GaugeNames>().named("life").unwrap();
        let (gauges, clock) = (world.get::<PlayerGauges>(player), self.now().0.into());
        let rules = world.resource::<GaugeRules>();
        gauges.unwrap().value(rules, number, clock).unwrap() / 1000
    }

    /// Stone from the ground to 5 blocks up, `ahead` of its player.
    fn wall(&mut self, ahead: i32) {
        let stone = {
            let blocks = self.app.world().resource::<Blocks>();
            blocks.id_of("mossholm_survival:stone").unwrap()
        };
        let mut world = self
            .app
            .world_mut()
            .main_state_mut::<RealmBlocks>()
            .unwrap();
        for (x, y) in (-3..=3).flat_map(|x| (0..5).map(move |y| (x, y))) {
            world.set_block(BlockPos::new(x, y, -ahead), stone);
        }
    }

    fn ops(&self) -> Vec<ItemOp> {
        self.app.world().resource::<ChunkSaves>().pending_item_ops()
    }
}

/// `count` of `name` in a slot of the player `number`.
fn stack(number: u32, slot: u16, name: &str, count: u16) -> StoredStack {
    StoredStack {
        item: ItemId::new(u64::from(number - 1) * 10 + u64::from(slot) + 1).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::new(count).unwrap(),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }
}

/// The player `number` at `(x, z)`, that looks by `yaw`.
fn archer(
    world: &mut World,
    link: Entity,
    (number, (x, z), yaw): (u32, (i32, i32), u16),
) -> Entity {
    let session = SessionPlayer {
        player: PlayerId::new(number).unwrap(),
        session: PlayerSession::FIRST,
    };
    let look = MoveInput {
        yaw,
        ..MoveInput::default()
    };
    let (rules, names) = (
        world.resource::<GaugeRules>(),
        world.resource::<GaugeNames>(),
    );
    let gauges = PlayerGauges::entering(rules, names, &[], 1);
    let owner = ControlledBy {
        owner: link,
        lifetime: Lifetime::SessionBased,
    };
    let stacks = vec![
        stack(number, 0, BOW, 1),
        stack(number, 1, STICK, 10),
        stack(number, 2, BOW, 1),
    ];
    world
        .spawn((
            (session, owner, PlayerInput(look)),
            (Drawing::default(), PlayerAction::default()),
            (
                SimPos(feet(x, 0, z)),
                SimVel::default(),
                MoveState::default(),
            ),
            (gauges, Statuses::default(), PlayerTrail::default()),
            crate::session::Cooldowns::default(),
            (SelectedSlot(0), Inventory::from_stored(stacks)),
        ))
        .id()
}

#[test]
fn one_drawn_takes_one_and_a_use_and_strikes_who_it_meets() {
    let mut game = Game::new(&[FAR], &dart(""));
    game.begin(BOW);
    let action = *game.app.world().get::<PlayerAction>(game.player).unwrap();
    assert!(matches!(action.act, Act::Drawing { needed: 15, .. }));
    game.ticks(14);
    game.let_go();
    assert_eq!((game.has(), game.flying()), ((9, 1), 1));
    // Six blocks at two a tick.
    game.ticks(4);
    assert_eq!((game.flying(), game.took()), (0, vec![6]));
    // It is gone at both of its ends, so at the shot.
    assert_eq!(game.lying(), []);
    assert!(matches!(
        game.ops()[..],
        [ItemOp::Destroy { .. }, ItemOp::Wear { .. }]
    ));
}

#[test]
fn half_drawn_takes_half_and_hardly_drawn_nothing() {
    let mut game = Game::new(&[FAR], &dart(""));
    // None let through for a start that was answered late: it would do the least it may.
    let mut limits = game.app.world_mut().resource_mut::<EditLimits>();
    limits.mining_tolerance_ticks = 0;
    game.begin(BOW);
    game.let_go();
    assert_eq!((game.has(), game.flying()), ((10, 0), 0));
    // A start that comes too soon after the last one waits.
    game.ticks(6);
    // From the 3rd tick to the 15th, the 9th is half of the way.
    game.shoot(9);
    game.ticks(8);
    assert_eq!((game.has(), game.took()), ((9, 1), vec![3]));
}

#[test]
fn another_slot_a_stop_and_death_let_go_for_nothing() {
    let let_go = |stop: fn(&mut Game)| {
        let mut game = Game::new(&[], &dart(""));
        game.begin(BOW);
        game.ticks(10);
        stop(&mut game);
        game.let_go();
        game.ticks(2);
        let action = *game.app.world().get::<PlayerAction>(game.player).unwrap();
        assert_eq!(action.act, Act::Nothing);
        (game.has(), game.flying())
    };
    let nothing = ((10, 0), 0);
    // The other bow is not the one that was drawn.
    assert_eq!(
        let_go(|game| {
            game.holds(2);
            game.ticks(1);
        }),
        nothing
    );
    assert_eq!(
        let_go(|game| {
            let now = game.now();
            game.drawing().ask(now, None);
            game.ticks(1);
        }),
        nothing
    );
    assert_eq!(
        let_go(|game| {
            let (player, world) = (game.player, game.app.world_mut());
            world
                .entity_mut(player)
                .insert(crate::gauges::Dead::default());
            game.ticks(1);
        }),
        nothing
    );
    assert_eq!(let_go(|_| {}), ((9, 1), 1));
}

/// What its client takes in hand next is said ahead of the ticks, so read before it is seen to let go.
#[test]
fn a_slot_chosen_once_it_was_let_go_of_loses_nothing() {
    let mut game = Game::new(&[], &dart(""));
    game.begin(BOW);
    game.ticks(14);
    let now = game.now();
    game.drawing().let_go(now);
    game.holds(1);
    game.ticks(1);
    assert_eq!((game.has(), game.flying()), ((9, 1), 1));
}

/// A mode of its own ends what is drawn, and what it gave with it.
#[test]
fn what_is_cut_short_gives_nothing_more() {
    let mut game = Game::new(&[], &dart(""));
    let draws = |game: &Game| game.app.world().get::<Draws>(game.player).unwrap().0;
    game.begin(BOW);
    assert_eq!(draws(&game), Some(0));
    game.drawing().cut_short();
    game.ticks(1);
    assert_eq!(draws(&game), None);
}

/// A shield whose last use went as it was held up is one no more, whichever its end.
#[test]
fn one_that_wears_out_as_it_is_drawn_is_let_go_for_nothing() {
    let mut game = Game::new(&[], &dart(""));
    game.begin(BOW);
    game.ticks(5);
    let most = {
        let items = game.app.world().resource::<Items>();
        let bow = items.id_of(BOW).unwrap();
        items.get(bow).unwrap().uses().unwrap()
    };
    let mut worn = stack(1, 0, BOW, 1);
    worn.wear = most;
    let held = Inventory::from_stored(vec![worn, stack(1, 1, STICK, 10)]);
    game.app.world_mut().entity_mut(game.player).insert(held);
    game.ticks(1);
    let action = *game.app.world().get::<PlayerAction>(game.player).unwrap();
    assert_eq!(action.act, Act::Nothing);
    game.ticks(10);
    game.let_go();
    assert_eq!((game.has(), game.flying()), ((10, most), 0));
}

/// Thrown itself where nothing more may lie, it is neither thrown nor worn.
#[test]
fn one_that_has_no_place_to_lie_is_not_worn_for_nothing() {
    let mut game = Game::new(&[], &dart("on_block: stays"));
    {
        let mut items = game.app.world_mut().resource_mut::<Items>();
        let bow = items.id_of(BOW).unwrap();
        let types = items.iter().map(|(id, item)| {
            let mut item = item.clone();
            if id == bow {
                item.projectile = Some(0);
                item.throws = Some(Throws {
                    takes: Vec::new(),
                    speed: 60_000,
                });
            }
            item
        });
        let flights = items.flights().clone();
        let types = types.collect();
        let changed = ItemRegistry::new(types, &shipped().registry).unwrap();
        items.0 = changed.with_flights(flights).unwrap();
    }
    game.app.world_mut().resource_mut::<LyingLimits>().per_chunk = 0;
    game.shoot(15);
    assert_eq!((game.has(), game.flying()), ((10, 0), 0));
    assert_eq!(game.ops(), []);
    game.app.world_mut().resource_mut::<LyingLimits>().per_chunk = 8;
    game.shoot(15);
    assert_eq!(game.flying(), 1);
}

/// Its client says it lets go twice, or without having begun.
#[test]
fn what_was_let_go_of_is_not_let_go_of_again() {
    let mut game = Game::new(&[], &dart(""));
    game.let_go();
    assert_eq!((game.has(), game.flying()), ((10, 0), 0));
    game.shoot(15);
    game.let_go();
    game.let_go();
    assert_eq!((game.has(), game.flying()), ((9, 1), 1));
}

#[test]
fn nothing_begins_without_anything_to_throw() {
    let mut game = Game::new(&[], &dart(""));
    let bow = Inventory::from_stored(vec![stack(1, 0, BOW, 1)]);
    game.app.world_mut().entity_mut(game.player).insert(bow);
    game.begin(BOW);
    let action = *game.app.world().get::<PlayerAction>(game.player).unwrap();
    assert_eq!(action.act, Act::Nothing);
    game.ticks(15);
    game.let_go();
    assert_eq!(game.flying(), 0);
}

#[test]
fn one_thrown_itself_sticks_where_it_ends_and_is_one_stack_all_along() {
    let mut game = Game::new(&[], &dart("on_block: stays"));
    game.wall(8);
    game.holds(1);
    game.begin(STICK);
    assert_eq!((game.has().0, game.flying()), (9, 1));
    // While it flies, nobody finds it.
    assert_eq!(game.lying(), []);
    let [ItemOp::Split { into, .. }] = game.ops()[..] else {
        panic!("{:?}", game.ops());
    };
    game.ticks(6);
    assert_eq!(game.flying(), 0);
    let [(1, at, true)] = game.lying()[..] else {
        panic!("{:?}", game.lying());
    };
    assert_eq!((at.x, at.z), (0, -7));
    let lying = game.app.world().main_state::<Lying>().unwrap();
    let id = lying.within(at, at)[0];
    assert_eq!(lying.get(id).unwrap().item, into);
}

#[test]
fn one_that_ends_in_another_chunk_is_that_ones() {
    let mut game = Game::new(&[], &dart("on_block: falls"));
    game.wall(40);
    game.holds(1);
    game.begin(STICK);
    game.ticks(25);
    let [(1, at, false)] = game.lying()[..] else {
        panic!("{:?}", game.lying());
    };
    assert_eq!(at.z, -39);
    let ops = game.ops();
    assert!(
        matches!(ops[..], [ItemOp::Split { .. }, ItemOp::Move { .. }]),
        "{ops:?}"
    );
}

/// The chunk it was thrown from left the memory with it: the world database has it there, and nothing makes another.
#[test]
fn one_whose_chunk_goes_lies_there_for_the_next_who_comes() {
    let mut game = Game::new(&[], &dart("on_block: falls"));
    game.wall(40);
    game.holds(1);
    game.begin(STICK);
    let from = feet(0, 0, 0).block().chunk();
    let mut lying = game.app.world_mut().main_state_mut::<Lying>().unwrap();
    lying.unload(from);
    assert!(!lying.ready(from), "it is to be read again");
    game.ticks(25);
    assert_eq!((game.flying(), game.lying()), (0, Vec::new()));
    assert!(matches!(game.ops()[..], [ItemOp::Split { .. }]));
}

#[test]
fn it_goes_through_as_many_as_it_may_each_struck_once() {
    let places = [(0, -4), (0, -6), (0, -8)];
    let mut game = Game::new(&places, &dart("on_body: goes_through(2)"));
    game.shoot(15);
    game.ticks(8);
    assert_eq!((game.flying(), game.took()), (0, vec![6, 6, 6]));
    let mut game = Game::new(&places, &dart("on_body: goes_through(1)"));
    game.shoot(15);
    game.ticks(8);
    assert_eq!((game.flying(), game.took()), (0, vec![6, 6, 0]));
}

#[test]
fn players_are_struck_where_they_may_harm_one_another_and_never_from_a_safe_place() {
    let struck = |harm: bool, safe: Option<i32>| {
        let mut game = Game::new(&[], &dart(""));
        game.app.insert_main(PlayersHarmPlayers(harm));
        if let Some(z) = safe {
            let mut areas = crate::protected::Areas::default();
            let harmless = AreaRules {
                usable: true,
                harmless: true,
            };
            let (low, high) = (BlockPos::new(-2, -2, z - 1), BlockPos::new(2, 4, z + 1));
            let area = Area::new(low, high, &[], harmless);
            assert!(areas.protect(10, "mossholm", "safe", area));
            game.app.insert_main(areas);
        }
        let link = game.link;
        let other = archer(game.app.world_mut(), link, (2, (0, -6), 1 << 15));
        let before = game.life(other);
        game.shoot(15);
        game.ticks(5);
        assert_eq!(game.life(game.player), before, "never who threw it");
        before - game.life(other)
    };
    assert_eq!(struck(true, None), 6);
    assert_eq!(struck(false, None), 0);
    assert_eq!(struck(true, Some(-6)), 0);
    // Nobody strikes from where they may not be struck.
    assert_eq!(struck(true, Some(0)), 0);
}

/// The others take nothing from the player, go to both sides and leave nothing where they end; as many as may fly.
#[test]
fn an_improved_launcher_sends_more_out_of_nothing() {
    let files = [(
        "many.ron",
        r#"(on: ["mossholm_survival:stone_sword"], changes: [throws_more(first: 2, apart: 45)])"#,
    )];
    for (most, fly) in [(16, 3), (2, 2)] {
        let mut game = Game::new(&[FAR], &dart(""));
        game.app.insert_resource(FlightLimits::of(most, 16));
        improving(game.app.world_mut(), &files);
        let asked = ("mossholm_survival:many", None);
        improve(game.app.world_mut(), game.player, 0, asked).unwrap();
        game.shoot(15);
        assert_eq!((game.has(), game.flying()), ((9, 1), fly));
        game.ticks(70);
        assert_eq!((game.flying(), game.took()), (0, vec![6]), "straight ahead");
        assert_eq!(game.lying(), []);
    }
}

/// Who sees it is told that it is improved, in the air and where it lies.
#[test]
fn one_that_is_improved_is_told_so_while_it_flies_and_lies() {
    let file = format!(r#"(on: ["{STICK}"], changes: [strike(first: 1, each: 1)])"#);
    for improves in [false, true] {
        let mut game = Game::new(&[], &dart("on_block: falls"));
        improving(game.app.world_mut(), &[("sharp.ron", &file)]);
        if improves {
            let asked = ("mossholm_survival:sharp", None);
            improve(game.app.world_mut(), game.player, 1, asked).unwrap();
        }
        game.wall(8);
        game.holds(1);
        game.begin(STICK);
        let flights = game.app.world().main_state::<Flights>().unwrap();
        let (&id, flies) = flights.flying.iter().next().unwrap();
        assert_eq!(flies.seen(id, flies.body).improved, improves);
        game.ticks(6);
        let lying = game.app.world().main_state::<Lying>().unwrap();
        let found = lying.within(BlockPos::new(-9, -9, -9), BlockPos::new(9, 9, 9));
        let lies = lying.get(found[0]).unwrap();
        assert_eq!((found.len(), lies.improved), (1, improves));
    }
}

#[test]
fn those_beside_go_to_one_side_and_the_other() {
    let ahead = MoveInput {
        yaw: 100,
        pitch: 9,
        ..MoveInput::default()
    };
    let quarter = 1 << 14;
    let yaws = |beside| shoot::beside_of(ahead, beside, 90_000);
    assert_eq!(yaws(1).yaw, 100 + quarter);
    assert_eq!(yaws(2).yaw, 100_u16.wrapping_sub(quarter));
    assert_eq!(yaws(3).yaw, 100 + 2 * quarter);
    assert_eq!(yaws(1).pitch, 9);
    assert_eq!(shoot::beside_of(ahead, 5, 0), ahead);
}

#[test]
fn no_more_of_a_player_fly_than_the_server_lets() {
    let mut game = Game::new(&[], &dart(""));
    game.app.insert_resource(FlightLimits::of(1, 16));
    game.shoot(15);
    assert_eq!((game.has(), game.flying()), ((9, 1), 1));
    game.shoot(15);
    assert_eq!(game.has(), (9, 1), "nothing is taken");
    // Two seconds, then it ends by itself.
    game.ticks(60);
    assert_eq!(game.flying(), 0);
}

#[test]
fn one_in_reach_of_the_end_is_harmed_the_less_the_further() {
    let around = r#"at_block: (around: Some((within: 4.0,
        strikes: Some((harm: "mossholm_survival:blow", amount: 10)))))"#;
    let mut game = Game::new(&[(2, -7), (0, 20)], &format!("({around})"));
    game.wall(9);
    game.shoot(15);
    game.ticks(8);
    let took = game.took();
    assert!((1..10).contains(&took[0]), "{took:?}");
    assert_eq!(took[1], 0);
}

/// Who is asked, as the mods' scripts are: what it keeps from being done, and all that it was asked.
#[derive(Clone, Default)]
struct Judges {
    /// Nothing is drawn.
    draws: bool,
    /// Nothing leaves.
    lets_go: bool,
    /// Whom what flies goes through, and whether nobody could be asked about the others.
    spares: Option<MeetsBody>,
    unasked: bool,
    heard: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Judges {
    fn hears(&self, what: String) {
        self.heard.lock().unwrap().push(what);
    }

    fn heard(&self) -> Vec<String> {
        std::mem::take(&mut *self.heard.lock().unwrap())
    }

    fn judge(&self, game: &mut Game) {
        (game.app)
            .insert_resource(DrawJudge(Some(Box::new(self.clone()))))
            .insert_resource(FlightJudge(Some(Box::new(self.clone()))))
            .insert_resource(CreatureJudge(Some(Box::new(self.clone()))));
    }
}

impl LetsDraw for Judges {
    fn lets_draw(&mut self, _: &mut VoxelWorld, handling: &Handling<'_>) -> bool {
        // What it is asked about is still there.
        let sticks = (handling.who.inventory.iter()).filter(|(_, held)| held.name == STICK);
        let sticks: u16 = sticks.map(|(_, held)| held.quantity.get()).sum();
        let Handles::LetsGo {
            power,
            throws,
            from,
        } = handling.does
        else {
            self.hears(format!("draws {}", handling.item));
            return !self.draws;
        };
        self.hears(format!("lets go {power} {throws:?} {from:?} of {sticks}"));
        !self.lets_go
    }
}

impl LetsStrike for Judges {
    fn decides_strikes(&self) -> bool {
        true
    }

    fn lets_strike(
        &mut self,
        _: &mut VoxelWorld,
        _: &mut Creatures,
        meeting: &Meeting<'_>,
    ) -> Answer {
        let read: Vec<u32> = (meeting.players.iter())
            .map(|one| one.player.get())
            .collect();
        self.hears(format!("strikes {read:?}"));
        if self.spares == Some(meeting.body) {
            return Answer::Refuses;
        }
        if self.unasked {
            return Answer::NotAsked;
        }
        Answer::Lets
    }
}

impl LetsTouch for Judges {
    fn lets_touch(&mut self, _: &mut VoxelWorld, _: &mut Creatures, to: &Touching<'_>) -> bool {
        let read = to.players.map(<[_]>::len);
        self.hears(format!("harms {read:?}"));
        true
    }
}

/// Refused as it begins, nobody sees it drawn. Refused as it is let go of, nothing is taken, worn nor thrown, and it is
/// over: it is asked again once it is drawn again.
#[test]
fn a_script_keeps_an_item_from_being_drawn_and_from_being_let_go_of() {
    let mut game = Game::new(&[], &dart(""));
    let judges = Judges {
        draws: true,
        ..Judges::default()
    };
    judges.judge(&mut game);
    game.begin(BOW);
    let action = *game.app.world().get::<PlayerAction>(game.player).unwrap();
    assert_eq!(action.act, Act::Nothing);
    game.let_go();
    assert_eq!(judges.heard(), [format!("draws {BOW}")]);

    let judges = Judges {
        lets_go: true,
        ..Judges::default()
    };
    judges.judge(&mut game);
    game.ticks(10);
    game.shoot(15);
    game.ticks(2);
    assert_eq!((game.has(), game.flying()), ((10, 0), 0));
    assert!(game.ops().is_empty(), "{:?}", game.ops());
    let asked = format!("lets go 100 {:?} Some(1) of 10", Some(STICK));
    assert_eq!(judges.heard(), [format!("draws {BOW}"), asked]);
}

/// However often a client asks, its scripts are asked no oftener than a player may begin.
#[test]
fn one_that_was_refused_waits_before_it_is_asked_about_again() {
    let mut game = Game::new(&[], &dart(""));
    let judges = Judges {
        draws: true,
        ..Judges::default()
    };
    judges.judge(&mut game);
    for _ in 0..30 {
        game.begin(BOW);
    }
    assert_eq!(judges.heard().len(), 5);
}

/// One thrown at once is asked about as it leaves alone; one that could not be thrown, never.
#[test]
fn a_script_is_asked_of_what_is_thrown_and_not_of_what_cannot_be() {
    let mut game = Game::new(&[], &dart(""));
    let judges = Judges::default();
    judges.judge(&mut game);
    game.holds(1);
    game.begin(STICK);
    assert_eq!((game.has().0, game.flying()), (9, 1));
    let asked = format!("lets go 100 {:?} Some(1) of 10", Some(STICK));
    assert_eq!(judges.heard(), [asked]);
    game.app.insert_resource(FlightLimits::of(1, 16));
    game.ticks(6);
    game.begin(STICK);
    assert_eq!((game.has().0, game.flying()), (9, 1), "as many as may");
    assert_eq!(judges.heard(), Vec::<String>::new());
}

/// Whom a script spares is not there for it: nothing is taken from them, and they are not one of those it may go through.
/// It is asked once of each.
#[test]
fn what_flies_goes_through_whom_a_script_spares_and_on() {
    let mut game = Game::new(&[(0, -4), (0, -6)], &dart(""));
    let judges = Judges {
        spares: Some(MeetsBody::Creature(game.creatures[0])),
        ..Judges::default()
    };
    judges.judge(&mut game);
    game.shoot(15);
    judges.heard();
    game.ticks(5);
    assert_eq!((game.flying(), game.took()), (0, vec![0, 6]));
    // No player of this game is known to be in it: nobody is read, rather than who was there long ago.
    assert_eq!(
        judges.heard(),
        ["strikes []", "strikes []", "harms Some(0)"]
    );
}

/// Nothing is left in the tick to ask with: it strikes nobody it could not ask about, and goes on.
#[test]
fn what_could_not_be_asked_about_is_not_struck() {
    let mut game = Game::new(&[FAR], &dart(""));
    let judges = Judges {
        unasked: true,
        ..Judges::default()
    };
    judges.judge(&mut game);
    game.shoot(15);
    // Past it, and not on the ground yet.
    game.ticks(4);
    assert_eq!((game.flying(), game.took()), (1, vec![0]));
}

/// Of a player that strikes another, both are read, as they are then.
#[test]
fn who_throws_and_who_is_struck_are_read_by_who_is_asked() {
    let mut game = Game::new(&[], &dart(""));
    game.app.insert_main(PlayersHarmPlayers(true));
    let link = game.link;
    let other = archer(game.app.world_mut(), link, (2, (0, -6), 1 << 15));
    let mut sessions = Sessions::default();
    sessions.online.insert(PlayerId::FIRST, game.player);
    sessions.online.insert(PlayerId::new(2).unwrap(), other);
    game.app.insert_resource(sessions);
    let judges = Judges {
        spares: Some(MeetsBody::Player(PlayerId::new(2).unwrap())),
        ..Judges::default()
    };
    judges.judge(&mut game);
    let before = game.life(other);
    game.shoot(15);
    judges.heard();
    game.ticks(5);
    assert_eq!((game.life(other), game.flying()), (before, 1));
    assert_eq!(judges.heard(), ["strikes [1, 2]"]);
}

/// What ends where it may be picked up again is told with its number among what lies.
#[test]
fn what_it_met_is_told_with_the_stack_that_lies_there() {
    #[derive(Resource, Default)]
    struct Told(Vec<(bool, Option<LyingId>)>);
    for (rules, lies) in [("on_block: falls", true), ("on_block: gone", false)] {
        let mut game = Game::new(&[], &dart(rules));
        game.app.init_resource::<Told>().add_observer(
            |met: On<'_, '_, FlightMetSomething>, mut told: ResMut<'_, Told>| {
                told.0.push((met.ends, met.lies));
            },
        );
        game.wall(8);
        game.holds(1);
        game.begin(STICK);
        game.ticks(6);
        let told = std::mem::take(&mut game.app.world_mut().resource_mut::<Told>().0);
        let [(true, id)] = told[..] else {
            panic!("{told:?}");
        };
        let lying = game.app.world().main_state::<Lying>().unwrap();
        let found = id.and_then(|id| lying.get(id));
        assert_eq!((id.is_some(), found.is_some()), (lies, lies), "{rules}");
    }
}

/// The creature `by` throws `shots` at the eyes of the player of `game`, in a world where creatures take `players` percent from them.
fn hurls(game: &mut Game, by: CreatureId, shots: u8, players: u16) {
    let mut creatures = game.app.world_mut().main_state_mut::<Creatures>().unwrap();
    let feet = creatures.feet(by).unwrap();
    let eyes = SubBlockPos {
        y: feet.y + SUB_BLOCK_UNITS,
        ..feet
    };
    creatures.shots.push(crate::creatures::Shot {
        by,
        throws: crate::creatures::Throws {
            projectile: "a:dart".into(),
            speed: 30_000,
            spread: 0,
            shots,
            apart: 30_000,
        },
        way: (
            eyes,
            SubBlockPos::new(SUB_BLOCK_UNITS / 2, SUB_BLOCK_UNITS, SUB_BLOCK_UNITS / 2),
        ),
        strength: 100,
    });
    creatures.strikes_players = players;
}

/// By the danger of the world, whether players harm one another or not, and nothing of it in a safe place.
#[test]
fn what_a_creature_throws_strikes_players() {
    let took = |players: u16, safe: bool| {
        let mut game = Game::new(&[(0, -8)], &dart(""));
        if safe {
            let mut areas = crate::protected::Areas::default();
            let harmless = AreaRules {
                usable: true,
                harmless: true,
            };
            let area = Area::new(
                BlockPos::new(-2, -2, -1),
                BlockPos::new(2, 4, 1),
                &[],
                harmless,
            );
            assert!(areas.protect(10, "mossholm", "safe", area));
            game.app.insert_main(areas);
        }
        let before = game.life(game.player);
        let by = game.creatures[0];
        hurls(&mut game, by, 1, players);
        game.ticks(20);
        assert_eq!(
            (game.flying(), game.took()),
            (0, vec![0]),
            "never who threw it"
        );
        assert_eq!(game.lying(), []);
        before - game.life(game.player)
    };
    assert_eq!(took(100, false), 6);
    assert_eq!(took(50, false), 3);
    assert_eq!(took(0, false), 0);
    assert_eq!(took(100, true), 0);
}

/// The world that becomes calm while it flies spares them from it too.
#[test]
fn what_flies_as_the_world_becomes_calm_takes_nothing() {
    let mut game = Game::new(&[(0, -12)], &dart(""));
    let before = game.life(game.player);
    let by = game.creatures[0];
    hurls(&mut game, by, 1, 100);
    game.ticks(2);
    assert_eq!(game.flying(), 1);
    (game.app.world_mut().main_state_mut::<Creatures>().unwrap()).strikes_players = 0;
    game.ticks(20);
    assert_eq!(game.life(game.player), before);
}

/// Who threw it is no more: it strikes all the same, and nobody is told of.
#[test]
fn what_one_threw_outlives_it() {
    let thrown_at = |places: &[(i32, i32)]| {
        let mut game = Game::new(places, &dart(""));
        let before = game.life(game.player);
        let by = game.creatures.remove(0);
        hurls(&mut game, by, 1, 100);
        game.ticks(1);
        let mut creatures = game.app.world_mut().main_state_mut::<Creatures>().unwrap();
        let at = creatures.feet(by).unwrap().block();
        assert_eq!(creatures.remove_around(at, 1, None), 1);
        game.ticks(20);
        (before - game.life(game.player), game.took())
    };
    assert_eq!(thrown_at(&[(0, -12)]), (6, vec![]));
    assert_eq!(thrown_at(&[(0, -12), (0, -6)]), (0, vec![6]));
}

/// One of its kind that stands in the way is struck in place of the player, and knows by whom.
#[test]
fn what_a_creature_throws_strikes_another_on_its_way() {
    let mut game = Game::new(&[(0, -12), (0, -6)], &dart(""));
    let before = game.life(game.player);
    let by = game.creatures[0];
    hurls(&mut game, by, 1, 100);
    game.ticks(20);
    assert_eq!(game.took(), [0, 6]);
    assert_eq!(game.life(game.player), before);
}

/// As many as it says, to both sides; all the creatures together have half of what may fly.
#[test]
fn creatures_leave_room_for_what_players_throw() {
    let mut game = Game::new(&[(0, -8)], &dart(""));
    game.app.insert_resource(FlightLimits::of(16, 16));
    for shots in [3, 8] {
        let by = game.creatures[0];
        hurls(&mut game, by, shots, 100);
    }
    game.ticks(1);
    assert_eq!(game.flying(), 8);
    game.shoot(15);
    assert!(game.has().0 < 10, "the player has thrown");
}

/// [`Game`] with its player in a second realm, where the field is the same and so is the creature.
fn in_another_realm(rules: &str) -> (Game, Entity) {
    let mut game = Game::new(&[FAR], rules);
    let mut alike = Game::new(&[FAR], rules);
    let number = RealmId::new(3).unwrap();
    let land = (
        alike.app.take_main::<RealmBlocks>(),
        alike.app.take_main::<Creatures>(),
    );
    let world = game.app.world_mut();
    let realm = open_realm(world, number);
    world.entity_mut(realm).insert(land);
    world.entity_mut(game.player).insert(InRealm(number));
    (game, realm)
}

/// The creature of the main realm is where the arrow goes, and a player of it stands on the way: neither is there.
#[test]
fn what_flies_meets_those_of_its_realm_alone() {
    let (mut game, realm) = in_another_realm(&dart(""));
    let link = game.link;
    let world = game.app.world_mut();
    let on_the_way = archer(world, link, (2, (0, -3), 0));
    // In both, who is there may be harmed.
    world.insert_main(PlayersHarmPlayers(true));
    world.entity_mut(realm).insert(PlayersHarmPlayers(true));
    let life = game.life(on_the_way);
    game.shoot(15);
    assert_eq!(game.flying(), 0);
    let flying = |game: &Game| game.app.world().get::<Flights>(realm).unwrap().len();
    assert_eq!(flying(&game), 1);
    game.ticks(4);
    assert_eq!(flying(&game), 0);
    assert_eq!((game.life(on_the_way), game.took()), (life, vec![0]));
    let world = game.app.world();
    let there = world.get::<Creatures>(realm).unwrap();
    let left = gauge((there, world.resource::<Kinds>()), game.creatures[0], LIFE);
    assert_eq!(left, Some(94_000));
}

/// One may fly in all: while it does in a realm, none is thrown in the other.
#[test]
fn the_realms_share_how_many_fly() {
    let (mut game, realm) = in_another_realm(&dart(""));
    game.app.insert_resource(FlightLimits {
        moved_per_tick: 1,
        ..FlightLimits::default()
    });
    let link = game.link;
    let other = archer(game.app.world_mut(), link, (2, (4, 0), 0));
    let first = std::mem::replace(&mut game.player, other);
    let now = game.now();
    let drawn = game.app.world().resource::<Items>().id_of(BOW);
    for player in [first, other] {
        let mut drawing = game.app.world_mut().get_mut::<Drawing>(player).unwrap();
        drawing.ask(now, drawn);
    }
    game.ticks(15);
    let now = game.now();
    for player in [first, other] {
        let mut drawing = game.app.world_mut().get_mut::<Drawing>(player).unwrap();
        drawing.let_go(now);
    }
    game.ticks(1);
    let there = game.app.world().get::<Flights>(realm).unwrap().len();
    assert_eq!(game.flying() + there, 1);
}
