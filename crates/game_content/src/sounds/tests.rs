use std::collections::BTreeMap;
use std::path::Path;

use game_voxel::BlockId;

use super::*;
use crate::blocks::load_engine_pack;
use crate::lang::{LanguageSource, Languages, parse_languages};
use crate::pack::parse_manifest;
use crate::test_support::ENGINE_DIR;
use crate::{ContentError, LoadError};

const ENGINE: &str = r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#;
const A: &str = r#"(id: "a", version: "0.1.0", api_version: 1)"#;
const B: &str =
    r#"(id: "b", version: "0.1.0", api_version: 1, depends: [(id: "a", version: "*")])"#;
const PLAIN: &str = r#"(files: ["x"])"#;

type Files<'a> = &'a [(&'a str, &'a str)];

/// A pack, by its folders.
#[derive(Clone, Copy, Default)]
struct Pack<'a> {
    manifest: &'a str,
    sounds: Files<'a>,
    sets: Files<'a>,
    ambiences: Files<'a>,
    blocks: Files<'a>,
}

fn load(packs: &[Pack<'_>]) -> Result<Sounds, LoadError> {
    let manifests: Vec<_> = packs
        .iter()
        .map(|pack| parse_manifest(pack.manifest).unwrap())
        .collect();
    let packs: Vec<_> = packs
        .iter()
        .zip(&manifests)
        .map(|(pack, manifest)| SoundPack {
            dir: &manifest.id,
            manifest,
            sounds: pack.sounds,
            sets: pack.sets,
            ambiences: pack.ambiences,
            block_looks: pack.blocks,
        })
        .collect();
    load_sounds(&packs)
}

fn a<'a>(sounds: Files<'a>) -> Pack<'a> {
    Pack {
        manifest: A,
        sounds,
        ..Pack::default()
    }
}

fn said(read: Result<Sounds, LoadError>) -> String {
    let Err(LoadError::Invalid(errors)) = read else {
        panic!("expected errors, got {read:?}");
    };
    let lines: Vec<String> = errors.iter().map(ContentError::to_string).collect();
    lines.join("\n")
}

fn names(sounds: Vec<&Arc<Sound>>) -> Vec<String> {
    sounds.into_iter().map(|sound| sound.name.clone()).collect()
}

#[test]
fn what_a_file_leaves_out_is_a_plain_sound_of_a_block() {
    let read = load(&[a(&[("one.ron", PLAIN)])]).unwrap();
    let sound = &read.sounds["a:one"];
    assert_eq!(sound.files, ["a:x"]);
    assert_eq!(
        (sound.volume, sound.pitch),
        (Between::one(1.0), Between::one(1.0))
    );
    assert_eq!(sound.category, Category::Blocks);
    assert_eq!((sound.heard_from, sound.at_once), (16.0, 4));
    assert_eq!((sound.echoes, sound.muffled), (1.0, 1.0));
    assert_eq!(sound.says, None);
    assert_eq!(read.recordings().into_iter().collect::<Vec<_>>(), ["a:x"]);
}

#[test]
fn a_sound_says_the_key_of_a_text() {
    let says = |key: &str| {
        let file = format!(r#"(files: ["x"], says: "{key}")"#);
        load(&[a(&[("one.ron", &file)])])
    };
    let read = says("a.sound.door").unwrap();
    assert_eq!(read.sounds["a:one"].says.as_deref(), Some("a.sound.door"));
    let told = said(says("A door opens"));
    assert!(told.contains("`says`: `A door opens`"), "{told}");
}

#[test]
fn what_is_wrong_is_all_told() {
    let sound =
        r#"(files: [], volume: (0.5, 9), pitch: 0, heard_from: 900, at_once: 0, echoes: 3)"#;
    let told = said(load(&[a(&[("one.ron", sound), ("No.ron", PLAIN)])]));
    for part in [
        "files",
        "volume",
        "pitch",
        "heard_from",
        "at_once",
        "echoes",
        "No.ron",
    ] {
        assert!(told.contains(part), "no `{part}` in:\n{told}");
    }
    let place = r#"(sound: "gone", around: 5, hours: (3, 25), quiets: 2, fade_s: 0,
        under: (least: 9, most: 3), near: [(of: [], whole: 0)])"#;
    let told = said(load(&[Pack {
        ambiences: &[("one.ron", place)],
        ..a(&[])
    }]));
    for part in [
        "`around` needs `every_s`",
        "hours",
        "quiets",
        "fade_s",
        "`least` 9 is above `most` 3",
        "`near[0].of`: expected names of blocks",
        "`near[0]`: `least` is 0 and `whole` 0",
        "no loaded pack has the sound `a:gone`",
    ] {
        assert!(told.contains(part), "no `{part}` in:\n{told}");
    }
    // An unknown field is a mistake, not nothing.
    assert!(said(load(&[a(&[("one.ron", r#"(files: ["x"], loud: 2)"#)])])).contains("loud"));
}

#[test]
fn a_pack_takes_the_place_of_what_it_depends_on_has() {
    let own = r#"(files: ["mine"], replaces: "a:one")"#;
    let wind = Pack {
        ambiences: &[("wind.ron", r#"(sound: "one")"#)],
        sets: &[("kind.ron", r#"(broken: ["one"])"#)],
        ..a(&[("one.ron", PLAIN)])
    };
    let b = Pack {
        manifest: B,
        sounds: &[("one.ron", own)],
        sets: &[("kind.ron", r#"(muffles: 3, replaces: "a:kind")"#)],
        ambiences: &[("calm.ron", r#"(sound: "one", replaces: "a:wind")"#)],
        ..Pack::default()
    };
    let read = load(&[wind, b]).unwrap();
    assert_eq!(read.sounds["a:one"].files, ["b:mine"]);
    assert_eq!(read.sets["a:kind"].muffles, 3.0);
    // Two ambiences would be heard: only the one that stays is there.
    assert_eq!(read.ambiences.keys().collect::<Vec<_>>(), ["b:calm"]);
    let twice = Pack {
        sounds: &[("one.ron", own), ("two.ron", own)],
        ..b
    };
    let told = said(load(&[wind, twice]));
    assert!(told.contains("only one may"), "{told}");
}

/// What the block says, else its set, else the engine pack's; and an event no one says a word of has the
/// sound of the one it is like.
#[test]
fn a_block_has_its_own_then_its_sets_then_the_usual() {
    let engine = Pack {
        manifest: ENGINE,
        sounds: &[("step.ron", PLAIN), ("break.ron", PLAIN)],
        sets: &[(
            "usual.ron",
            r#"(stepped: ["step"], broken: ["break"], placed: ["step"], muffles: 1.5)"#,
        )],
        ..Pack::default()
    };
    let own =
        r#"(textures: all("x"), sounds: (set: "kind", broken: ["one"], placed: [], echoes: 0.1))"#;
    let pack = Pack {
        sets: &[(
            "kind.ron",
            r#"(stepped: ["one", "mossholm:step"], muffles: 0.2)"#,
        )],
        blocks: &[("own.ron", own), ("plain.ron", r#"(textures: all("x"))"#)],
        ..a(&[("one.ron", PLAIN)])
    };
    // It names a sound of the engine pack, which every pack may.
    let read = load(&[engine, pack]).unwrap();
    let at = |block: &str, event| names(read.at(block, event));
    assert_eq!(at("a:own", SoundEvent::Broken), ["a:one"]);
    assert_eq!(at("a:own", SoundEvent::Stepped), ["a:one", "mossholm:step"]);
    assert_eq!(at("a:own", SoundEvent::Jumped), ["a:one", "mossholm:step"]);
    assert_eq!(at("a:own", SoundEvent::Cracked), ["a:one"]);
    assert!(at("a:own", SoundEvent::Placed).is_empty());
    assert_eq!(at("a:plain", SoundEvent::Climbed), ["mossholm:step"]);
    assert_eq!(at("a:plain", SoundEvent::Broken), ["mossholm:break"]);
    assert_eq!(read.walls("a:own"), (0.2, 0.1));
    assert_eq!(read.walls("a:plain").0, 1.5);
}

#[test]
fn what_a_block_says_wrong_is_told_with_its_line() {
    let look = "(\n    textures: all(\"x\"),\n    sounds: (set: \"gone\", muffles: 99, broken: [\"no\"], \
                goes_on: [(sound: \"one\", whole: 0)]),\n)";
    let told = said(load(&[Pack {
        blocks: &[("own.ron", look)],
        ..a(&[("one.ron", PLAIN)])
    }]));
    for part in [
        "a/assets/blocks/own.ron:3: sounds",
        "muffles",
        "whole",
        "no loaded pack has the sound `a:no`",
        "no loaded pack has the set of sounds `a:gone`",
    ] {
        assert!(told.contains(part), "no `{part}` in:\n{told}");
    }
}

#[test]
fn what_is_heard_follows_the_state() {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "lamp.ron",
            r#"(color: (1, 2, 3), properties: { "lit": bool })"#,
        ),
        ("plain.ron", "(color: (1, 2, 3))"),
    ];
    let registry = load_engine_pack(ENGINE_DIR, ENGINE, &files).unwrap();
    let look = r#"(textures: all("x"), sounds: (
        changed: [(when: { "lit": true }, sound: "on"), (when: { "lit": false }, sound: "off")],
        goes_on: [(when: { "lit": true }, sound: "on", whole: 3)],
    ))"#;
    let read = load(&[Pack {
        manifest: ENGINE,
        sounds: &[("on.ron", PLAIN), ("off.ron", PLAIN)],
        blocks: &[("lamp.ron", look)],
        ..Pack::default()
    }])
    .unwrap();
    let state = |lit: &str| -> BlockId {
        let mut ids = registry.ids();
        ids.find(|&id| {
            let key = registry.state_key(id);
            key.is_some_and(|key| key.contains(&format!("lit={lit}")))
        })
        .unwrap()
    };
    let (off, on) = (state("false"), state("true"));
    let voices = read.voices(&registry);
    assert_eq!(voices.keys().copied().collect::<Vec<_>>(), [on]);
    assert_eq!(voices[&on][0].how, Sounding::GoesOn { whole: 3.0 });
    let change = |was, now| names(read.of_change(&registry, was, now));
    assert_eq!(change(off, on), ["mossholm:on"]);
    assert_eq!(change(on, off), ["mossholm:off"]);
    assert!(change(on, on).is_empty());
    // Another block that comes there is placed, not changed.
    let plain = registry.id_of("mossholm:plain").unwrap();
    assert!(change(plain, on).is_empty());
}

#[test]
fn an_ambience_comes_and_goes() {
    let span = Band {
        least: Some(10.0),
        most: Some(20.0),
        fade: 4.0,
    };
    assert_eq!(
        [5.0, 8.0, 10.0, 15.0, 21.0, 30.0].map(|value| span.share(value)),
        [0.0, 0.5, 1.0, 1.0, 0.75, 0.0]
    );
    let file = r#"(sound: "one", hours: (20, 5), hours_fade: 1)"#;
    let read = load(&[Pack {
        ambiences: &[("night.ron", file)],
        ..a(&[("one.ron", PLAIN)])
    }])
    .unwrap();
    let night = &read.ambiences["a:night"];
    assert_eq!(
        [12.0, 19.5, 20.0, 0.0, 5.0, 5.75].map(|hour| night.at_hour(hour)),
        [0.0, 0.5, 1.0, 1.0, 1.0, 0.25]
    );
}

/// The shipped packs: every file holds, each recording is there and small enough to be sent, none is
/// left that nothing plays, and every block looks like one of its kinds.
#[test]
fn the_shipped_packs_hold() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let packs = ["mossholm", "mossholm_survival"];
    let folder = |pack: &str, folder: &str| -> Vec<(String, String)> {
        let path = content.join(pack).join(folder);
        let mut files: Vec<(String, String)> = std::fs::read_dir(&path)
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file())
            .map(|path| {
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                (name, std::fs::read_to_string(&path).unwrap())
            })
            .collect();
        files.sort();
        files
    };
    let read: Vec<_> = packs
        .iter()
        .map(|pack| {
            let manifest = std::fs::read_to_string(content.join(pack).join("pack.ron")).unwrap();
            let manifest = parse_manifest(&manifest).unwrap();
            let folders = ["sounds", "sound_sets", "ambiences", "blocks"]
                .map(|name| folder(pack, &format!("assets/{name}")));
            (manifest, folders)
        })
        .collect();
    let packs: Vec<_> = read
        .iter()
        .map(|(manifest, [sounds, sets, ambiences, blocks])| SoundPack {
            dir: &manifest.id,
            manifest,
            sounds,
            sets,
            ambiences,
            block_looks: blocks,
        })
        .collect();
    let sounds = load_sounds(&packs).unwrap_or_else(|error| panic!("{error}"));
    let mut there = BTreeMap::new();
    for (manifest, _) in &read {
        for file in std::fs::read_dir(content.join(&manifest.id).join(RECORDINGS)).unwrap() {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            let name = name.strip_suffix(".ogg").unwrap().to_owned();
            there.insert(
                format!("{}:{name}", manifest.id),
                file.metadata().unwrap().len(),
            );
        }
    }
    let played = sounds.recordings();
    for name in &played {
        let bytes = there.get(*name);
        let bytes = bytes.unwrap_or_else(|| panic!("no recording `{name}`"));
        assert!(
            *bytes <= MAX_RECORDING_BYTES as u64,
            "{name}: {bytes} bytes"
        );
    }
    let silent: Vec<_> = (there.keys())
        .filter(|name| !played.contains(name.as_str()))
        .collect();
    assert!(silent.is_empty(), "played by nothing: {silent:?}");
    let (_, [.., blocks]) = &read[1];
    let of_no_kind: Vec<_> = blocks
        .iter()
        .map(|(file, _)| file.trim_end_matches(".ron"))
        .filter(|name| {
            let own = sounds.blocks.get(&format!("mossholm_survival:{name}"));
            own.is_none_or(|own| own.set.is_none())
        })
        .collect();
    assert!(of_no_kind.is_empty(), "{of_no_kind:?}");
}

/// What the content report says of these packs, when the pack `a` has this language file.
fn notes(packs: &[Pack<'_>], language: (&str, &str)) -> Vec<String> {
    let source = LanguageSource {
        dir: "a",
        pack: "a",
        files: &[language],
    };
    let (files, errors) = parse_languages(&[source]);
    assert!(errors.is_empty(), "{errors:?}");
    load(packs).unwrap().notes(&Languages::merge(&files))
}

/// `old`, and the pack `b` that has `sounds` over it.
fn over<'a>(old: Pack<'a>, sounds: Files<'a>) -> [Pack<'a>; 2] {
    let other = Pack {
        manifest: B,
        sounds,
        ..Pack::default()
    };
    [old, other]
}

/// A siren that another pack replaces without its words: both are named, and so is the language that lacks a text.
#[test]
fn a_warning_that_loses_its_words_is_told() {
    let siren = r#"(files: ["x"], warns: true, says: "a.heard.siren")"#;
    let words = r#"(texts: { "a.heard.siren": "A siren" })"#;
    let english = ("en.ron", words);
    let files = [("siren.ron", siren)];
    let old = a(&files);
    assert!(notes(&[old], english).is_empty());
    assert_eq!(
        notes(&[old], ("fr.ron", words)),
        ["sound `a:siren` says `a.heard.siren`, which has no text in en: the key is shown"]
    );

    let mute = [("own.ron", r#"(files: ["x"], replaces: "a:siren")"#)];
    assert_eq!(
        notes(&over(old, &mute), english),
        [
            "sound `b:own` takes the place of `a:siren` without its `warns`: no room is kept for it any more, nor its `says`: `a.heard.siren` is no longer written"
        ]
    );
    let silent = [(
        "own.ron",
        r#"(files: ["x"], warns: true, replaces: "a:siren")"#,
    )];
    let told = notes(&over(old, &silent), english);
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(
        told[0],
        "sound `b:own` warns and `says` nothing: who does not hear it is not told"
    );

    // The words of the other pack do as well: several sounds may share them.
    let same = [(
        "own.ron",
        r#"(files: ["x"], warns: true, says: "a.heard.siren", replaces: "a:siren")"#,
    )];
    assert!(notes(&over(old, &same), english).is_empty());
}
