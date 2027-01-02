//! Blows in a headless app: their pace, their chain, when they land, and what a client may not do.

use crate::realm::{MainState as _, RealmBlocks};
use game_content::modes::{ModeRules, ModeTable};
use game_content::pack::parse_manifest;
use game_content::pack_rules::{HarmSource, StatusSource, load_harms, load_statuses};
use game_content::test_support::{
    GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, GAME_STATUS_FILES, shipped,
};
use game_persistence::{IdentityProvider, PlayerSession, StoredGrants, StoredStack};
use game_protocol::{MoveInput, PlayerId};
use game_sim::{GameModes, GaugeNames, Gauges, MoveState, SimVel, Statuses};
use game_voxel::BlockPos;
use lightyear::prelude::Lifetime;

use std::num::NonZeroU16;

use super::*;
use crate::between_players::PlayersHarmPlayers;
use crate::creatures::LetsTouch;
use crate::creatures::tests::{Shipped, feet, field, gauge, shipped_and, went};
use crate::gauges::{GaugeRules, Lasting, Moment, PlayerGauges};
use crate::inventory::{Inventory, InventoryLimits, ItemIds, improve, improving};
use crate::mechanisms::FlowRules;
use crate::player_interest::PlayerInterest;
use crate::protected::{Area, AreaRules};
use crate::world::{ChunkSaves, WorldClock};

const LIFE: &str = "mossholm_survival:life";
/// Three blows: two of 4 every 15 ticks that land after 5, one of 5 that takes 24 and lands after 8.
const SWORD: &str = "mossholm_survival:stone_sword";
const STICK: &str = "mossholm_survival:stick";
const STATUSES: [(&str, &str); 4] = [
    ("strong.ron", "(again: stack(3), hands: (strike: 50))"),
    ("spent.ron", "(hands: (strike: -100))"),
    ("tired.ron", "(hands: (recover: -50))"),
    ("firm.ron", "(again: stack(3), resists_push: 40)"),
];
/// In front of the player, at two blocks.
const NEAR: (i32, i32) = (0, -2);

/// A player at the middle of the field with a sword, a stick and a sword in its slots, that looks north, and a
/// creature with 100 of life at each of the places.
struct Game {
    app: App,
    player: Entity,
    link: Entity,
    creatures: Vec<CreatureId>,
}

impl Game {
    fn new(places: &[(i32, i32)]) -> Self {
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
        // The game's too: its harms and its gauges give some.
        let files: Vec<_> = (GAME_STATUS_FILES.iter().copied())
            .chain(STATUSES)
            .collect();
        let statuses = StatusSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &files,
            changes: &[],
        };
        let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
        let touch = TouchRules::new(&loaded.rules.touch, &harms, &blocks);
        let names = GaugeNames(loaded.gauges.table());
        let server = ServerRights::builtin();
        let rights = server.rights_with(IdentityProvider::DevClient, &StoredGrants::default(), 0);
        let mut app = App::new();
        app.insert_resource(Weapons::new(&loaded.rules.striking, &touch))
            .insert_resource(
                BodyRules::new(FlowRules::default().into(), touch.into(), &names)
                    .with_statuses(&statuses, &names),
            )
            // The bare hand strikes nobody but in the tests that are about it ([`Self::bare`]).
            .insert_resource(Items(loaded.items.with_hand(None).unwrap()))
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
            .init_main::<PlayersHarmPlayers>()
            .init_resource::<PlayerInterest>()
            .init_resource::<ItemIds>()
            .init_resource::<InventoryLimits>()
            .init_resource::<ChunkSaves>()
            .init_resource::<StrikeLimits>()
            .add_observer(forget_the_way)
            .add_systems(FixedPostUpdate, (follow_players, strike).chain());
        let link = app.world_mut().spawn(rights).id();
        let player = fighter(app.world_mut(), link, (1, (0, 0), 0));
        Self {
            app,
            player,
            link,
            creatures,
        }
    }

    /// Another player at `(x, z)` that looks south, with what the first one has. Each sees the other.
    fn other(&mut self, x: i32, z: i32) -> Entity {
        let world = self.app.world_mut();
        let other = fighter(world, self.link, (2, (x, z), 1 << 15));
        let mut interest = world.resource_mut::<PlayerInterest>();
        interest.meet(&[self.player, other]);
        other
    }

    /// Players may harm one another, and another one is at [`NEAR`].
    fn against() -> (Self, Entity) {
        let mut game = Self::new(&[]);
        game.app.insert_main(PlayersHarmPlayers(true));
        let other = game.other(NEAR.0, NEAR.1);
        (game, other)
    }

    /// `player` has the status `name`, once more if it had it.
    fn give(&mut self, player: Entity, name: &str) {
        self.give_for(player, name, None);
    }

    /// The same, for so many ticks from the next one on.
    fn give_for(&mut self, player: Entity, name: &str, lasts: Option<u32>) {
        let world = self.app.world_mut();
        let at = Moment::after(*world.resource::<Tick>(), *world.resource::<WorldClock>());
        world.resource_scope(|world, bodies: Mut<'_, BodyRules>| {
            world.resource_scope(|world, rules: Mut<'_, GaugeRules>| {
                let mut players = world.query::<(&mut PlayerGauges, &mut Statuses)>();
                let (mut gauges, mut statuses) = players.get_mut(world, player).unwrap();
                let kind = bodies.statuses.named(name).unwrap();
                let mut lasting = Lasting {
                    bodies: &bodies,
                    rules: &rules,
                    gauges: &mut gauges,
                    statuses: &mut statuses,
                    at,
                };
                assert!(lasting.give(kind, lasts));
            });
        });
    }

    /// What `player` has left of its life, in whole points.
    fn life(&self, player: Entity) -> i32 {
        let world = self.app.world();
        let number = world.resource::<GaugeNames>().named("life").unwrap();
        let (gauges, clock) = (world.get::<PlayerGauges>(player), self.now().0.into());
        let rules = world.resource::<GaugeRules>();
        gauges.unwrap().value(rules, number, clock).unwrap() / 1000
    }

    /// The bare hand strikes as the game says. It strikes only what is aimed at: its player looks down at the middle of the
    /// one in front of it, lower than its eyes.
    fn bare(places: &[(i32, i32)]) -> Self {
        let mut game = Self::new(places);
        game.app.insert_resource(Items(shipped().items));
        let down = PlayerInput(MoveInput {
            pitch: -38,
            ..MoveInput::default()
        });
        game.app.world_mut().entity_mut(game.player).insert(down);
        game
    }

    /// Its player lives by these rules.
    fn lives_by(&mut self, rules: ModeRules) {
        let modes = ModeTable::new(vec![("a:mode".to_owned(), rules)], None).unwrap();
        self.app.insert_resource(GameModes(modes));
        let world = self.app.world_mut();
        world.entity_mut(self.player).insert(PlayerMode(0));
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

    fn striking(&mut self) -> Mut<'_, Striking> {
        self.app.world_mut().get_mut(self.player).unwrap()
    }

    /// The client presses at the tick that is over, which is answered at the next.
    fn press(&mut self, behind: u8) {
        let now = self.now();
        self.striking().ask(now, creatures(behind));
        self.ticks(1);
    }

    /// The button is held down for `count` ticks.
    fn hold(&mut self, count: u32) {
        for _ in 0..count {
            self.press(0);
        }
    }

    fn holds(&mut self, slot: u16) {
        let world = self.app.world_mut();
        world.entity_mut(self.player).insert(SelectedSlot(slot));
    }

    /// The blows its player began, those refused, and the uses taken from its first sword.
    fn done(&self) -> (u8, u32, u16) {
        let world = self.app.world();
        let action = world.get::<PlayerAction>(self.player).unwrap();
        let striking = world.get::<Striking>(self.player).unwrap();
        let inventory = world.get::<Inventory>(self.player).unwrap();
        let wear = inventory.get(0).unwrap().wear;
        (action.struck, striking.refused, wear)
    }

    /// What was taken from each creature, in whole points.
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

    /// The first creature was at its place until `ago` ticks ago, and is far aside since.
    fn went(&mut self, ago: u64) {
        let id = self.creatures[0];
        let mut all = self.app.world_mut().main_state_mut::<Creatures>().unwrap();
        went(&mut all, id, ago, feet(20, 0, NEAR.1));
    }
}

/// The creatures are seen so late, and the players in time.
fn creatures(creatures: u8) -> Behind {
    Behind {
        players: 0,
        creatures,
    }
}

/// The player `number` at `(x, z)`, that looks by `yaw`, with a sword, a stick and a sword.
fn fighter(
    world: &mut World,
    link: Entity,
    (number, (x, z), yaw): (u32, (i32, i32), u16),
) -> Entity {
    let stack = |slot: u16, name: &str| StoredStack {
        item: ItemId::new(u64::from(number - 1) * 10 + u64::from(slot) + 1).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::MIN,
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    };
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
    let ground = MoveState {
        on_ground: true,
        ..MoveState::default()
    };
    let owner = ControlledBy {
        owner: link,
        lifetime: Lifetime::SessionBased,
    };
    let stacks = vec![stack(0, SWORD), stack(1, STICK), stack(2, SWORD)];
    world
        .spawn((
            (session, owner, PlayerInput(look)),
            (Striking::default(), PlayerAction::default()),
            (SimPos(feet(x, 0, z)), SimVel::default(), ground),
            (gauges, Statuses::default(), PlayerTrail::default()),
            (SelectedSlot(0), Inventory::from_stored(stacks)),
        ))
        .id()
}

#[test]
fn a_blow_lands_after_its_time_and_wears_what_it_was_struck_with() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0]));
    game.ticks(4);
    assert_eq!(game.took(), [0], "the arm is on its way");
    game.ticks(1);
    assert_eq!((game.done(), game.took()), ((1, 0, 1), vec![4]));
    game.ticks(60);
    assert_eq!(game.took(), [4], "one press, one blow");
}

/// The player looks north: what it strikes goes north. Who is not struck stays.
#[test]
fn who_is_struck_is_pushed_away() {
    let mut game = Game::new(&[NEAR, (0, 3)]);
    let speeds = |game: &Game| {
        let all = game.app.world().main_state::<Creatures>().unwrap();
        [0, 1].map(|at| all.get(game.creatures[at]).unwrap().state.vel)
    };
    game.press(0);
    assert_eq!(speeds(&game), [Default::default(); 2], "not landed yet");
    game.ticks(5);
    let [struck, behind] = speeds(&game);
    assert!(struck.x == 0 && struck.z < 0, "{struck:?}");
    assert_eq!(behind, Default::default());
}

/// Two quick blows and a slow one, then the first again, however fast the presses come.
#[test]
fn the_button_held_down_goes_on_at_the_pace_of_the_chain() {
    let mut game = Game::new(&[NEAR]);
    let mut begins = Vec::new();
    for tick in 0..60 {
        let before = game.done().0;
        game.hold(1);
        if game.done().0 != before {
            begins.push(tick);
        }
    }
    assert_eq!(begins, [0, 15, 30, 54]);
    assert_eq!(game.took(), [4 + 4 + 5 + 4]);
    assert_eq!(game.done(), (4, 0, 4));
}

#[test]
fn a_press_too_early_waits_and_one_alone_does() {
    let mut game = Game::new(&[NEAR]);
    game.hold(5);
    game.ticks(10);
    assert_eq!(game.done().0, 1);
    game.ticks(1);
    assert_eq!(game.done().0, 2, "at its time");
    game.ticks(100);
    assert_eq!(game.done().0, 2, "of the four, one waited");
}

#[test]
fn a_chain_left_too_long_begins_again() {
    let after = |wait: u32| {
        let mut game = Game::new(&[NEAR]);
        for _ in 0..2 {
            game.press(0);
            game.ticks(14);
        }
        game.ticks(wait);
        game.press(0);
        game.ticks(20);
        game.took()
    };
    // 0.6 s, 18 ticks, after when it might follow.
    assert_eq!(after(18), [4 + 4 + 5]);
    assert_eq!(after(19), [4 + 4 + 4]);
}

#[test]
fn a_blow_is_lost_with_what_was_in_the_hand() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    // The same kind, another stack.
    game.holds(2);
    game.ticks(10);
    assert_eq!(game.took(), [0]);
    // It wins no time, and begins the chain again.
    game.press(0);
    assert_eq!(game.done().0, 1);
    game.ticks(20);
    assert_eq!((game.done().0, game.took()), (2, vec![4]));
}

/// What the weapon carries adds to each of its blows, whatever they take; nothing once it is another that strikes.
#[test]
fn an_improved_weapon_takes_more_and_leaves_a_status() {
    let files = [(
        "keen.ron",
        r#"(on: ["mossholm_survival:stone_sword"], levels: 3, changes: [
            strike(first: 2, each: 1), gives_struck(status: "mossholm_survival:slowness", first: 2)])"#,
    )];
    let keen = ("mossholm_survival:keen", Some(2));
    let mut game = Game::new(&[NEAR]);
    improving(game.app.world_mut(), &files);
    improve(game.app.world_mut(), game.player, 0, keen).unwrap();
    game.press(0);
    game.ticks(5);
    assert_eq!(game.took(), [7]);
    game.holds(2);
    game.ticks(60);
    game.press(0);
    game.ticks(5);
    assert_eq!(game.took(), [7 + 4], "the other sword is plain");

    let (mut game, other) = Game::against();
    improving(game.app.world_mut(), &files);
    improve(game.app.world_mut(), game.player, 0, keen).unwrap();
    let slowed = |game: &Game| {
        let statuses = game.app.world().get::<Statuses>(other).unwrap();
        let mut all = statuses.0.as_slice().iter();
        all.any(|status| status.name.as_str() == "mossholm_survival:slowness")
    };
    let before = game.life(other);
    game.press(0);
    assert!(!slowed(&game));
    game.ticks(5);
    assert!(slowed(&game));
    assert_eq!(before - game.life(other), 7);
}

#[test]
fn a_blow_that_meets_nobody_is_seen_and_wears_nothing() {
    let mut game = Game::new(&[(0, 2), (0, -8)]);
    game.press(0);
    game.ticks(10);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0, 0]));
}

/// The third blow is wide and strikes three at once: one use, all the same.
#[test]
fn a_wide_blow_strikes_several_for_one_use() {
    let mut game = Game::new(&[(0, -2), (2, -1), (-2, -1)]);
    game.hold(45);
    let took = game.took();
    assert_eq!(took.iter().sum::<i32>(), 4 + 4 + 3 * 5, "{took:?}");
    assert_eq!(game.done().2, 3);
}

#[test]
fn what_may_not_strike_is_refused() {
    let refused = |change: &dyn Fn(&mut Game)| {
        let mut game = Game::new(&[NEAR]);
        change(&mut game);
        game.press(0);
        game.ticks(20);
        assert_eq!(game.took(), [0]);
        let (struck, refused, _) = game.done();
        (struck, refused)
    };
    let stick = refused(&|game| game.holds(1));
    assert_eq!(stick, (0, 1), "a stick strikes nobody");
    let empty = refused(&|game| game.holds(7));
    assert_eq!(empty, (0, 1), "nor does an empty hand");
    let rights = refused(&|game| {
        let link = game.link;
        game.app.world_mut().entity_mut(link).remove::<Rights>();
    });
    assert_eq!(rights, (0, 1), "who may not interact");
    let unsaved = refused(&|game| {
        let mut saves = game.app.world_mut().resource_mut::<ChunkSaves>();
        saves.halt("a test");
    });
    assert_eq!(unsaved, (0, 1), "nothing would be saved");
    let dead = refused(&|game| {
        let player = game.player;
        game.app
            .world_mut()
            .entity_mut(player)
            .insert(Dead::default());
    });
    assert_eq!(dead, (0, 0), "a dead one asks for nothing");
}

/// The blow under way goes with its player.
#[test]
fn one_that_dies_first_strikes_nobody() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    let player = game.player;
    game.app
        .world_mut()
        .entity_mut(player)
        .insert(Dead::default());
    game.ticks(10);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0]));
}

/// Nor does the blow of one put in another realm, begun or only asked.
#[test]
fn one_cut_short_strikes_nobody() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    let now = game.now();
    game.striking().ask(now, Behind::default());
    game.striking().cut_short();
    game.ticks(60);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0]));
}

/// What the mods' scripts refuse: the harm of one creature.
struct Spares(CreatureId);

impl LetsTouch for Spares {
    fn lets_touch(&mut self, _: &mut VoxelWorld, _: &mut Creatures, to: &Touching<'_>) -> bool {
        assert!(to.harm.is_some(), "a blow names its harm");
        to.id != self.0
    }
}

/// One that is spared loses nothing, and is not pushed: the blow that met it alone wears nothing.
#[test]
fn a_creature_a_script_spares_is_not_harmed() {
    let mut game = Game::new(&[NEAR]);
    let spares = Spares(game.creatures[0]);
    game.app
        .insert_resource(CreatureJudge(Some(Box::new(spares))));
    game.press(0);
    game.ticks(10);
    assert_eq!((game.done().2, game.took()), (0, vec![0]));
    let all = game.app.world().main_state::<Creatures>().unwrap();
    let vel = all.get(game.creatures[0]).unwrap().state.vel;
    assert_eq!(vel, Default::default());
}

#[test]
fn a_creature_in_an_area_that_keeps_its_attacker_out_is_spared() {
    let struck = |allowed: &[u32], usable, harmless| {
        let mut game = Game::new(&[NEAR]);
        let (low, high) = (BlockPos::new(-3, 0, -5), BlockPos::new(3, 3, -1));
        let rules = AreaRules { usable, harmless };
        let mut areas = Areas::default();
        assert!(areas.protect(10, "mossholm", "pen", Area::new(low, high, allowed, rules)));
        game.app.insert_main(areas);
        game.press(0);
        game.ticks(10);
        // Nothing done, nothing worn.
        assert_eq!(game.done().2, u16::from(game.took() != [0]));
        game.took()[0]
    };
    assert_eq!(struck(&[], false, false), 0);
    assert_eq!(struck(&[1], false, false), 4, "its player is let in");
    assert_eq!(struck(&[1], true, true), 0, "nothing harms there");
}

/// The bodies are put back by what the client says, and by no more than the server lets.
#[test]
fn a_blow_strikes_what_its_player_saw_within_the_bound() {
    let took = |ago: u64, behind: u8| {
        let mut game = Game::new(&[NEAR]);
        game.press(behind);
        game.ticks(4);
        game.went(ago);
        game.ticks(1);
        game.took()[0]
    };
    assert_eq!(took(5, 5), 4, "it was there as its player saw it");
    assert_eq!(took(6, 5), 0, "it had left already");
    assert_eq!(
        took(5, 0),
        0,
        "one that sees it in time strikes where it is"
    );
    // 250 ms: 8 ticks.
    assert_eq!(took(8, u8::MAX), 4);
    assert_eq!(took(9, u8::MAX), 0, "past the bound, whatever is said");
}

/// A press for a tick its server has not come to waits for it; one no client leads by does not.
#[test]
fn a_press_waits_for_its_tick() {
    let begins = |lead: u32| {
        let mut game = Game::new(&[]);
        let now = game.now();
        game.striking().ask(Tick(now.0 + lead), creatures(0));
        (0..40).find(|_| {
            game.ticks(1);
            game.done().0 == 1
        })
    };
    assert_eq!(begins(0), Some(0));
    assert_eq!(begins(4), Some(4));
    assert_eq!(begins(1_000_000), Some(0));
}

/// Its clock went back: the press from before does not hold back the new one.
#[test]
fn a_press_of_an_earlier_tick_takes_the_place_of_the_one_that_waits() {
    let mut striking = Striking::default();
    striking.ask(Tick(120), creatures(1));
    striking.ask(Tick(121), creatures(2));
    assert_eq!(striking.asked.unwrap().tick, Tick(120));
    striking.ask(Tick(107), creatures(3));
    assert_eq!(striking.asked.unwrap().tick, Tick(107));
    // Across the wrap.
    striking.ask(Tick(u32::MAX), creatures(4));
    assert_eq!(striking.asked.unwrap().tick, Tick(u32::MAX));
    striking.ask(Tick(3), creatures(5));
    assert_eq!(striking.asked.unwrap().behind, creatures(4));
}

/// The saves stop while the arm is on its way: nothing is done, since nothing would be worn.
#[test]
fn a_blow_that_could_not_be_saved_does_nothing_as_it_lands() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    let mut saves = game.app.world_mut().resource_mut::<ChunkSaves>();
    saves.halt("a test");
    game.ticks(10);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0]));
}

/// Its first slot holds `count` swords worn by `wear`.
fn swords(game: &mut Game, count: u16, wear: u16) {
    let sword = StoredStack {
        item: ItemId::new(1).unwrap(),
        name: SWORD.to_owned(),
        quantity: NonZeroU16::new(count).unwrap(),
        slot: 0,
        wear,
        data: None,
        inside: Vec::new(),
    };
    let inventory = Inventory::from_stored(vec![sword]);
    let world = game.app.world_mut();
    world.entity_mut(game.player).insert(inventory);
}

/// Held in a pile from before its type wore, it would strike for ever for nothing.
#[test]
fn a_pile_of_what_wears_strikes_nobody() {
    let mut game = Game::new(&[NEAR]);
    swords(&mut game, 2, 0);
    game.press(0);
    game.ticks(10);
    assert_eq!((game.done(), game.took()), ((0, 1, 0), vec![0]));
}

/// A sword struck to its last use is gone, and strikes no more.
#[test]
fn the_last_use_ends_what_strikes() {
    let mut game = Game::new(&[NEAR]);
    swords(&mut game, 1, 129);
    game.hold(30);
    assert_eq!(game.took(), [4]);
    let action = *game.app.world().get::<PlayerAction>(game.player).unwrap();
    assert_eq!(action.struck, 1);
}

/// An empty hand, what does not strike by itself, a pile of what wears and a sword worn out: all strike as the bare
/// hand does, and nothing wears for it.
#[test]
fn what_does_not_strike_by_itself_strikes_as_a_hand() {
    let hand = shipped().items.hand().unwrap().clone();
    let blow = hand.blows[0];
    assert_eq!(blow.arc, 0, "it mines beside a body");
    let struck = |change: &dyn Fn(&mut Game)| {
        let mut game = Game::bare(&[NEAR]);
        change(&mut game);
        game.press(0);
        game.ticks(blow_ticks(blow.lands_ms));
        assert_eq!(game.done().1, 0);
        (game.took()[0], game.done().2)
    };
    assert_eq!(struck(&|game| game.holds(7)), (1, 0), "an empty hand");
    assert_eq!(struck(&|game| game.holds(1)), (1, 0), "a stick");
    assert_eq!(struck(&|game| swords(game, 2, 0)), (1, 0), "a pile");
    assert_eq!(struck(&|game| swords(game, 1, 130)), (1, 130), "worn out");
    assert_eq!(struck(&|_| {}), (4, 1), "a sword is one");
}

/// What a hand held as the blow began is what it lands with.
#[test]
fn a_bare_hand_that_takes_something_loses_its_blow() {
    let mut game = Game::bare(&[NEAR]);
    game.holds(7);
    game.press(0);
    game.holds(0);
    game.ticks(10);
    assert_eq!(game.took(), [0]);
}

/// Nothing in the hand before and after: the stack alone would not tell.
#[test]
fn a_blow_is_lost_with_its_mode_or_its_life() {
    let struck = |meanwhile: &dyn Fn(&mut Game)| {
        let mut game = Game::bare(&[NEAR]);
        game.holds(7);
        game.press(0);
        meanwhile(&mut game);
        game.ticks(20);
        (game.done().0, game.took()[0])
    };
    assert_eq!(struck(&|_| {}), (1, 1));
    let quiet = |game: &mut Game| {
        game.lives_by(ModeRules {
            strikes: false,
            ..ModeRules::PLAIN
        });
    };
    assert_eq!(struck(&quiet), (1, 0));
    let dies = |game: &mut Game| {
        let player = game.player;
        let world = game.app.world_mut();
        world.entity_mut(player).insert(Dead::default());
        game.ticks(1);
        game.app.world_mut().entity_mut(player).remove::<Dead>();
    };
    assert_eq!(struck(&dies), (1, 0));
}

/// Each rule of a mode is of one effect: one that opens nothing may strike, and the reverse.
#[test]
fn a_mode_says_whether_its_players_strike() {
    let struck = |rules: ModeRules| {
        let mut game = Game::new(&[NEAR]);
        game.lives_by(rules);
        game.press(0);
        game.ticks(10);
        (game.done(), game.took()[0])
    };
    let plain = ModeRules::PLAIN;
    let quiet = ModeRules {
        strikes: false,
        ..plain.clone()
    };
    assert_eq!(struck(quiet), ((0, 1, 0), 0));
    let closed = ModeRules {
        interacts: false,
        ..plain
    };
    assert_eq!(struck(closed), ((1, 0, 1), 4));
}

#[test]
fn a_player_is_struck_only_where_players_may_harm_one_another() {
    let (mut game, other) = Game::against();
    game.press(0);
    game.ticks(4);
    assert_eq!(game.life(other), 20, "the arm is on its way");
    game.ticks(1);
    assert_eq!((game.life(other), game.life(game.player)), (16, 20));
    assert_eq!(game.done(), (1, 0, 1));
    // Pushed as a creature is: north, and off the ground.
    let world = game.app.world();
    let speed = world.get::<SimVel>(other).unwrap().0;
    assert!(speed.x == 0 && speed.y > 0 && speed.z < 0, "{speed:?}");
    assert!(!world.get::<MoveState>(other).unwrap().on_ground);
    let own = world.get::<SimVel>(game.player).unwrap();
    assert_eq!(*own, SimVel::default());

    let (mut calm, other) = Game::against();
    calm.app.insert_main(PlayersHarmPlayers(false));
    calm.press(0);
    calm.ticks(20);
    // The arm goes, and wears nothing.
    assert_eq!((calm.life(other), calm.done()), (20, (1, 0, 0)));
}

/// Whoever may not be struck as the blow lands takes nothing of it, and wears nothing of what struck.
#[test]
fn a_blow_spares_the_players_that_it_may_not_harm() {
    let struck = |meanwhile: &dyn Fn(&mut Game, Entity)| {
        let (mut game, other) = Game::against();
        game.press(0);
        meanwhile(&mut game, other);
        game.ticks(10);
        let took = 20 - game.life(other);
        assert_eq!(game.done().2, u16::from(took != 0));
        took
    };
    assert_eq!(struck(&|_, _| {}), 4);
    let dead = struck(&|game, other| {
        let world = game.app.world_mut();
        world.entity_mut(other).insert(Dead::default());
    });
    assert_eq!(dead, 0, "a dead one");
    let placed = struck(&|game, other| {
        let world = game.app.world_mut();
        world.entity_mut(other).insert(Placing::at_spawn(Tick(0)));
    });
    assert_eq!(placed, 0, "one that is not there yet");
    let gone = struck(&|game, other| {
        game.app
            .world_mut()
            .entity_mut(other)
            .remove::<SessionPlayer>();
    });
    assert_eq!(gone, 0);
    let unseen = struck(&|game, _| {
        game.app.insert_resource(PlayerInterest::default());
    });
    assert_eq!(unseen, 0, "one that its attacker's client was not told of");
    let spared = struck(&|game, other| {
        let rules = ModeRules {
            harmed: false,
            ..ModeRules::PLAIN
        };
        let modes = ModeTable::new(vec![("a:mode".to_owned(), rules)], None).unwrap();
        game.app.insert_resource(GameModes(modes));
        game.app.world_mut().entity_mut(other).insert(PlayerMode(0));
    });
    assert_eq!(spared, 0, "its mode spares it");
    let kept = |allowed: &'static [u32], usable, harmless| {
        struck(&move |game, _| {
            let (low, high) = (BlockPos::new(-3, 0, -5), BlockPos::new(3, 3, -1));
            let rules = AreaRules { usable, harmless };
            let mut areas = Areas::default();
            assert!(areas.protect(10, "mossholm", "pen", Area::new(low, high, allowed, rules)));
            game.app.insert_main(areas);
        })
    };
    assert_eq!(kept(&[], false, false), 0, "in an area of others");
    assert_eq!(kept(&[1], false, false), 4, "its attacker is let in");
    assert_eq!(kept(&[1], true, true), 0, "nothing harms there");
}

/// The attacker stands in an area that lets in `allowed`, and strikes one who stands before it. How much that took.
fn struck_from_an_area(allowed: &[u32], usable: bool, harmless: bool) -> i32 {
    let (mut game, other) = Game::against();
    let (low, high) = (BlockPos::new(-3, 0, -1), BlockPos::new(3, 3, 5));
    let rules = AreaRules { usable, harmless };
    let mut areas = Areas::default();
    assert!(areas.protect(
        10,
        "mossholm",
        "house",
        Area::new(low, high, allowed, rules)
    ));
    game.app.insert_main(areas);
    game.press(0);
    game.ticks(10);
    let took = 20 - game.life(other);
    assert_eq!(game.done().2, u16::from(took != 0));
    took
}

/// From the door of a house, one strikes no passer-by who could not strike back.
#[test]
fn nobody_strikes_from_where_they_may_not_be_struck() {
    assert_eq!(struck_from_an_area(&[1], false, false), 0, "its own house");
    assert_eq!(struck_from_an_area(&[1, 2], false, false), 4, "both let in");
    assert_eq!(struck_from_an_area(&[1], true, false), 4, "open to all");
    assert_eq!(struck_from_an_area(&[1, 2], true, true), 0, "harmless");
}

/// A blow goes through one that it may not harm, to who is behind.
#[test]
fn one_that_is_spared_shields_nobody() {
    let took = |harm: bool| {
        let mut game = Game::new(&[(0, -2)]);
        game.app.insert_main(PlayersHarmPlayers(harm));
        let other = game.other(0, -1);
        game.press(0);
        game.ticks(5);
        (20 - game.life(other), game.took()[0])
    };
    // The first blow strikes one: the nearest, whatever it is.
    assert_eq!(took(true), (4, 0));
    assert_eq!(took(false), (0, 4));
}

/// The third blow is wide: a creature and a player are struck by it, for one use.
#[test]
fn a_wide_blow_strikes_players_and_creatures_together() {
    let mut game = Game::new(&[(0, -2)]);
    game.app.insert_main(PlayersHarmPlayers(true));
    let other = game.other(2, -1);
    game.hold(45);
    let took = (20 - game.life(other), game.took()[0]);
    assert_eq!(took, (5, 4 + 4 + 5));
    assert_eq!(game.done().2, 3);
}

/// Players are put back as creatures are, by a number of their own; and never to before they were put elsewhere.
#[test]
fn a_player_is_struck_where_it_was_seen_within_the_bound() {
    // It goes aside `ago` ticks before the blow lands, on its feet or put there.
    let took = |ago: u32, players: u8, put: bool| {
        let (mut game, other) = Game::against();
        for left in (1..=20).rev() {
            if left == ago {
                let mut other = game.app.world_mut().entity_mut(other);
                other.insert(SimPos(feet(20, 0, NEAR.1)));
                if put {
                    other.insert(Placing::at_spawn(Tick(0))).remove::<Placing>();
                }
            }
            // Answered a tick later, it lands 5 after that.
            if left == 6 {
                let now = game.now();
                let behind = Behind {
                    players,
                    creatures: 0,
                };
                game.striking().ask(now, behind);
            }
            game.ticks(1);
        }
        assert_eq!(game.done().0, 1);
        20 - game.life(other)
    };
    assert_eq!(took(5, 5, false), 4, "it was there as its attacker saw it");
    assert_eq!(took(6, 5, false), 0, "it had left already");
    assert_eq!(took(5, 0, false), 0, "seen in time, it is gone");
    // 250 ms: 8 ticks.
    assert_eq!(took(8, u8::MAX, false), 4);
    assert_eq!(
        took(9, u8::MAX, false),
        0,
        "past the bound, whatever is said"
    );
    assert_eq!(took(5, 5, true), 0, "put elsewhere, it was never there");
}

/// The blows of a tick are found before any is done: neither is the first.
#[test]
fn two_may_kill_each_other_in_one_tick() {
    let (mut game, other) = Game::against();
    let players = [game.player, other];
    let number = game.app.world().resource::<GaugeNames>().named("life");
    for player in players {
        let world = game.app.world_mut();
        let now = world.resource::<Tick>().0.into();
        world.resource_scope(|world, rules: Mut<'_, GaugeRules>| {
            let mut gauges = world.get_mut::<PlayerGauges>(player).unwrap();
            gauges.set(&rules, number.unwrap(), 3_000, now);
        });
        let mut striking = world.get_mut::<Striking>(player).unwrap();
        striking.ask(Tick(1), creatures(0));
    }
    game.ticks(6);
    assert_eq!(players.map(|player| game.life(player)), [0, 0]);
}

#[test]
fn a_player_put_elsewhere_was_nowhere_before() {
    let at = |x| game_voxel::SubBlockPos::new(x, 0, 0);
    let mut app = App::new();
    app.insert_resource(WorldClock::at(1))
        .add_observer(forget_the_way)
        .add_systems(Update, follow_players);
    let start = (SimPos(at(1)), PlayerTrail::default());
    let player = app.world_mut().spawn(start).id();
    let goes = |app: &mut App, clock, x| {
        app.insert_resource(WorldClock::at(clock));
        app.world_mut().get_mut::<SimPos>(player).unwrap().0 = at(x);
        app.update();
    };
    let back = |app: &App, tick| app.world().get::<PlayerTrail>(player).unwrap().at(tick);
    goes(&mut app, 2, 2);
    goes(&mut app, 3, 3);
    assert!(back(&app, 2).is_some());
    // Put far away between two ticks, and placed before the next one ends.
    let mut there = app.world_mut().entity_mut(player);
    there
        .insert((SimPos(at(900)), Placing::at_spawn(Tick(0))))
        .remove::<Placing>();
    goes(&mut app, 4, 901);
    goes(&mut app, 5, 902);
    assert_eq!(
        [1, 2, 3].map(|tick| back(&app, tick).unwrap().0.x),
        [901; 3]
    );
}

/// What the statuses of a player do to its blows, on a creature as on a player.
#[test]
fn a_status_changes_what_blows_take() {
    let took = |names: &[&str]| {
        let mut game = Game::new(&[NEAR]);
        for name in names {
            game.give(game.player, name);
        }
        game.press(0);
        game.ticks(10);
        (game.took()[0], game.done())
    };
    assert_eq!(took(&["strong"]), (6, (1, 0, 1)));
    assert_eq!(took(&["strong", "strong"]), (8, (1, 0, 1)), "they add up");
    // Seen, and nothing worn for it.
    assert_eq!(took(&["spent"]), (0, (1, 0, 0)));

    let (mut game, other) = Game::against();
    game.give(game.player, "strong");
    game.press(0);
    game.ticks(5);
    assert_eq!(game.life(other), 14);
}

/// Half as fast: the blows land and follow one another twice as late, and in the same order.
#[test]
fn a_status_changes_the_pace_of_blows() {
    let mut game = Game::new(&[NEAR]);
    game.give(game.player, "tired");
    let (mut begins, mut lands) = (Vec::new(), Vec::new());
    for tick in 0..80 {
        let before = (game.done().0, game.done().2);
        game.hold(1);
        if game.done().0 != before.0 {
            begins.push(tick);
        }
        if game.done().2 != before.1 {
            lands.push(tick);
        }
    }
    assert_eq!((begins, lands), (vec![0, 30, 60], vec![10, 40, 76]));
    assert_eq!(game.took(), [4 + 4 + 5]);
}

#[test]
fn a_status_keeps_its_player_from_being_pushed() {
    let pushed = |times: usize| {
        let (mut game, other) = Game::against();
        for _ in 0..times {
            game.give(other, "firm");
        }
        game.press(0);
        game.ticks(5);
        assert_eq!(game.life(other), 16, "struck all the same");
        -game.app.world().get::<SimVel>(other).unwrap().0.z
    };
    let [free, less, still] = [0, 1, 3].map(pushed);
    assert!(0 < less && less < free, "{less} of {free}");
    assert_eq!(still, 0);
}

/// A status that is over by the end of the tick a blow begins in does not slow it: its client, which pressed a tick
/// earlier, knows as much (`pace_tick`).
#[test]
fn the_pace_is_that_of_the_statuses_that_outlast_the_beginning() {
    let lands = |lasts| {
        let mut game = Game::new(&[NEAR]);
        game.give_for(game.player, "tired", Some(lasts));
        game.press(0);
        (0..20).find(|_| {
            game.ticks(1);
            game.took() == [4]
        })
    };
    // Begun in the first of its ticks: of one that has no other, nothing is felt.
    assert_eq!([lands(1), lands(2), lands(3)], [4, 9, 9].map(Some));
}
