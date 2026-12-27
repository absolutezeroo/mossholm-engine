//! The `cooldown` section: alone or with a group, told to clients, and every wrong one with its file.

use super::consumed::{problems, with_items};
use super::*;

#[test]
fn an_item_waits_alone_or_with_its_group() {
    let loaded = with_items(&[
        ("bell.ron", "(cooldown: (lasts_s: 0.05))"),
        (
            "horn.ron",
            r#"(cooldown: (lasts_s: 30, group: "mymod:horns"))"#,
        ),
        ("stick.ron", "()"),
    ])
    .unwrap();
    let waits = |name: &str| {
        let item = loaded.items.get(loaded.items.id_of(name).unwrap()).unwrap();
        (item.cooldown.as_ref()).map(|cooldown| (cooldown.lasts_ms, cooldown.group.as_str()))
    };
    assert_eq!(waits("mymod:bell"), Some((50, "mymod:bell")));
    assert_eq!(waits("mymod:horn"), Some((30_000, "mymod:horns")));
    assert_eq!(waits("mymod:stick"), None);

    let snapshot = |items: &ItemRegistry| {
        crate::snapshot::build_snapshot(
            &loaded.registry,
            items,
            &loaded.bodies,
            &loaded.screens,
            &loaded.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
        .unwrap()
    };
    let built = snapshot(&loaded.items);
    let read = crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed);
    assert_eq!(read.unwrap().items(), &loaded.items);
}

#[test]
fn a_wrong_cooldown_is_told_with_its_file() {
    let wrong = [
        ("(cooldown: (lasts_s: 0.04))", "0.05 to 3600"),
        ("(cooldown: (lasts_s: 3601))", "0.05 to 3600"),
        ("(cooldown: (lasts_s: -1))", "0.05 to 3600"),
        (
            r#"(cooldown: (lasts_s: 1, group: "horns"))"#,
            "no name of a group",
        ),
    ];
    for (file, said) in wrong {
        let told = problems(&[("horn.ron", file)]);
        assert!(told.contains("horn.ron") && told.contains(said), "{told}");
    }
    let places = load(
        &[("floor.ron", PLAIN)],
        &[("floor.ron", "(cooldown: (lasts_s: 1))")],
    );
    let told = format!("{:?}", places.err().unwrap());
    assert!(told.contains("waits for nothing"), "{told}");
}
