//! The day of a world opened again: from what it stored, whatever that is.

use game_content::skies::NamedPart;
use game_sim::{HOUR, NORMAL_RATE};

use super::*;

/// Day from 6 to 18, night after, each part `minutes`.
fn sky(minutes: u32) -> SkyRules {
    let part = |name: &str, from| NamedPart {
        name: name.to_owned(),
        from,
        lasts_s: minutes * 60,
    };
    SkyRules {
        parts: vec![part("light", 6_000), part("dark", 18_000)],
        starts_at: 9_000,
        ..SkyRules::default()
    }
}

#[test]
fn a_new_world_begins_at_the_hour_its_sky_says() {
    let (day, unread) = WorldDay::opened(None, Some(&sky(10)), 5_000);
    assert_eq!(unread, None);
    assert_eq!(day.anchor().hour(5_000), 9 * HOUR);
    assert_eq!(day.anchor().moment(5_000).day, 0);
    // Without a sky: noon, whenever.
    let (none, _) = WorldDay::opened(None, None, 5_000);
    assert_eq!(none.anchor().hour(5_000), 12 * HOUR);
    assert_eq!(none.anchor().hour(u64::MAX), 12 * HOUR);
}

#[test]
fn a_world_opened_again_has_the_same_hour() {
    let sky = sky(10);
    let (day, _) = WorldDay::opened(None, Some(&sky), 100);
    let set = WorldDay(
        day.anchor()
            .forward_to(777, 20 * HOUR)
            .at_rate(777, NORMAL_RATE / 2),
    );
    let text = set.record().unwrap();
    let (again, unread) = WorldDay::opened(Some(&text), Some(&sky), 9_999);
    assert_eq!((again, unread), (set, None));
}

/// A pack that makes its days longer moves no hour, and one that takes its day away and gives it
/// back begins it again.
#[test]
fn a_sky_that_changed_keeps_the_day_and_the_hour() {
    let (day, _) = WorldDay::opened(None, Some(&sky(10)), 0);
    let day = WorldDay(day.anchor().forward_to(0, 20 * HOUR));
    let text = day.record().unwrap();
    let (longer, _) = WorldDay::opened(Some(&text), Some(&sky(60)), 0);
    assert_eq!(longer.anchor().hour(0), 20 * HOUR);
    assert_eq!(longer.anchor().moment(0).day, day.anchor().moment(0).day);
    let (none, _) = WorldDay::opened(Some(&text), None, 0);
    assert_eq!(none.anchor().hour(0), 12 * HOUR);
    let (back, _) = WorldDay::opened(Some(&none.record().unwrap()), Some(&sky(10)), 0);
    assert_eq!(back.anchor().hour(0), 9 * HOUR);
}

/// The clock went back with a copy of the world: the hour is the anchor's, and goes on.
#[test]
fn an_anchor_ahead_of_the_clock_does_not_stop_the_day() {
    let (day, _) = WorldDay::opened(None, Some(&sky(10)), 1_000_000);
    let text = day.record().unwrap();
    let (opened, unread) = WorldDay::opened(Some(&text), Some(&sky(10)), 50);
    assert_eq!(unread, None);
    assert_eq!(opened.anchor().hour(50), 9 * HOUR);
    assert!(opened.anchor().hour(5_000) > 9 * HOUR);
}

#[test]
fn what_cannot_be_read_begins_the_day_again_and_is_told() {
    let sky = sky(10);
    let (day, _) = WorldDay::opened(None, Some(&sky), 0);
    let good = day.record().unwrap();
    let whole = DayParts::of(&sky).ticks();
    let ticks = format!("\"ticks\":{}", day.anchor().ticks);
    for bad in [
        String::new(),
        "noon".to_owned(),
        good.replace("\"format\":1", "\"format\":2"),
        good.replace("\"rate\":65536", "\"rate\":4000000000"),
        good.replacen(&ticks, &format!("\"ticks\":{whole}"), 1),
        // Parts no day has.
        good.replace("\"from\":18000", "\"from\":6000"),
    ] {
        assert_ne!(bad, good);
        let (day, unread) = WorldDay::opened(Some(&bad), Some(&sky), 42);
        assert!(unread.is_some(), "{bad}");
        assert_eq!(day.anchor().hour(42), 9 * HOUR);
    }
}

#[test]
fn a_change_is_saved_with_its_tick_or_not_made() {
    let mut saves = ChunkSaves::default();
    let (mut day, _) = WorldDay::opened(None, Some(&sky(10)), 0);
    let (first, second) = (
        day.anchor().forward_to(5, 20 * HOUR),
        day.anchor().forward_to(5, 7 * HOUR),
    );
    // Two in one tick: the last one is the world's.
    assert!(day.change(first, RealmId::MAIN, &mut saves));
    assert!(day.change(second.clone(), RealmId::MAIN, &mut saves));
    assert_eq!(day.anchor(), &second);
    assert!(saves.has_unsent());
    saves.halt("test");
    assert!(!day.change(second.at_rate(9, 0), RealmId::MAIN, &mut saves));
    assert_eq!(day.anchor(), &second);
}
