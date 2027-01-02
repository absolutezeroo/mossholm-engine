//! The weather at any date: drawn, asked for, and what is read back.

use game_content::skies::WeatherRules;
use game_sim::TICK_HZ;
use proptest::prelude::*;

use super::walk::{EPOCH, spells};
use super::*;

const SECRET: [u8; 32] = [7; 32];

fn shipped() -> SkyRules {
    let skies = game_content::test_support::shipped().skies;
    let (_, rules) = skies.world().unwrap();
    rules.clone()
}

fn weather(rules: &SkyRules) -> WorldWeather {
    WorldWeather::first(Some(rules), SECRET)
}

fn named(rules: &SkyRules, name: &str) -> u8 {
    number_of(rules, name).unwrap()
}

/// `weather` asked for at `clock`.
fn force(weather: &mut WorldWeather, name: &str, clock: u64, lasts: Option<u64>) {
    let mut saves = ChunkSaves::default();
    weather
        .force(Some((name, lasts)), clock, (RealmId::MAIN, &mut saves))
        .unwrap();
    assert!(saves.has_unsent());
}

fn free(weather: &mut WorldWeather, clock: u64) {
    let mut saves = ChunkSaves::default();
    weather
        .force(None, clock, (RealmId::MAIN, &mut saves))
        .unwrap();
}

/// Every epoch is full, without a hole, and each spell is one its pack allows after the one before.
#[test]
fn an_epoch_is_full_and_follows_the_table() {
    let rules = shipped();
    let mut count = 0;
    for epoch in 0..500 {
        let found = spells(&rules, &Secret(SECRET), 0, epoch);
        count += found.len();
        assert_eq!(found[0].from, epoch * EPOCH);
        assert_eq!(Some(found[0].weather), rules.first_weather);
        assert_eq!(found.last().unwrap().until, Some((epoch + 1) * EPOCH));
        for pair in found.windows(2) {
            assert_eq!(pair[0].until, Some(pair[1].from));
            let after = rules.successors(pair[0].weather);
            assert!(after.iter().any(|(next, _)| *next == pair[1].weather));
            let lasts = (pair[1].from - pair[0].from) / u64::from(TICK_HZ);
            let (least, most) = rules.weathers[usize::from(pair[0].weather)].1.lasts_s;
            assert!((u64::from(least)..=u64::from(most)).contains(&lasts));
        }
    }
    // Some 12 an epoch, one each ten minutes.
    assert!((8..=16).contains(&(count / 500)), "{count}");
}

/// The shortest spells a pack may write still end, and every weather of the game is seen.
#[test]
fn the_walk_ends_and_goes_everywhere() {
    let kind = |after| WeatherRules {
        lasts_s: (60, 60),
        comes_s: 1,
        precipitation: 0,
        after: vec![(after, 1)],
    };
    let short = SkyRules {
        first_weather: Some(0),
        weathers: vec![("a:one".to_owned(), kind(1)), ("a:two".to_owned(), kind(0))],
        ..SkyRules::default()
    };
    let found = spells(&short, &Secret(SECRET), 0, 3);
    assert_eq!(found.len(), 120);
    assert_eq!(found[119].until, Some(4 * EPOCH));
    assert!(spells(&SkyRules::default(), &Secret(SECRET), 0, 3).is_empty());

    let rules = shipped();
    let mut seen = vec![false; rules.weathers.len()];
    for epoch in 0..100 {
        for spell in spells(&rules, &Secret(SECRET), 0, epoch) {
            seen[usize::from(spell.weather)] = true;
        }
    }
    assert!(seen.iter().all(|seen| *seen), "{seen:?}");
}

#[test]
fn another_secret_or_zone_is_another_weather() {
    let rules = shipped();
    let of = |secret, zone| spells(&rules, &Secret([secret; 32]), zone, 0);
    assert_eq!(of(1, 0), of(1, 0));
    assert_ne!(of(1, 0), of(2, 0));
    assert_ne!(of(1, 0), of(1, 1));
}

proptest! {
    /// Any date, at once, is what one gets by walking from spell to spell; and whatever is asked for,
    /// at whatever dates, the past is what it was.
    #[test]
    fn the_past_is_never_changed(
        asked in prop::collection::vec((1_u64..90_000, 0_usize..5, prop::option::of(1_u64..60_000)), 0..12),
        dates in prop::collection::vec(0_u64..700_000, 1..12),
    ) {
        let rules = shipped();
        let mut weather = weather(&rules);
        let mut now = 0;
        for (later, which, lasts) in asked {
            now += later;
            let past: Vec<_> = (dates.iter())
                .filter(|date| **date < now)
                .map(|date| (*date, weather.at(&rules, *date).unwrap().weather))
                .collect();
            match rules.weathers.get(which) {
                Some((name, _)) => force(&mut weather, name, now, lasts),
                None => free(&mut weather, now),
            }
            for (date, was) in past {
                prop_assert_eq!(weather.at(&rules, date).unwrap().weather, was);
            }
        }
        // From spell to spell, without a hole.
        let mut clock = 0;
        let mut walked = Vec::new();
        while clock < 700_000 {
            let spell = weather.at(&rules, clock).unwrap();
            prop_assert_eq!(spell.from, clock);
            walked.push(spell);
            let Some(until) = spell.until else { break };
            prop_assert!(until > clock);
            clock = until;
        }
        for date in dates {
            let at_once = weather.at(&rules, date).unwrap();
            prop_assert!(walked.contains(&at_once), "{at_once:?} at {date}");
        }
        // And read back, the same.
        let text = weather.record().unwrap().unwrap();
        let (again, unread) = WorldWeather::opened(Some(&text), Some(&rules), [0; 32], u64::MAX);
        prop_assert_eq!(unread, None);
        prop_assert_eq!(again, weather);
    }

    /// No date fails, however far.
    #[test]
    fn any_date_has_a_weather(clock in any::<u64>()) {
        let rules = shipped();
        let weather = weather(&rules);
        // The last epoch is cut by the end of numbers.
        prop_assume!(clock < u64::MAX - EPOCH);
        let (now, until) = weather.told(&rules, clock).unwrap();
        prop_assert!(now.present.from <= clock);
        prop_assert!(until.is_some_and(|until| until > clock));
    }
}

/// What was asked for begins now, ends when it says or when it is let go, and only the last of a tick
/// counts.
#[test]
fn a_weather_asked_for_holds_until_it_ends() {
    let rules = shipped();
    let (rain, storm) = (
        named(&rules, "mossholm_survival:rain"),
        named(&rules, "mossholm_survival:storm"),
    );
    let drawn = weather(&rules);
    let mut weather = drawn.clone();
    force(&mut weather, "mossholm_survival:storm", 100, None);
    force(&mut weather, "mossholm_survival:rain", 100, Some(50));
    let held = Stretch {
        weather: rain,
        from: 100,
        until: Some(150),
    };
    assert_eq!(weather.at(&rules, 149), Some(held));
    assert!(weather.is_forced(&rules, 149) && !weather.is_forced(&rules, 150));
    // The drawn one goes on around it.
    let after = weather.at(&rules, 150).unwrap();
    assert_eq!(
        (after.weather, after.from),
        (rules.first_weather.unwrap(), 150)
    );
    assert_eq!(weather.at(&rules, 99).unwrap().until, Some(100));
    let (now, until) = weather.told(&rules, 120).unwrap();
    assert_eq!(until, Some(150));
    assert_eq!(now.previous.unwrap().from, 0);
    assert_eq!((now.present.weather, now.next.unwrap().from), (rain, 150));

    force(&mut weather, "mossholm_survival:storm", 200, None);
    let (now, until) = weather.told(&rules, 90_000_000).unwrap();
    assert_eq!((now.present.weather, now.next, until), (storm, None, None));
    free(&mut weather, 300);
    assert_eq!(weather.at(&rules, 299).unwrap().weather, storm);
    assert_eq!(weather.at(&rules, 50_000_000), drawn.at(&rules, 50_000_000));
}

/// The sky of a realm has a weather of its own: not the world's nor another realm's, the same each time it opens, and not
/// told by its seed alone.
#[test]
fn each_realm_under_its_own_sky_has_its_own_weather() {
    let rules = shipped();
    let world = weather(&rules);
    let realm = world.beside(&rules, 5);
    assert_eq!(realm, world.beside(&rules, 5));
    let of_another_world = WorldWeather::first(Some(&rules), [8; 32]).beside(&rules, 5);
    for other in [&world, &world.beside(&rules, 6), &of_another_world] {
        assert_ne!(realm, *other);
        let same = |clock| realm.at(&rules, clock) == other.at(&rules, clock);
        assert!(!(0..20).map(|epoch| epoch * EPOCH + EPOCH / 2).all(same));
    }
}

/// Dates past what anything asks for are forgotten; too many near ones are refused, and nothing changes.
#[test]
fn a_world_remembers_so_many() {
    let rules = shipped();
    let name = "mossholm_survival:rain";
    let (mut weather, _) = WorldWeather::opened(None, Some(&rules), SECRET, 1_000);
    for clock in 0..1_000 {
        force(&mut weather, name, clock * 10, Some(5));
        let kept = weather.kept.as_ref().unwrap().forced.len();
        assert!(kept <= 102, "{kept}");
    }
    let mut weather = self::weather(&rules);
    for clock in 0..256 {
        force(&mut weather, name, clock * 10, Some(5));
    }
    let before = weather.clone();
    let mut saves = ChunkSaves::default();
    let refused = weather.force(Some((name, None)), 9_000, (RealmId::MAIN, &mut saves));
    assert_eq!(refused, Err(Refused::Full));
    assert!(!saves.has_unsent());
    assert_eq!(weather, before);
    assert!(weather.record().unwrap().unwrap().len() < game_persistence::MAX_TICK_META_BYTES);
}

#[test]
fn what_cannot_be_saved_does_not_change() {
    let rules = shipped();
    let mut weather = weather(&rules);
    let before = weather.clone();
    let mut saves = ChunkSaves::default();
    saves.halt("test");
    let refused = weather.force(
        Some(("mossholm_survival:rain", None)),
        5,
        (RealmId::MAIN, &mut saves),
    );
    assert_eq!(refused, Err(Refused::Halted));
    assert_eq!(weather, before);
}

/// A pack whose weather is gone leaves the drawn one in its place, and finds its dates again if it
/// comes back.
#[test]
fn a_weather_gone_from_the_packs_is_the_drawn_one() {
    let rules = shipped();
    let mut asked = weather(&rules);
    force(&mut asked, "mossholm_survival:storm", 100, None);
    let mut less = rules.clone();
    let storm = named(&rules, "mossholm_survival:storm");
    less.weathers.remove(usize::from(storm));
    for (_, kind) in &mut less.weathers {
        kind.after.retain(|(after, _)| *after != storm);
    }
    assert_eq!(less.problem(), None, "the last by name, so no other moves");
    assert_eq!(
        asked.gone(&less).collect::<Vec<_>>(),
        ["mossholm_survival:storm"]
    );
    assert_eq!(asked.at(&less, 500), weather(&less).at(&less, 500));
    assert_eq!(asked.gone(&rules).count(), 0);
    // A sky without any weather keeps what the world has.
    let text = asked.record().unwrap().unwrap();
    let none = SkyRules::default();
    let (kept, _) = WorldWeather::opened(Some(&text), Some(&none), [0; 32], u64::MAX);
    assert_eq!(kept.at(&none, 500), None);
    assert_eq!(kept.record().unwrap().unwrap(), text);
}

#[test]
fn a_record_that_does_not_hold_begins_another_weather() {
    let rules = shipped();
    let record = |forced: &str| {
        let secret = serde_json::to_string(&SECRET).unwrap();
        format!(r#"{{"format":1,"secret":{secret},"forced":[{forced}]}}"#)
    };
    let one =
        |from: u64, until: &str| format!(r#"{{"weather":"a:b","from":{from},"until":{until}}}"#);
    let open = |text: &str| WorldWeather::opened(Some(text), Some(&rules), [1; 32], u64::MAX);
    assert_eq!(open(&record("")), (weather(&rules), None));
    assert_eq!(open(&record(&one(5, "null"))).1, None);
    for wrong in [
        String::new(),
        "sunny".to_owned(),
        record("").replace("\"format\":1", "\"format\":2"),
        record("").replace("[7,", "["),
        record(&one(5, "5")),
        record(&format!("{},{}", one(5, "9"), one(8, "null"))),
        record(&format!("{},{}", one(5, "null"), one(8, "9"))),
        record(&vec![one(5, "5"); 257].join(",")),
    ] {
        let (weather, unread) = open(&wrong);
        assert!(unread.is_some(), "{wrong}");
        assert_eq!(weather, WorldWeather::first(Some(&rules), [1; 32]));
    }
    // No sky, nothing to keep.
    let (none, _) = WorldWeather::opened(None, None, SECRET, u64::MAX);
    assert_eq!(none.record().unwrap(), None);
}

/// A record ahead of the world's clock, that no run of the game writes: what is asked for now takes
/// its place, and is read back.
#[test]
fn what_was_asked_for_later_than_now_is_dropped() {
    let rules = shipped();
    let mut asked = weather(&rules);
    force(&mut asked, "mossholm_survival:rain", 1_000, Some(1_000));
    force(&mut asked, "mossholm_survival:storm", 50, None);
    let text = asked.record().unwrap().unwrap();
    let (again, unread) = WorldWeather::opened(Some(&text), Some(&rules), [1; 32], u64::MAX);
    assert_eq!((&again, unread), (&asked, None));
    let storm = named(&rules, "mossholm_survival:storm");
    assert_eq!(again.at(&rules, 1_500).unwrap().weather, storm);
}

/// Neither a log nor an error says the secret.
#[test]
fn the_secret_is_not_said() {
    let said = format!("{:?}", weather(&shipped()));
    assert!(!said.contains("7, 7"), "{said}");
}
