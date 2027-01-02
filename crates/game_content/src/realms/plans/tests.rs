//! What a plan may draw, and every way it is refused.

use super::*;
use crate::test_support::shipped_registry;

fn read(keys: &str, rooms: &str, lays: &str) -> Result<RealmPlan, Vec<String>> {
    let text = format!("(keys: {{{keys}}}, rooms: {{{rooms}}}, lays: [{lays}])");
    RealmPlan::read(&text, &shipped_registry())
}

const STONE: &str = r#""S": "mossholm_survival:stone","#;
const HALL: &str = r#""hall": [["SS ", "S. "], [" S ", "   "]],"#;
const LAID: &str = r#"(room: "hall", at: (-2, 64, 5))"#;

/// A letter is a cell: the rows go from north to south, the letters from west to east, the layers up.
#[test]
fn a_room_is_as_it_is_drawn() {
    let plan = read(STONE, HALL, LAID).unwrap();
    let registry = shipped_registry();
    let stone = registry.id_of("mossholm_survival:stone");
    let [hall] = &*plan.rooms else {
        panic!("{:?}", plan.rooms);
    };
    assert_eq!(hall.size, [3, 2, 2]);
    let at = |cell| {
        hall.get(cell)
            .map(|number| plan.palette[usize::from(number)])
    };
    for (cell, there) in [
        ([0, 0, 0], stone),
        ([1, 0, 0], stone),
        ([2, 0, 0], Some(BlockId::AIR)),
        ([0, 0, 1], stone),
        ([1, 0, 1], None),
        ([0, 1, 0], Some(BlockId::AIR)),
        ([1, 1, 0], stone),
    ] {
        assert_eq!(at(cell), Some(there), "{cell:?}");
    }
    for past in [[3, 0, 0], [0, 2, 0], [0, 0, 2], [-1, 0, 0]] {
        assert_eq!(hall.get(past), None, "{past:?}");
    }
    assert_eq!(&*plan.lays, [(0, BlockPos::new(-2, 64, 5))]);
}

/// A state is written by what differs from the one a block is placed in.
#[test]
fn a_letter_says_what_differs_from_the_usual_state() {
    let registry = shipped_registry();
    let door = |state: &str| block_named(&registry, &format!("mossholm_survival:oak_door{state}"));
    let usual = door("").unwrap();
    assert_eq!(registry.part_of(usual), Some(0));
    assert_eq!(door("[part=1]").ok(), registry.as_part(usual, 1));
    let whole = registry
        .state_key(door("[part=1,open=true]").unwrap())
        .unwrap();
    assert!(whole.contains("open=true,part=1,powered=false"), "{whole}");
    for (wrong, why) in [
        ("[part=7]", "`part` has no value `7`"),
        ("[half=lower]", "no property `half`"),
        ("[part=1", "no block"),
        ("[]", "no block"),
    ] {
        let said = door(wrong).unwrap_err();
        assert!(said.contains(why), "{wrong}: {said}");
    }
}

/// Half a block of several cells would go as soon as something beside it changes: a room is laid over all of it, or none.
#[test]
fn a_room_is_laid_over_a_whole_block() {
    let registry = shipped_registry();
    let read = |lays: &str| {
        let text = format!(
            r#"(keys: {{ "S": "mossholm_survival:stone", "d": "mossholm_survival:oak_door",
                "D": "mossholm_survival:oak_door[part=1]" }},
            rooms: {{ "way": [["d"], ["D"]], "one": [["S"]], "two": [["S"], ["S"]] }},
            lays: [(room: "one", at: (9, 64, 9)), (room: "two", at: (8, 64, 8)), {lays}])"#
        );
        RealmPlan::read(&text, &registry)
    };
    let way = r#"(room: "way", at: (0, 64, 0))"#;
    read(way).unwrap();
    read(&format!(r#"{way}, (room: "two", at: (0, 64, 0))"#)).unwrap();
    read(&format!(r#"(room: "one", at: (0, 65, 0)), {way}"#)).unwrap();
    read(&format!("{way}, {way}")).unwrap();
    for half in [64, 65] {
        let wrong = read(&format!(r#"{way}, (room: "one", at: (0, {half}, 0))"#)).unwrap_err();
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert!(wrong[0].contains("covers a part of its"), "{wrong:?}");
    }
}

/// Of two that say otherwise, none is taken without a word.
#[test]
fn a_letter_or_a_room_is_written_once() {
    let registry = shipped_registry();
    for text in [
        r#"(keys: { "S": "mossholm_survival:stone", "S": "mossholm_survival:dirt" },
            rooms: { "a": [["S"]] }, lays: [(room: "a", at: (0, 64, 0))])"#,
        r#"(keys: { "S": "mossholm_survival:stone" },
            rooms: { "a": [["S"]], "a": [["SS"]] }, lays: [(room: "a", at: (0, 64, 0))])"#,
    ] {
        let wrong = RealmPlan::read(text, &registry).unwrap_err();
        assert!(wrong[0].contains("is written twice"), "{wrong:?}");
    }
}

#[test]
fn what_cannot_be_laid_is_refused() {
    for (keys, rooms, lays, why) in [
        (
            r#""S": "mymod:gone","#,
            HALL,
            LAID,
            "`keys`, `S`: no block `mymod:gone`",
        ),
        (
            r#""S": "mossholm_survival:water","#,
            HALL,
            LAID,
            "`mossholm_survival:water` is a fluid",
        ),
        (
            r#""SS": "mossholm_survival:stone","#,
            HALL,
            LAID,
            "`keys`: `SS` is not one character",
        ),
        (
            r#"".": "mossholm_survival:stone","#,
            HALL,
            LAID,
            "`keys`: `.` has its meaning already",
        ),
        (
            "",
            HALL,
            LAID,
            "`hall`: it has a `S`, which `keys` does not explain",
        ),
        (
            r#""S": "mossholm_survival:stone", "T": "mossholm_survival:stone","#,
            HALL,
            LAID,
            "`keys`: no room has a `T`",
        ),
        (STONE, "", LAID, "`rooms`: expected 1 to 64"),
        (STONE, HALL, "", "`lays`: expected 1 to 256"),
        (
            STONE,
            HALL,
            r#"(room: "hole", at: (0, 0, 0))"#,
            "`lays`: no room `hole`",
        ),
        (
            STONE,
            HALL,
            r#"(room: "hole", at: (0, 0, 0))"#,
            "`hall` is laid nowhere",
        ),
        (
            STONE,
            r#""hall": [["SS"], ["S"]],"#,
            LAID,
            "`hall`: layer 2, row 1: 1 letters, and the first row has 2",
        ),
        (
            STONE,
            r#""hall": [["S"], ["S", "S"]],"#,
            LAID,
            "`hall`: layer 2 has 2 rows, and the first one 1",
        ),
        (
            STONE,
            r#""hall": [],"#,
            LAID,
            "`hall`: 0 layers, from 1 to 64",
        ),
        (
            STONE,
            r#""hall": [[""]],"#,
            LAID,
            "`hall`: 0 letters in a row, from 1 to 64",
        ),
        (
            STONE,
            HALL,
            r#"(room: "hall", at: (0, 2147483647, 0))"#,
            "`lays`: the room at (0, 2147483647, 0) goes past the edge of the world",
        ),
    ] {
        let wrong = read(keys, rooms, lays).unwrap_err();
        assert!(
            wrong.iter().any(|one| one.contains(why)),
            "{why}: {wrong:?}"
        );
    }
    let long = format!(r#""hall": [["{}"]],"#, "S".repeat(65));
    let wrong = read(STONE, &long, LAID).unwrap_err();
    assert!(
        wrong.iter().any(|one| one.contains("65 letters in a row")),
        "{wrong:?}"
    );
}

/// A door is drawn with both its halves, the same way round.
#[test]
fn a_block_of_several_cells_is_drawn_whole() {
    let keys = r#""d": "mossholm_survival:oak_door[facing=east]",
                  "D": "mossholm_survival:oak_door[facing=east,part=1]","#;
    let door = |rooms: &str| read(keys, rooms, r#"(room: "door", at: (0, 64, 0))"#);
    assert!(door(r#""door": [["d"], ["D"]],"#).is_ok());
    for alone in [r#""door": [["D"], ["d"]],"#, r#""door": [["dD"]],"#] {
        let wrong = door(alone).unwrap_err();
        // Once for each of its cells, whatever the number of doors.
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        assert!(wrong[0].contains("is a part of a block"), "{wrong:?}");
    }
    let other_way = keys.replace("facing=east,part", "facing=west,part");
    let wrong = read(
        &other_way,
        r#""door": [["d"], ["D"]],"#,
        r#"(room: "door", at: (0, 64, 0))"#,
    );
    assert_eq!(wrong.unwrap_err().len(), 2);
}

/// The example of its documentation is one.
#[test]
fn the_documented_plan_is_laid() {
    let of_mod = [
        ("mymod:bricks", "mossholm_survival:stone"),
        ("mymod:idol[facing=south]", "mossholm_survival:stone"),
    ];
    let source = include_str!("../plans.rs");
    let text: String = (source.lines())
        .skip_while(|line| *line != "/// ```ron")
        .skip(1)
        .take_while(|line| *line != "/// ```")
        .map(|line| format!("{}\n", line.trim_start_matches("///")))
        .collect();
    let text = of_mod
        .iter()
        .fold(text, |text, (theirs, ours)| text.replace(theirs, ours));
    let plan = RealmPlan::read(&text, &shipped_registry()).unwrap();
    assert_eq!((plan.rooms.len(), plan.lays.len()), (2, 3));
}
