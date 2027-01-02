//! Items used in a headless app: what is told, and what a client may not do.

use crate::realm::{MainState as _, RealmBlocks};
use game_content::blocks::{PackSource, load_packs};
use game_content::pack::parse_manifest;
use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
use game_content::worn::{WornSlotSource, load_worn_slots};
use game_persistence::{IdentityProvider, ItemOp, PlayerSession, StoredGrants, StoredStack};
use game_protocol::{FIRST_WORN_SLOT, ItemId, PlayerId};
use game_sim::VoxelWorld;
use game_voxel::{BlockPos, SubBlockPos};
use lightyear::prelude::Lifetime;

use super::*;
use crate::interrupted::Interrupts;
use crate::inventory::{InventoryLimits, ItemIds};
use crate::world::ChunkSaves;

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;

/// What was told: the item and the block.
#[derive(Resource, Default)]
struct Told(Vec<(String, Option<BlockPos>)>);

/// A player that pays for its blocks and holds one item in its first slot.
struct Game {
    app: App,
    player: Entity,
    held: ItemTypeId,
    other: ItemTypeId,
}

impl Game {
    fn new() -> Self {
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
        let pack = PackSource {
            dir: "content/m",
            manifest: MANIFEST,
            block_files: &[],
            item_files: &[
                (
                    "rod.ron",
                    "(durability: (max: 5, costs: (use: 3), at_end: broken))",
                ),
                ("stick.ron", "()"),
                ("horn.ron", r#"(cooldown: (lasts_s: 1, group: "m:horns"))"#),
                ("pipe.ron", r#"(cooldown: (lasts_s: 1, group: "m:horns"))"#),
                ("ring.ron", r#"(worn: (slot: "m:finger", by_use: true))"#),
                (
                    "pouch.ron",
                    r#"(holds: (slots: 2, per_slot: 9, screen: "m:inside"))"#,
                ),
            ],
            screen_files: &[(
                "inside.ron",
                r#"(slots: [(name: "in", count: 2, from: Held)])"#,
            )],
            ..engine
        };
        let mut loaded = load_packs(&[engine, pack]).unwrap();
        let slots = WornSlotSource {
            dir: "content/m",
            manifest: &parse_manifest(MANIFEST).unwrap(),
            files: &[("finger.ron", "()")],
        };
        let slots = load_worn_slots(&[slots]).unwrap();
        game_content::worn::settle(&mut loaded, &slots).unwrap();
        let worn = WornItems(loaded.rules.held.clone().into());
        let holders = game_content::pack_rules::load_holders(
            &loaded,
            &game_content::items::ItemTags::default(),
        );
        let holders = Holders(holders.unwrap().into());
        let screens = PackScreens {
            inventory: None,
            defs: loaded.screens,
        };
        let items = Items(loaded.items);
        let (held, other) = (
            items.id_of("m:rod").unwrap(),
            items.id_of("m:stick").unwrap(),
        );
        let server = ServerRights::builtin();
        let rights = server.rights_with(IdentityProvider::DevClient, &StoredGrants::default(), 0);
        let mut app = App::new();
        app.insert_resource(items)
            .insert_resource(worn)
            .insert_resource(holders)
            .insert_resource(screens)
            .insert_resource(server)
            .init_resource::<Bodies>()
            .init_resource::<Told>()
            .init_resource::<ItemIds>()
            .init_resource::<InventoryLimits>()
            .init_resource::<ChunkSaves>()
            .insert_resource(Tick(0))
            .add_systems(FixedPostUpdate, answer_uses)
            .add_systems(Update, take_owed)
            .add_observer(|used: On<'_, '_, ItemUsed>, mut told: ResMut<'_, Told>| {
                told.0.push((used.item.clone(), used.at));
            });
        let link = app.world_mut().spawn(rights).id();
        let player = app
            .world_mut()
            .spawn((
                SessionPlayer {
                    player: PlayerId::new(1).unwrap(),
                    session: PlayerSession::FIRST,
                },
                ControlledBy {
                    owner: link,
                    lifetime: Lifetime::SessionBased,
                },
                SimPos(SubBlockPos::new(0, 0, 0)),
                Inventory::from_stored(vec![StoredStack {
                    item: ItemId::new(1).unwrap(),
                    name: "m:rod".to_owned(),
                    quantity: std::num::NonZeroU16::MIN,
                    slot: 0,
                    wear: 0,
                    data: None,
                    inside: Vec::new(),
                }]),
                PlayerAction::default(),
                UsingItem::default(),
                Cooldowns::default(),
            ))
            .id();
        Self {
            app,
            player,
            held,
            other,
        }
    }

    /// Asks at the current tick, then simulates `ticks`.
    fn use_it(&mut self, item: ItemTypeId, at: Option<BlockPos>, ticks: u32) {
        let now = *self.app.world().resource::<Tick>();
        let mut using = self
            .app
            .world_mut()
            .get_mut::<UsingItem>(self.player)
            .unwrap();
        using.ask(now, item, at);
        self.ticks(ticks);
    }

    fn ticks(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.late(1);
            self.app.world_mut().run_schedule(Update);
        }
    }

    /// So many ticks simulated in one frame, which does not end.
    fn late(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.app.world_mut().resource_mut::<Tick>().0 += 1;
            self.app.world_mut().run_schedule(FixedPostUpdate);
        }
    }

    fn ask(&mut self) {
        let now = *self.app.world().resource::<Tick>();
        let world = self.app.world_mut();
        let mut using = world.get_mut::<UsingItem>(self.player).unwrap();
        using.ask(now, self.held, None);
    }

    fn told(&self) -> &[(String, Option<BlockPos>)] {
        &self.app.world().resource::<Told>().0
    }

    fn wear(&self) -> u16 {
        let inventory = self.app.world().get::<Inventory>(self.player).unwrap();
        inventory.get(0).unwrap().wear
    }

    fn refused(&self) -> u32 {
        let world = self.app.world();
        world.get::<UsingItem>(self.player).unwrap().refused
    }
}

#[test]
fn a_use_is_told_at_the_next_tick_and_the_others_see_the_hand_move() {
    let mut game = Game::new();
    let at = Some(BlockPos::new(1, 0, 1));
    game.use_it(game.held, at, 1);
    assert_eq!(game.told(), [("m:rod".to_owned(), at)]);
    let action = game.app.world().get::<PlayerAction>(game.player).unwrap();
    assert_eq!(action.used, 1);
}

/// A use that costs more than what is left is done, and is the last: then it is refused.
#[test]
fn a_use_costs_what_the_item_says_and_one_worn_out_is_refused() {
    let mut game = Game::new();
    game.use_it(game.held, None, BETWEEN_USES + 1);
    assert_eq!((game.told().len(), game.wear()), (1, 3));
    game.use_it(game.held, None, BETWEEN_USES + 1);
    assert_eq!((game.told().len(), game.wear()), (2, 5));
    assert_eq!(game.refused(), 0);
    game.use_it(game.held, None, BETWEEN_USES + 1);
    assert_eq!((game.told().len(), game.wear()), (2, 5));
    assert_eq!(game.refused(), 1);
}

/// The uses of one late frame are all paid at its end, and count for one another before.
#[test]
fn what_uses_cost_is_taken_at_the_end_of_the_frame() {
    let mut game = Game::new();
    for told in [1, 2, 2] {
        game.ask();
        game.late(BETWEEN_USES + 1);
        assert_eq!((game.told().len(), game.wear()), (told, 0));
    }
    assert_eq!(game.refused(), 1, "the third finds it worn out");
    game.app.world_mut().run_schedule(Update);
    assert_eq!(game.wear(), 5);
    game.app.world_mut().run_schedule(Update);
    assert_eq!(game.wear(), 5, "once");
}

/// What is in hand is `count` of `name`.
fn holds(game: &mut Game, name: &str, count: u16) -> ItemTypeId {
    let world = game.app.world_mut();
    let stored = StoredStack {
        item: ItemId::new(9).unwrap(),
        name: name.to_owned(),
        quantity: std::num::NonZeroU16::new(count).unwrap(),
        slot: 0,
        wear: 0,
        data: None,
        inside: Vec::new(),
    };
    *world.get_mut::<Inventory>(game.player).unwrap() = Inventory::from_stored(vec![stored]);
    world.resource::<Items>().id_of(name).unwrap()
}

/// The stack its player opened.
fn opened(game: &Game) -> Option<ItemId> {
    let session = game.app.world().get::<ScreenSession>(game.player).unwrap();
    session.holder().map(|(_, _, item)| item)
}

#[test]
fn one_that_holds_stacks_opens_its_screen_and_no_script_is_told() {
    let mut game = Game::new();
    let pouch = holds(&mut game, "m:pouch", 1);
    game.use_it(pouch, None, 1);
    assert_eq!(opened(&game), ItemId::new(9));
    assert_eq!((game.told().len(), game.refused()), (0, 0));

    // Several in one stack, as a type that came to hold stacks may lie: none is opened.
    let mut game = Game::new();
    let pouch = holds(&mut game, "m:pouch", 2);
    game.use_it(pouch, None, 1);
    assert_eq!((opened(&game), game.refused()), (None, 1));
}

/// Moved between its use and the end of the frame, it opens nothing.
#[test]
fn one_that_is_gone_before_the_frame_ends_opens_nothing() {
    let mut game = Game::new();
    let pouch = holds(&mut game, "m:pouch", 1);
    let now = *game.app.world().resource::<Tick>();
    let mut using = (game.app.world_mut())
        .get_mut::<UsingItem>(game.player)
        .unwrap();
    using.ask(now, pouch, None);
    game.late(1);
    holds(&mut game, "m:stick", 1);
    game.app.world_mut().run_schedule(Update);
    assert_eq!(opened(&game), None);
}

/// One who dies in a later tick of the same frame, or whose link goes, pays before the stack is elsewhere.
#[test]
fn who_dies_or_leaves_before_the_end_of_the_frame_pays() {
    for leaves in [false, true] {
        let mut game = Game::new();
        game.app.add_observer(take_owed_by_who_leaves);
        (game.app).add_systems(FixedPostUpdate, take_owed_by_dead.after(answer_uses));
        game.ask();
        game.late(1);
        assert_eq!((game.told().len(), game.wear()), (1, 0));
        let mut player = game.app.world_mut().entity_mut(game.player);
        if leaves {
            player.despawn();
        } else {
            player.insert(Dead::default());
            game.late(1);
            assert_eq!(game.wear(), 3);
            game.app.world_mut().run_schedule(Update);
            assert_eq!(game.wear(), 3, "once");
        }
        let saves = game.app.world().resource::<ChunkSaves>();
        let ops = saves.pending_item_ops();
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert!(matches!(&ops[0], ItemOp::Wear { by, .. } if by.get() == 3));
    }
}

/// Put in another realm or given another set of slots, it pays first, and what it asked there is not done here.
#[test]
fn who_is_interrupted_pays_and_uses_nothing_more() {
    use bevy::ecs::system::RunSystemOnce;

    let mut game = Game::new();
    game.ask();
    game.late(1);
    assert_eq!((game.told().len(), game.wear()), (1, 0));
    game.ask();
    let player = game.player;
    let interrupt = move |mut at: Interrupts<'_, '_>, mut items: ItemSystem<'_, '_>| {
        at.pay(player, &mut items);
        at.interrupt(player, None);
    };
    game.app.world_mut().run_system_once(interrupt).unwrap();
    assert_eq!(game.wear(), 3);
    game.ticks(2 * BETWEEN_USES);
    assert_eq!((game.told().len(), game.wear()), (1, 3));
    assert_eq!(game.refused(), 0);
}

/// Never for free: what cannot be saved is not done.
#[test]
fn a_use_that_costs_is_refused_while_nothing_is_saved() {
    let mut game = Game::new();
    game.app
        .world_mut()
        .resource_mut::<ChunkSaves>()
        .halt("test");
    game.use_it(game.held, None, 1);
    assert_eq!((game.told().len(), game.refused()), (0, 1));
}

/// Refused, a use costs nothing.
#[test]
fn a_use_refused_takes_nothing() {
    let mut game = Game::new();
    let far = Some(BlockPos::new(i32::MAX, i32::MIN, 0));
    game.use_it(game.held, far, BETWEEN_USES + 1);
    assert_eq!((game.refused(), game.wear()), (1, 0));
}

#[test]
fn uses_sent_faster_than_allowed_count_once_the_latest_in_its_place() {
    let mut game = Game::new();
    game.use_it(game.held, None, 1);
    for x in 0..20 {
        game.use_it(game.held, Some(BlockPos::new(x % 2, 0, 0)), 0);
    }
    game.ticks(1);
    assert_eq!(game.told().len(), 1);
    game.ticks(BETWEEN_USES * 2);
    let last = Some(BlockPos::new(1, 0, 0));
    assert_eq!(game.told()[1..], [("m:rod".to_owned(), last)]);
}

#[test]
fn a_use_is_refused_for_an_item_not_held_a_far_block_or_an_unknown_item() {
    let mut game = Game::new();
    game.use_it(game.other, None, BETWEEN_USES + 1);
    let far = Some(BlockPos::new(i32::MAX, i32::MIN, 0));
    game.use_it(game.held, far, BETWEEN_USES + 1);
    game.use_it(ItemTypeId(u16::MAX), None, BETWEEN_USES + 1);
    assert_eq!(game.told(), []);
    assert_eq!(game.refused(), 3);
}

#[test]
fn the_dead_and_those_who_may_not_interact_use_nothing() {
    let mut game = Game::new();
    game.app
        .world_mut()
        .entity_mut(game.player)
        .insert(Dead::default());
    game.use_it(game.held, None, BETWEEN_USES + 1);
    game.app
        .world_mut()
        .entity_mut(game.player)
        .remove::<(Dead, ControlledBy)>();
    game.use_it(game.held, None, BETWEEN_USES + 1);
    assert_eq!(game.told(), []);
    assert_eq!(game.refused(), 2);
}

/// A tick named too far ahead is answered at once, not kept: it only delays within its bound.
#[test]
fn a_tick_far_ahead_delays_nothing() {
    let mut game = Game::new();
    let held = game.held;
    let mut using = game
        .app
        .world_mut()
        .get_mut::<UsingItem>(game.player)
        .unwrap();
    using.ask(Tick(1_000_000), held, None);
    game.ticks(1);
    assert_eq!(game.told().len(), 1);
}

/// Its player holds one `name`, the first of its slots, and that alone.
fn hold(game: &mut Game, name: &str) -> ItemTypeId {
    let stack = StoredStack {
        item: ItemId::new(9).unwrap(),
        name: name.to_owned(),
        quantity: std::num::NonZeroU16::MIN,
        slot: 0,
        wear: 0,
        data: None,
        inside: Vec::new(),
    };
    let held = Inventory::from_stored(vec![stack]);
    game.app.world_mut().entity_mut(game.player).insert(held);
    game.app.world().resource::<Items>().id_of(name).unwrap()
}

/// In a mode whose items are free, nothing is waited for: neither what was started before, nor another use.
#[test]
fn free_items_wait_for_nothing() {
    let mut game = Game::new();
    let horn = hold(&mut game, "m:horn");
    game.use_it(horn, None, BETWEEN_USES);
    game.use_it(horn, None, BETWEEN_USES);
    assert_eq!((game.told().len(), game.refused()), (1, 1));
    let free = game_content::modes::ModeRules {
        free_items: true,
        ..Default::default()
    };
    let player = game.player;
    crate::test_support::live_by(&mut game.app, player, free);
    for _ in 0..2 {
        game.use_it(horn, None, BETWEEN_USES);
    }
    assert_eq!((game.told().len(), game.refused()), (3, 1));
    // It must hold it all the same.
    let other = game.other;
    game.use_it(other, None, BETWEEN_USES);
    assert_eq!((game.told().len(), game.refused()), (3, 2));
}

/// Whatever of its group is used, whoever holds it back or not.
#[test]
fn an_item_waits_for_the_cooldown_of_its_group() {
    let mut game = Game::new();
    let horn = hold(&mut game, "m:horn");
    game.use_it(horn, None, 1);
    let started = game.app.world().resource::<Tick>().0;
    assert_eq!((game.told().len(), game.refused()), (1, 0));

    let pipe = hold(&mut game, "m:pipe");
    game.use_it(pipe, None, BETWEEN_USES);
    assert_eq!((game.told().len(), game.refused()), (1, 1));
    let other = game.app.world().resource::<Items>().get(game.other);
    let other = other.unwrap().name.clone();
    let other = hold(&mut game, &other);
    game.use_it(other, None, BETWEEN_USES);
    assert_eq!((game.told().len(), game.refused()), (2, 1));

    // A second, 30 ticks: refused at the last one.
    let now = game.app.world().resource::<Tick>().0;
    game.ticks(started + 29 - now - 1);
    hold(&mut game, "m:pipe");
    game.use_it(pipe, None, 1);
    assert_eq!((game.told().len(), game.refused()), (2, 2));
    game.use_it(pipe, None, BETWEEN_USES);
    assert_eq!((game.told().len(), game.refused()), (3, 2));

    let saves = game.app.world().resource::<ChunkSaves>();
    let saved = saves.pending_cooldowns();
    let held: Vec<_> = (saved[0].cooldowns.iter())
        .map(|held| (held.name.as_str(), held.left, held.lasts))
        .collect();
    assert_eq!((saved.len(), held), (1, vec![("m:horns", 30, 30)]));
}

/// A use refused for something else starts nothing.
#[test]
fn a_use_refused_starts_no_cooldown() {
    let mut game = Game::new();
    let horn = (game.app.world().resource::<Items>()).id_of("m:horn");
    // It holds none.
    game.use_it(horn.unwrap(), None, 1);
    assert_eq!(game.refused(), 1);
    let cooldowns = game.app.world().get::<Cooldowns>(game.player).unwrap();
    let now = *game.app.world().resource::<Tick>();
    assert_eq!(cooldowns.left("m:horns", now), 0);
}

/// Puts nothing on.
struct Refuses;

impl crate::inventory::LetsWear for Refuses {
    fn lets_wear(&mut self, _: &mut VoxelWorld, wearing: &Wearing<'_>) -> bool {
        assert!(wearing.put_on && wearing.place == "m:finger");
        false
    }
}

/// Refused by who decides, or used by one who dies before the frame ends, it stays in the hand.
#[test]
fn what_may_not_be_worn_or_is_not_yet_stays_in_the_hand() {
    let in_hand = |game: &Game| {
        let held = game.app.world().get::<Inventory>(game.player).unwrap();
        held.get(0).is_some() && held.get(FIRST_WORN_SLOT).is_none()
    };
    let mut game = Game::new();
    let ring = hold(&mut game, "m:ring");
    game.app
        .insert_resource(WornJudge(Some(Box::new(Refuses))))
        .init_main::<RealmBlocks>();
    game.use_it(ring, None, 1);
    assert!(in_hand(&game));
    assert!(game.told().is_empty());

    let mut game = Game::new();
    (game.app).add_systems(FixedPostUpdate, take_owed_by_dead.after(answer_uses));
    let ring = hold(&mut game, "m:ring");
    let now = *game.app.world().resource::<Tick>();
    let mut using = (game.app.world_mut().get_mut::<UsingItem>(game.player)).unwrap();
    using.ask(now, ring, None);
    game.late(1);
    assert!(
        game.app
            .world()
            .get::<UsingItem>(game.player)
            .unwrap()
            .puts_on()
    );
    (game.app.world_mut().entity_mut(game.player)).insert(Dead::default());
    game.late(1);
    game.app.world_mut().run_schedule(Update);
    assert!(in_hand(&game));
}

/// One press does one thing: it is put on, and no script is told of a use.
#[test]
fn what_is_worn_by_its_use_is_put_on_and_told_to_nobody() {
    let mut game = Game::new();
    let ring = hold(&mut game, "m:ring");
    game.use_it(ring, None, 1);
    let inventory = |game: &Game| {
        game.app
            .world()
            .get::<Inventory>(game.player)
            .unwrap()
            .clone()
    };
    let held = inventory(&game);
    assert!(held.get(0).is_none());
    assert_eq!(held.get(FIRST_WORN_SLOT).unwrap().name, "m:ring");
    assert_eq!((game.told().len(), game.refused()), (0, 0));
    // It is no longer in the hand.
    game.use_it(ring, None, 20);
    assert_eq!((inventory(&game), game.refused()), (held, 1));
}
