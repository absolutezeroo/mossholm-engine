//! The looks of statuses and harms: whole names, one pack's in place of another's, what is refused, and
//! the shipped pack's, each naming what is there.

use super::*;
use crate::LoadError;
use crate::pack::{PackManifest, parse_manifest};
use crate::test_support::{
    GAME_DIR, GAME_HARM_FILES, GAME_HARM_LOOK_FILES, GAME_MANIFEST, GAME_PACK_ID,
    GAME_PARTICLE_FILES, GAME_SOUND_FILES, GAME_STATUS_FILES, GAME_STATUS_LOOK_FILES,
};

type Files<'a> = &'a [(&'a str, &'a str)];

fn manifest(id: &str, depends: &str) -> PackManifest {
    let text = format!(r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#);
    parse_manifest(&text).unwrap()
}

/// The looks of a pack `a`, then of a pack `b` that depends on it: its statuses and its harms.
fn load(a: [Files<'_>; 2], b: [Files<'_>; 2]) -> Result<StatusLooks, LoadError> {
    let first = manifest("a", "");
    let second = manifest("b", r#"(id: "a", version: "*")"#);
    load_status_looks(&[
        StatusLookPack {
            dir: "a",
            manifest: &first,
            statuses: a[0],
            harms: a[1],
        },
        StatusLookPack {
            dir: "b",
            manifest: &second,
            statuses: b[0],
            harms: b[1],
        },
    ])
}

fn refused(statuses: Files<'_>, harms: Files<'_>) -> String {
    load([statuses, harms], [&[], &[]]).unwrap_err().to_string()
}

#[test]
fn a_look_is_that_of_the_status_of_its_name_with_whole_names() {
    let slow = r##"(
        name: "a.status.slow", icon: "slow", harmful: true,
        tint: (color: "#102030", strength: 0.5, every_s: 2),
        starts: (sounds: [(sound: "b_c")]),
        lasts: (particles: [(effect: "drops", from: "head", per_s: 3, in_own_view: false)]),
    )"##;
    let fall = r##"(flash: (color: "#ff0000", strength: 0.5, for_s: 0.3),
        shake: (degrees: 3, for_s: 0.2), particles: [(effect: "mossholm:dust")])"##;
    let looks = load([&[("slow.ron", slow)], &[("fall.ron", fall)]], [&[], &[]]).unwrap();
    let look = &looks.statuses["a:slow"];
    assert_eq!(look.icon.as_deref(), Some("a:slow"));
    let tint = Tint {
        color: [0x10, 0x20, 0x30],
        strength: 0.5,
        every_s: Some(2.0),
    };
    assert_eq!(look.tint, Some(tint));
    assert_eq!(look.starts.sounds[0].sound, "a:b_c");
    assert_eq!(look.lasts.particles[0].effect, "a:drops");
    assert!(!look.lasts.particles[0].in_own_view);
    let harm = &looks.harms["a:fall"];
    assert_eq!(harm.given.particles[0].effect, "mossholm:dust");
    assert!(harm.given.particles[0].in_own_view, "seen unless said not");
}

#[test]
fn a_pack_gives_the_status_of_another_its_look() {
    let own = r#"(name: "a.slow")"#;
    let other = r#"(replaces: "a:slow", name: "b.slow")"#;
    let looks = load([&[("slow.ron", own)], &[]], [&[("mine.ron", other)], &[]]).unwrap();
    let names: Vec<(&str, Option<&str>)> = (looks.statuses.iter())
        .map(|(name, look)| (name.as_str(), look.name.as_deref()))
        .collect();
    assert_eq!(names, [("a:slow", Some("b.slow"))]);

    // Of one that has no look of its own too.
    let looks = load([&[], &[]], [&[("mine.ron", other)], &[]]).unwrap();
    assert!(looks.statuses.contains_key("a:slow"));

    let twice = load(
        [&[], &[]],
        [&[("mine.ron", other), ("too.ron", other)], &[]],
    );
    let message = twice.unwrap_err().to_string();
    assert!(message.contains("only one may"), "{message}");
}

#[test]
fn what_cannot_be_is_refused_all_at_once() {
    let wrong = r##"(
        name: "no key", icon: "c:slow",
        tint: (color: "red", strength: 2, every_s: 0),
        lasts: (sounds: [(sound: "Hum", per_s: 0)], particles: [(effect: "x", per_s: 21, offset: (9, 0, 0))]),
    )"##;
    let message = refused(&[("slow.ron", wrong)], &[]);
    for part in [
        "`no key` is no key of a text",
        "does not depend on `c`",
        "`tint.color` is `red`",
        "`tint.strength` is 2",
        "`tint.every_s` is 0",
        "`lasts.sounds.sound`",
        "`lasts.sounds.per_s` is 0",
        "`lasts.particles.per_s` is 21",
        "`lasts.particles.offset` is 9",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
    let own = refused(&[("slow.ron", r#"(replaces: "a:fast")"#)], &[]);
    assert!(own.contains("one of this pack itself"), "{own}");
    let nan = refused(&[], &[("x.ron", "(shake: (degrees: NaN, for_s: 9))")]);
    assert!(nan.contains("shake.degrees"), "{nan}");
    assert!(nan.contains("shake.for_s"), "{nan}");
    let many = format!("(particles: [{}])", r#"(effect: "x"),"#.repeat(9));
    let many = refused(&[], &[("x.ron", &many)]);
    assert!(many.contains("9 entries"), "{many}");
    let typo = refused(&[("x.ron", "(tnit: 1)")], &[]);
    assert!(typo.contains("tnit"), "{typo}");
    let long = " ".repeat(MAX_STATUS_LOOK_BYTES + 1);
    assert!(refused(&[("x.ron", &long)], &[]).contains("bytes"));
}

fn stems<'a>(files: &'a [(&str, &str)]) -> impl Iterator<Item = String> + 'a {
    (files.iter()).map(|(name, _)| format!("{GAME_PACK_ID}:{}", name.trim_end_matches(".ron")))
}

/// Every status and harm of the shipped pack has its look, and each look its status, its effects and
/// its sounds.
#[test]
fn the_shipped_looks_name_what_is_there() {
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let looks = load_status_looks(&[StatusLookPack {
        dir: GAME_DIR,
        manifest: &manifest,
        statuses: &GAME_STATUS_LOOK_FILES[..],
        harms: &GAME_HARM_LOOK_FILES[..],
    }])
    .unwrap();
    let statuses: Vec<String> = stems(&GAME_STATUS_FILES).collect();
    assert!(looks.statuses.keys().eq(statuses.iter()));
    let harms: Vec<String> = stems(&GAME_HARM_FILES).collect();
    assert!(looks.harms.keys().eq(harms.iter()));

    let effects: Vec<String> = stems(&GAME_PARTICLE_FILES).collect();
    let sounds: Vec<String> = stems(&GAME_SOUND_FILES).collect();
    let bursts = (looks.statuses.values())
        .flat_map(|look| [&look.starts, &look.ends])
        .chain(looks.harms.values().map(|look| &look.given));
    let mut named = (Vec::new(), Vec::new());
    for burst in bursts {
        named
            .0
            .extend(burst.particles.iter().map(|one| &one.effect));
        named.1.extend(burst.sounds.iter().map(|one| &one.sound));
    }
    for look in looks.statuses.values() {
        named
            .0
            .extend(look.lasts.particles.iter().map(|one| &one.effect));
        named
            .1
            .extend(look.lasts.sounds.iter().map(|one| &one.sound));
        // One left out of the list shows no picture.
        assert!(look.name.is_some() && (look.hidden || look.icon.is_some()));
    }
    for effect in named.0 {
        assert!(effects.contains(effect), "{effect}");
    }
    for sound in named.1 {
        assert!(sounds.contains(sound), "{sound}");
    }
}
