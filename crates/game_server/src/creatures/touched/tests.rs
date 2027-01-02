//! What players use on creatures, in a headless app: what comes of it, what it costs, and what a client may not do.

use crate::creatures::TickShare;
use crate::realm::{MainState as _, RealmBlocks};
use game_sim::VoxelWorld;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use game_persistence::{IdentityProvider, PlayerSession, StoredGrants, StoredStack, StoredTrust};
use game_voxel::BlockPos;
use lightyear::prelude::Lifetime;

use super::super::LetsTouch;
use super::super::senses::Met;
use super::super::tests::{self, MORNING, Shipped, feet, field, shipped};
use super::*;
use crate::inventory::{Inventory, InventoryLimits, ItemIds};
use crate::protected::{Area, AreaRules};
use crate::world::ChunkSaves;

const HAY: &str = "mossholm_survival:hay";

fn player() -> PlayerId {
    PlayerId::new(1).unwrap()
}

/// A sheep on a field, and a player two blocks from it who holds ten of an item.
pub(in crate::creatures) struct Game {
    pub app: App,
    pub shipped: Shipped,
    pub player: Entity,
    pub link: Entity,
    pub sheep: CreatureId,
}

impl Game {
    fn new(holds: Option<&str>) -> Self {
        let stacks: Vec<_> = holds.map(|name| (name, 10)).into_iter().collect();
        Self::of(shipped(), "sheep", &stacks)
    }

    /// One of `kind` in place of the sheep, and a player who holds `stacks`, the first in hand.
    pub fn of(shipped: Shipped, kind: &str, stacks: &[(&str, u16)]) -> Self {
        let world = field();
        let mut creatures = Creatures::default();
        let sheep = shipped.put(&mut creatures, &world, kind, 0, 0);
        let server = ServerRights::builtin();
        let rights = server.rights_with(IdentityProvider::DevClient, &StoredGrants::default(), 0);
        let mut app = App::new();
        app.insert_resource(Items(shipped.items.clone()))
            .insert_resource(Blocks(shipped.blocks.clone()))
            .insert_resource(shipped.bodies.clone())
            .insert_resource(shipped.kinds.clone())
            .insert_main(RealmBlocks(world))
            .insert_main(creatures)
            .insert_resource(server)
            .init_resource::<ItemIds>()
            .init_resource::<InventoryLimits>()
            .init_resource::<ChunkSaves>()
            .insert_resource(Tick(0))
            .add_systems(Update, answer_touches);
        let link = app
            .world_mut()
            .spawn((rights, KnownCreatures::of([sheep])))
            .id();
        let stacks = (0..).zip(stacks).map(|(slot, &(name, count))| StoredStack {
            item: ItemId::new(u64::from(slot) + 1).unwrap(),
            name: name.to_owned(),
            quantity: NonZeroU16::new(count).unwrap(),
            slot,
            wear: 0,
            data: None,
            inside: Vec::new(),
        });
        let player = app
            .world_mut()
            .spawn((
                SessionPlayer {
                    player: player(),
                    session: PlayerSession::FIRST,
                },
                ControlledBy {
                    owner: link,
                    lifetime: Lifetime::SessionBased,
                },
                SimPos(feet(2, 0, 0)),
                Inventory::from_stored(stacks.collect()),
                PlayerAction::default(),
                TouchesCreature::default(),
            ))
            .id();
        Self {
            app,
            shipped,
            player,
            link,
            sheep,
        }
    }

    pub fn item(&self, name: &str) -> Option<ItemTypeId> {
        Some(self.shipped.items.id_of(name).unwrap())
    }

    /// Uses `item` on `creature`, then lets the time between two uses go by.
    pub fn press(&mut self, item: Option<ItemTypeId>, creature: CreatureId) {
        self.ask(item, creature);
        self.frames(BETWEEN_TOUCHES + 1);
    }

    fn ask(&mut self, item: Option<ItemTypeId>, creature: CreatureId) {
        let now = *self.app.world().resource::<Tick>();
        let world = self.app.world_mut();
        let mut asks = world.get_mut::<TouchesCreature>(self.player).unwrap();
        asks.ask(now, item, creature);
    }

    fn frames(&mut self, frames: u32) {
        for _ in 0..frames {
            self.app.world_mut().resource_mut::<Tick>().0 += 1;
            self.app.world_mut().run_schedule(Update);
        }
    }

    /// The creatures live a tick.
    pub fn lives(&mut self) {
        let Self { app, shipped, .. } = self;
        let mut creatures = app.take_main::<Creatures>();
        let land = shipped.land(app.main_state::<RealmBlocks>().unwrap());
        creatures.tick(&shipped.kinds, land, MORNING, &mut TickShare::of(100));
        app.insert_main(creatures);
    }

    pub fn creatures(&self) -> &Creatures {
        self.app.main_state().unwrap()
    }

    fn trusts(&self) -> &[StoredTrust] {
        self.creatures().all[&self.sheep].mind.trusts()
    }

    fn gauge(&self, name: &str) -> i32 {
        let creatures = self.creatures();
        let creature = &creatures.all[&self.sheep];
        let rules = &self.shipped.kinds.get(creature.kind).unwrap().rules;
        let gauges = &rules.measures;
        let number = gauges.iter().position(|(gauge, _)| gauge.ends_with(name));
        creature.mind.gauge(rules, number.unwrap(), creatures.now)
    }

    /// The deed it is at.
    fn deed(&self) -> &str {
        let creature = &self.creatures().all[&self.sheep];
        let rules = &self.shipped.kinds.get(creature.kind).unwrap().rules;
        creature
            .mind
            .at_it()
            .map_or("", |(deed, _)| &*rules.does[deed].name)
    }

    fn left(&self) -> u16 {
        let inventory = self.app.world().get::<Inventory>(self.player).unwrap();
        inventory.get(0).map_or(0, |held| held.quantity.get())
    }

    pub fn refused(&self) -> u32 {
        let world = self.app.world();
        world.get::<TouchesCreature>(self.player).unwrap().refused
    }
}

#[test]
fn one_that_is_fed_eats_trusts_who_fed_it_and_is_saved_so() {
    let mut game = Game::new(Some(HAY));
    assert_eq!((game.gauge(":hunger"), game.left()), (60_000, 10));
    game.press(game.item(HAY), game.sheep);
    assert_eq!((game.gauge(":hunger"), game.left()), (90_000, 9));
    let [trust] = game.trusts() else {
        panic!("{:?}", game.trusts());
    };
    assert_eq!((trust.player, trust.value), (player(), 5000));
    let action = game.app.world().get::<PlayerAction>(game.player).unwrap();
    assert_eq!((action.used, game.refused()), (1, 0));

    // Its row says so in the same frame.
    let kinds = game.shipped.kinds.clone();
    let mut creatures = game.app.world_mut().main_state_mut::<Creatures>().unwrap();
    let now = creatures.now;
    let chunk = creatures.all[&game.sheep].chunk;
    let write = creatures.write(game.sheep, chunk, &kinds).unwrap();
    let (_, record) = write.now.unwrap();
    assert_eq!(now, 0, "no tick went by");
    assert_eq!(record.trusts.len(), 1);
}

/// It turns to the hand and eats, once a player it can feel is there.
#[test]
fn it_does_what_the_rule_asks_for() {
    let mut game = Game::new(Some(HAY));
    let hay = game.item(HAY).unwrap();
    let at = game.app.world().get::<SimPos>(game.player).unwrap().0;
    let kinds = game.shipped.kinds.clone();
    let mut creatures = game.app.world_mut().main_state_mut::<Creatures>().unwrap();
    let holds = Some(hay);
    creatures.meet(
        vec![Met {
            holds,
            ..tests::player(at)
        }],
        &kinds,
    );
    // It lives from the next ticks on.
    for _ in 0..10 {
        game.lives();
    }
    game.press(game.item(HAY), game.sheep);
    for _ in 0..2 {
        game.lives();
    }
    assert_eq!(game.deed(), "eat_from_hand");
    // Now it has enough: nothing is taken, and it turns away.
    game.press(game.item(HAY), game.sheep);
    for _ in 0..2 {
        game.lives();
    }
    assert_eq!((game.deed(), game.left()), ("turn_away", 9));
    assert_eq!(game.trusts().len(), 1);
    assert_eq!(
        game.refused(),
        0,
        "it does not want it: no fault of the client"
    );
}

/// An empty hand is for one it knows already.
#[test]
fn a_stranger_does_not_stroke_it() {
    let mut game = Game::new(None);
    game.press(None, game.sheep);
    assert_eq!((game.trusts().len(), game.refused()), (0, 0));
    let sheep = game.sheep;
    let mut creatures = game.app.world_mut().main_state_mut::<Creatures>().unwrap();
    let mind = &mut creatures.all.get_mut(&sheep).unwrap().mind;
    let trust = StoredTrust {
        player: player(),
        value: 10_000,
        seen: 0,
    };
    mind.remembers(vec![trust], None);
    game.press(None, game.sheep);
    assert_eq!(game.trusts()[0].value, 13_000);
    // Not again before its company is wanted.
    game.press(None, game.sheep);
    assert_eq!(game.trusts()[0].value, 13_000);
}

#[test]
fn two_presses_at_once_are_one() {
    let mut game = Game::new(Some(HAY));
    for _ in 0..3 {
        game.ask(game.item(HAY), game.sheep);
    }
    game.frames(1);
    game.ask(game.item(HAY), game.sheep);
    game.frames(1);
    assert_eq!((game.left(), game.trusts()[0].value), (9, 5000));
}

/// Each is refused and counted, and changes neither the creature nor the hand.
#[test]
fn what_a_client_may_not_do_is_refused() {
    type Change = fn(&mut Game);
    let changes: [(&str, Change); 10] = [
        ("dying", |game| {
            let (sheep, kinds) = (game.sheep, game.shipped.kinds.clone());
            let mut creatures = game.app.world_mut().main_state_mut::<Creatures>().unwrap();
            let life = ("mossholm_survival:life", -1_000_000);
            creatures.add_to_gauge(sheep, life, &kinds).unwrap();
        }),
        ("dead", |game| {
            let dead = Dead::default();
            game.app.world_mut().entity_mut(game.player).insert(dead);
        }),
        ("far", |game| {
            let mut entity = game.app.world_mut().entity_mut(game.player);
            entity.insert(SimPos(feet(9, 0, 0)));
        }),
        ("hidden", |game| {
            let stone = game.shipped.stone();
            let mut world = game
                .app
                .world_mut()
                .main_state_mut::<RealmBlocks>()
                .unwrap();
            for (y, z) in (0..3).flat_map(|y| (-1..=1).map(move |z| (y, z))) {
                world.set_block(BlockPos::new(1, y, z), stone);
            }
        }),
        ("never told of it", |game| {
            let mut entity = game.app.world_mut().entity_mut(game.link);
            entity.insert(KnownCreatures::default());
        }),
        ("gone", |game| {
            let sheep = game.sheep;
            let mut creatures = game.app.world_mut().main_state_mut::<Creatures>().unwrap();
            creatures.remove(sheep);
        }),
        ("another in hand", |game| {
            let mut entity = game.app.world_mut().entity_mut(game.player);
            entity.insert(SelectedSlot(3));
        }),
        ("in an area of others", |game| {
            let rules = AreaRules {
                usable: false,
                harmless: false,
            };
            let corners = (BlockPos::new(-1, -1, -1), BlockPos::new(1, 2, 1));
            let mut areas = Areas::default();
            assert!(areas.protect(1, "ns", "pen", Area::new(corners.0, corners.1, &[2], rules)));
            game.app.insert_main(areas);
        }),
        ("without the right to interact", |game| {
            let mut link = game.app.world_mut().entity_mut(game.link);
            link.remove::<Rights>();
        }),
        ("while nothing can be saved", |game| {
            let mut saves = game.app.world_mut().resource_mut::<ChunkSaves>();
            saves.halt("a test");
        }),
    ];
    for (what, change) in changes {
        let mut game = Game::new(Some(HAY));
        change(&mut game);
        game.press(game.item(HAY), game.sheep);
        assert_eq!((game.refused(), game.left()), (1, 10), "{what}");
        if what != "gone" {
            assert_eq!(game.trusts(), [], "{what}");
            assert_eq!(game.gauge(":hunger"), 60_000, "{what}");
        }
    }
    // It says its hand is empty, and it is not.
    let mut game = Game::new(Some(HAY));
    game.press(None, game.sheep);
    assert_eq!(game.refused(), 1);
}

/// What a script refuses is not done: nothing is spent, nothing of it is heard, and it counts as refused. It is
/// asked only of what would be told of.
#[test]
fn what_a_script_refuses_costs_nothing() {
    #[derive(Resource, Default)]
    struct Heard(u32);
    struct Refuses(Arc<AtomicU32>);
    impl LetsTouch for Refuses {
        fn lets_touch(&mut self, _: &mut VoxelWorld, _: &mut Creatures, to: &Touching<'_>) -> bool {
            assert!(to.harm.is_none(), "a use harms nothing");
            self.0.fetch_add(1, Ordering::Relaxed);
            false
        }
    }
    let asked = Arc::new(AtomicU32::new(0));
    let apple = "mossholm_survival:apple";
    for (holds, times) in [(HAY, 1), (apple, 0)] {
        asked.store(0, Ordering::Relaxed);
        let mut game = Game::new(Some(holds));
        let hear = |_: On<'_, '_, CreatureUsed>, mut heard: ResMut<'_, Heard>| heard.0 += 1;
        game.app.init_resource::<Heard>().add_observer(hear);
        let judge = Refuses(Arc::clone(&asked));
        game.app
            .insert_resource(CreatureJudge(Some(Box::new(judge))));
        game.press(game.item(holds), game.sheep);
        assert_eq!(asked.load(Ordering::Relaxed), times, "{holds}");
        assert_eq!((game.left(), game.refused()), (10, times), "{holds}");
        assert_eq!(game.trusts(), [], "{holds}");
        assert_eq!(game.app.world().resource::<Heard>().0, 0, "{holds}");
    }
}

/// What no rule names does nothing, and costs nothing.
#[test]
fn it_takes_nothing_that_its_file_does_not_say() {
    let apple = "mossholm_survival:apple";
    let mut game = Game::new(Some(apple));
    game.press(game.item(apple), game.sheep);
    assert_eq!(
        (game.left(), game.trusts().len(), game.refused()),
        (10, 0, 0)
    );
}

/// What a script hears of a press: what its kind's file takes and what a script asked for, never what a
/// client sends besides.
#[test]
fn a_use_that_nothing_asked_for_is_not_heard() {
    #[derive(Resource, Default)]
    struct Heard(u32);
    let apple = "mossholm_survival:apple";
    let mut game = Game::new(Some(apple));
    let hear = |_: On<'_, '_, CreatureUsed>, mut heard: ResMut<'_, Heard>| heard.0 += 1;
    game.app.init_resource::<Heard>().add_observer(hear);
    game.press(game.item(apple), game.sheep);
    assert_eq!(game.app.world().resource::<Heard>().0, 0);

    let uses = [(None, Some(apple.to_owned()))];
    game.shipped
        .kinds
        .set_uses(&uses, Some(&game.shipped.items));
    game.app.insert_resource(game.shipped.kinds.clone());
    game.press(game.item(apple), game.sheep);
    assert_eq!(game.app.world().resource::<Heard>().0, 1);
}
