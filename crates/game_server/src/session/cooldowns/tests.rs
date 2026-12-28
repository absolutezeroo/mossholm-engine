//! Cooldowns by themselves: how long, what is told and what is saved.

use game_content::items::{ItemRegistry, ItemType};
use game_content::test_support::shipped;
use game_persistence::PlayerSession;
use game_protocol::PlayerId;

use super::*;

const SESSION: PlayerSession = PlayerSession::FIRST;

/// A second, 30 ticks.
fn cooldown(group: &str) -> Cooldown {
    Cooldown {
        lasts_ms: 1000,
        group: group.to_owned(),
    }
}

/// `a:bell` alone, `a:horn` and `a:pipe` together.
fn items() -> Items {
    let item = |name: &str, group: &str| ItemType {
        name: name.to_owned(),
        max_stack: 1,
        durability: None,
        places: None,
        tool: None,
        consumed: None,
        cooldown: Some(cooldown(group)),
        holds: None,
        spares_blocks: false,
        strikes: None,
    };
    let items = vec![
        item("a:bell", "a:bell"),
        item("a:horn", "a:horns"),
        item("a:pipe", "a:horns"),
    ];
    Items(ItemRegistry::new(items, &shipped().registry).unwrap())
}

fn stored(name: &str, left: u32, lasts: u32) -> StoredCooldown {
    StoredCooldown {
        name: name.to_owned(),
        left,
        lasts,
    }
}

fn told(item: u16, since: u32, until: u32) -> UiToClient {
    UiToClient::Cooldown {
        item: ItemTypeId(item),
        since,
        until,
    }
}

/// What a save at `now` records; `None` for nothing.
fn saved(world: &mut World, player: Entity, now: u32) -> Option<Vec<StoredCooldown>> {
    let mut saves = ChunkSaves::default();
    let owner = SessionPlayer {
        player: PlayerId::new(1).unwrap(),
        session: SESSION,
    };
    let mut cooldowns = world.get_mut::<Cooldowns>(player).unwrap();
    Cooldowns::save(&mut cooldowns, &mut saves, owner, Tick(now));
    let mut saves = saves.pending_cooldowns();
    saves.pop().map(|save| save.cooldowns)
}

#[test]
fn a_group_waits_together_and_no_other() {
    let mut cooldowns = Cooldowns::default();
    let near_the_end = Tick(u32::MAX - 9);
    cooldowns.start(ItemTypeId(1), &cooldown("a:horns"), near_the_end);
    assert_eq!(cooldowns.left("a:horns", near_the_end), 30);
    assert_eq!(cooldowns.left("a:bell", near_the_end), 0);
    // The numbers of ticks go round.
    assert_eq!(cooldowns.left("a:horns", Tick(19)), 1);
    assert_eq!(cooldowns.left("a:horns", Tick(20)), 0);
    assert_eq!(cooldowns.left("a:horns", Tick(21)), 0);
}

#[test]
fn a_use_let_through_early_waits_for_what_was_left_too() {
    let mut cooldowns = Cooldowns::default();
    cooldowns.start(ItemTypeId(1), &cooldown("a:horns"), Tick(100));
    cooldowns.start(ItemTypeId(1), &cooldown("a:horns"), Tick(128));
    assert_eq!(cooldowns.left("a:horns", Tick(128)), 32);
}

#[test]
fn each_start_is_told_once_and_one_who_enters_is_told_all_it_waits_for() {
    let items = items();
    let mut cooldowns = Cooldowns::default();
    cooldowns.start(ItemTypeId(2), &cooldown("a:horns"), Tick(100));
    assert_eq!(cooldowns.news(&items), [told(2, 100, 130)]);
    assert!(cooldowns.news(&items).is_empty());

    let rows = vec![
        stored("a:bell", 5, 30),
        stored("a:horns", 30, 30),
        stored("b:gone", 7, 7),
    ];
    let mut cooldowns = Cooldowns::entering(rows, Tick(10));
    let since = 10_u32.wrapping_sub(25);
    assert_eq!(
        cooldowns.news(&items),
        [told(0, since, 15), told(1, 10, 40)]
    );
    assert!(cooldowns.news(&items).is_empty());
}

#[test]
fn what_is_left_is_saved_until_nothing_is() {
    let mut world = World::new();
    let nothing = world.spawn(Cooldowns::default()).id();
    assert_eq!(saved(&mut world, nothing, 0), None);

    // Of a group no item has any more: kept as it was.
    let rows = vec![stored("b:gone", 7, 9)];
    let player = world.spawn(Cooldowns::entering(rows, Tick(10))).id();
    let left = saved(&mut world, player, 12);
    assert_eq!(left, Some(vec![stored("b:gone", 5, 9)]));
    // The row goes, once.
    assert_eq!(saved(&mut world, player, 17), Some(Vec::new()));
    assert_eq!(saved(&mut world, player, 18), None);
}

/// A save refused leaves the rows there: the next one is still made.
#[test]
fn a_refused_save_is_made_again() {
    let mut world = World::new();
    let rows = vec![stored("a:bell", 1, 30)];
    let player = world.spawn(Cooldowns::entering(rows, Tick(0))).id();
    let mut halted = ChunkSaves::default();
    halted.halt("test");
    let owner = SessionPlayer {
        player: PlayerId::new(1).unwrap(),
        session: SESSION,
    };
    let mut cooldowns = world.get_mut::<Cooldowns>(player).unwrap();
    Cooldowns::save(&mut cooldowns, &mut halted, owner, Tick(5));
    assert_eq!(saved(&mut world, player, 6), Some(Vec::new()));
}

#[test]
fn past_the_most_a_player_has_the_soonest_over_makes_room() {
    let mut cooldowns = Cooldowns::default();
    for number in 0..MAX_SAVED_COOLDOWNS {
        let at = Tick(u32::try_from(number).unwrap() / 8);
        cooldowns.start(ItemTypeId(0), &cooldown(&format!("a:g{number}")), at);
    }
    cooldowns.start(ItemTypeId(0), &cooldown("a:last"), Tick(9));
    assert_eq!(cooldowns.under_way.len(), MAX_SAVED_COOLDOWNS);
    assert_eq!(cooldowns.left("a:g0", Tick(9)), 0);
    assert_eq!(cooldowns.left("a:last", Tick(9)), 30);
}
