//! Which sections an item is said to have: those its file writes, whoever wrote them.

use super::*;

#[test]
fn the_sections_of_an_item_are_those_its_file_says() {
    let loaded = load(
        &[("floor.ron", PLAIN), ("wall.ron", PLAIN)],
        &[
            (
                "saw.ron",
                r#"(durability: (max: 3), tool: (class: "mymod:cut", tier: 1, speed: 200))"#,
            ),
            ("stick.ron", "()"),
            ("wall.ron", "(stack: (max: 4), spares_blocks: false)"),
        ],
    )
    .unwrap();
    let said = &loaded.rules.item_sections;
    assert_eq!(said.of("mymod:saw"), ["durability", "tool"]);
    assert_eq!(said.of("mymod:wall"), ["stack"]);
    // Nothing in its file, no file at all, no item.
    for name in ["mymod:stick", "mymod:floor", "mymod:none"] {
        assert!(said.of(name).is_empty(), "{name}");
    }
    assert!(!said.is_changed_by("mymod:saw", "mymod"));
}
