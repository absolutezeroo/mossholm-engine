use super::*;
use crate::pack::parse_manifest;

const ONE: &str = r#"(id: "mymod", version: "0.1.0", api_version: 1)"#;
const OTHER: &str = r#"(id: "another", version: "0.1.0", api_version: 1)"#;

/// The slots of packs given as their manifest and files, or every error, one a line.
fn load(packs: &[(&str, &[(&str, &str)])]) -> Result<WornSlots, String> {
    let manifests: Vec<PackManifest> = (packs.iter())
        .map(|(manifest, _)| parse_manifest(manifest).unwrap())
        .collect();
    let sources: Vec<WornSlotSource<'_, &str>> = (packs.iter().zip(&manifests))
        .map(|(&(_, files), manifest)| WornSlotSource {
            dir: "content/mymod",
            manifest,
            files,
        })
        .collect();
    load_worn_slots(&sources).map_err(|error| match error {
        LoadError::Invalid(errors) => errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
        other => panic!("{other:?}"),
    })
}

#[test]
fn slots_are_numbered_by_order_then_by_name_whatever_pack_has_them() {
    let slots = load(&[
        (
            ONE,
            &[
                ("ring.ron", "(order: 5, count: 2)"),
                ("back.ron", "(order: -1)"),
                ("belt.ron", "()"),
            ],
        ),
        (OTHER, &[("belt.ron", "()")]),
    ])
    .unwrap();
    assert_eq!(slots.count(), 5);
    assert_eq!(slots.get("mymod:back"), Some(0..1));
    assert_eq!(slots.get("another:belt"), Some(1..2));
    assert_eq!(slots.get("mymod:belt"), Some(2..3));
    assert_eq!(slots.get("mymod:ring"), Some(3..5));
    assert_eq!(slots.get("mymod:nose"), None);
    let names: Vec<Option<&str>> = (3..6).map(|number| slots.name_of(number)).collect();
    assert_eq!(names, [Some("mymod:ring"), Some("mymod:ring"), None]);
}

#[test]
fn packs_without_slots_have_none() {
    assert_eq!(load(&[(ONE, &[])]), Ok(WornSlots::default()));
}

#[test]
fn every_wrong_file_is_told() {
    let wrong = load(&[(
        ONE,
        &[
            ("a.ron", "(count: 0)"),
            ("b.ron", "(count: 9)"),
            ("c.ron", "(accepts: 1)"),
            ("Bad.ron", "()"),
        ],
    )])
    .unwrap_err();
    for told in [
        "content/mymod/player/worn_slots/a.ron: a `count` of 0, expected 1 to 8",
        "content/mymod/player/worn_slots/b.ron: a `count` of 9, expected 1 to 8",
        "content/mymod/player/worn_slots/c.ron",
        "Bad.ron",
    ] {
        assert!(wrong.contains(told), "{told} is not in:\n{wrong}");
    }
}

#[test]
fn there_are_so_many_slots_at_most_in_all() {
    let eights: Vec<(String, &str)> = (0..5)
        .map(|n| (format!("slot_{n}.ron"), "(count: 8)"))
        .collect();
    let files: Vec<(&str, &str)> = (eights.iter())
        .map(|(name, text)| (name.as_str(), *text))
        .collect();
    assert_eq!(load(&[(ONE, &files[..4])]).unwrap().count(), MAX_WORN_SLOTS);
    let wrong = load(&[(ONE, &files)]).unwrap_err();
    assert!(
        wrong.contains("40 slots to wear things in, at most 32"),
        "{wrong}"
    );
}

/// The numbers each group of a screen `mymod:own` shows, or what is wrong with it. Each has the name of its slot.
fn shown(groups: &str, slots: &WornSlots) -> Result<Vec<(u16, Vec<u16>)>, String> {
    let screen: ScreenDef = ron::from_str(&format!("(slots: [{groups}])")).unwrap();
    let mut screens = ScreenDefs::new([("mymod:own".to_owned(), screen)].into());
    let manifests = [parse_manifest(ONE).unwrap()];
    match settle_screens(&mut screens, slots, &manifests) {
        Ok(()) => {
            let (_, screen) = screens.get(0).unwrap();
            let groups = screen.slots.iter();
            Ok(groups
                .map(|group| {
                    let numbers = group.worn.iter().map(|place| {
                        assert_eq!(slots.name_of(place.number), Some(place.slot.as_str()));
                        place.number
                    });
                    (group.count, numbers.collect())
                })
                .collect())
        }
        Err(LoadError::Invalid(errors)) => Err(errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")),
        Err(other) => panic!("{other:?}"),
    }
}

fn three() -> WornSlots {
    let files = [
        ("one.ron", "(order: 1)"),
        ("three.ron", "(order: 3)"),
        ("two.ron", "(order: 2, count: 2)"),
    ];
    load(&[(ONE, &files)]).unwrap()
}

#[test]
fn a_group_shows_the_slots_it_names_and_another_all_the_rest() {
    let groups = r#"(name: "rest", from: Worn), (name: "bag", count: 9),
        (name: "some", from: Worn, slots: ["mymod:three", "mymod:one"])"#;
    assert_eq!(
        shown(groups, &three()),
        Ok(vec![(2, vec![1, 2]), (9, vec![]), (2, vec![3, 0])])
    );
    // Nothing to wear anywhere: the group is there, and empty.
    assert_eq!(
        shown(r#"(name: "rest", from: Worn)"#, &WornSlots::default()),
        Ok(vec![(0, vec![])])
    );
}

#[test]
fn a_group_that_shows_what_is_not_or_is_shown_is_refused() {
    let gone = shown(
        r#"(name: "a", from: Worn, slots: ["mymod:nose"])"#,
        &three(),
    );
    assert!(gone.unwrap_err().contains("no loaded pack has the slot"));
    let twice = r#"(name: "a", from: Worn, slots: ["mymod:one"]),
        (name: "b", from: Worn, slots: ["mymod:one"])"#;
    assert!(shown(twice, &three()).unwrap_err().contains("shown twice"));
    let rests = r#"(name: "a", from: Worn), (name: "b", from: Worn)"#;
    assert!(shown(rests, &three()).unwrap_err().contains("one group"));
    // Of a pack this one does not depend on.
    let other = load(&[(OTHER, &[("belt.ron", "()")])]).unwrap();
    let stranger = shown(
        r#"(name: "a", from: Worn, slots: ["another:belt"])"#,
        &other,
    );
    assert!(stranger.is_err());
}

/// Each item its numbers, and one whose slot no pack has is told by its file.
#[test]
fn each_item_is_worn_where_its_slot_is() {
    use crate::blocks::{PackSource, load_packs};
    use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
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
        dir: "content/mymod",
        manifest: r#"(id: "mymod", version: "0.1.0", api_version: 1,
            depends: [(id: "mossholm", version: "*")])"#,
        block_files: &[],
        item_files: &[
            ("wrap.ron", r#"(worn: (slot: "mymod:two"))"#),
            ("stick.ron", "()"),
        ],
        ..engine
    };
    let mut loaded = load_packs(&[engine, pack]).unwrap();
    settle(&mut loaded, &three()).unwrap();
    assert_eq!(loaded.rules.held.places_of("mymod:wrap"), Some(1..3));
    assert_eq!(loaded.rules.held.places_of("mymod:stick"), None);

    let Err(LoadError::Invalid(errors)) = settle(&mut loaded, &WornSlots::default()) else {
        panic!("a slot that no pack has");
    };
    let told: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("mymod/items/wrap.ron"), "{}", told[0]);
    assert!(
        told[0].contains("no loaded pack has the slot `mymod:two`"),
        "{}",
        told[0]
    );
}

/// What a hostile server may send in a screen, which the client checks by the same rules as a file.
#[test]
fn what_a_snapshot_says_of_the_slots_shown_is_checked() {
    let refused = |count: u16, places: &[(u16, &str)]| {
        let mut screen: ScreenDef =
            ron::from_str(r#"(slots: [(name: "worn", from: Worn)])"#).unwrap();
        let group = screen.slots.first_mut().unwrap();
        group.count = count;
        group.worn = (places.iter())
            .map(|&(number, slot)| WornPlace {
                number,
                slot: slot.to_owned(),
            })
            .collect();
        let mut errors = Vec::new();
        crate::screens::check_definition("snapshot", &screen, &mut errors);
        !errors.is_empty()
    };
    let last = MAX_WORN_SLOTS - 1;
    assert!(!refused(2, &[(0, "a:head"), (last, "a:finger")]));
    assert!(refused(1, &[(0, "a:head"), (1, "a:finger")]));
    assert!(refused(2, &[(1, "a:head"), (1, "a:finger")]));
    assert!(refused(1, &[(last + 1, "a:head")]));
    assert!(refused(1, &[(0, "head")]));
    assert!(refused(1, &[(0, "a:Head")]));
}
