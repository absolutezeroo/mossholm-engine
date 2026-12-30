use game_content::screens::ScreenDef;
use game_protocol::{RowNumber, RowsBytes};
use game_script::{
    ListsAllowCommand, ListsCreateCommand, ListsDropCommand, ListsForbidCommand,
    ListsRemoveCommand, ListsSetCommand, stored_value,
};

use super::*;

const COINS: ItemTypeId = ItemTypeId(7);

fn item(name: &str) -> Option<ItemTypeId> {
    (name == "ns:coin").then_some(COINS)
}

/// A screen, `ns:market`, with a list that has a column of each kind.
fn screens() -> ScreenDefs {
    let column = |name: &str, kind| ValueDef {
        name: name.to_owned(),
        kind,
    };
    let list = ListDef {
        name: "offers".to_owned(),
        columns: vec![
            column("ware", ValueKind::Item),
            column("price", ValueKind::Number { min: 0, max: 99 }),
            column("ready", ValueKind::Flag),
            column("by", ValueKind::Text { max_length: 4 }),
        ],
        reasons: vec!["late".to_owned(), "sold_out".to_owned()],
        search: Vec::new(),
        orders: Vec::new(),
    };
    let screen = ScreenDef {
        lists: vec![list],
        ..ScreenDef::default()
    };
    ScreenDefs::new([("ns:market".to_owned(), screen)].into())
}

fn text(text: &str) -> ScriptParam {
    ScriptParam::Text(text.to_owned())
}

/// What to put in place of the fields of a sound row.
type With<'a> = &'a [(&'a str, Option<ScriptParam>)];

/// A sound row, with these fields in place of its own; none for `None`.
fn row(with: With<'_>) -> RowFields {
    let own = [
        ("id", text("bread")),
        ("ware", text("ns:coin")),
        ("price", ScriptParam::Int(3)),
        ("ready", ScriptParam::Bool(true)),
        ("by", text("\u{e9}t\u{e9}s")),
    ];
    let mut fields: RowFields = own.map(|(name, value)| (name.to_owned(), value)).into();
    for (name, value) in with {
        match value {
            Some(value) => fields.insert((*name).to_owned(), value.clone()),
            None => fields.remove(*name),
        };
    }
    fields
}

fn create(source: &str, list: &str, players: Option<Vec<u32>>) -> Command {
    Command::ListsCreate(ListsCreateCommand {
        source: source.to_owned(),
        screen: "ns:market".to_owned(),
        list: list.to_owned(),
        players,
    })
}

fn set(rows: Vec<RowFields>) -> Command {
    let rows = rows.into_iter().map(ScriptParam::Map).collect();
    Command::ListsSet(ListsSetCommand {
        source: "wares".to_owned(),
        rows: stored_value(&ScriptParam::List(rows)),
    })
}

struct Server {
    defs: ScreenDefs,
    lists: Lists,
}

impl Server {
    /// With the source `wares` of the pack `ns`, for everyone.
    fn new() -> Self {
        let mut server = Self {
            defs: screens(),
            lists: Lists::default(),
        };
        let made = server.ask(&create("wares", "offers", None));
        assert_eq!(made, Ok(()));
        server
    }

    fn ask(&mut self, command: &Command) -> Result<(), String> {
        self.ask_of("ns", command)
    }

    fn ask_of(&mut self, pack: &str, command: &Command) -> Result<(), String> {
        ask(command, pack, (&self.defs, &mut self.lists), item)
    }

    /// What one who opens the source of that name of `ns` is told of it, if it is for them.
    fn reads(&mut self, name: &str, who: u32) -> Option<Vec<RowSays>> {
        let who = PlayerId::new(who).expect("not 0");
        let mut looking = self.lists.show(("ns", name), (0, 0), who).ok()?;
        let mut rows = RowsBytes::default();
        let mut looks = [(4_800, &mut looking)];
        self.lists.deliver(&mut looks, 64 * 1024, |_, told| {
            for (number, says) in told.rows {
                assert!(rows.push(RowNumber(number), says));
            }
        });
        let rows = rows.read().expect("rows");
        Some(rows.into_iter().map(|row| row.says).collect())
    }
}

#[test]
fn a_row_is_written_by_the_names_of_the_file() {
    let mut server = Server::new();
    let other = row(&[
        ("id", Some(text("salt"))),
        ("refused", Some(text("sold_out"))),
        ("ware", None),
    ]);
    // As `left == 0 and "sold_out"` says it.
    let first = row(&[("refused", Some(ScriptParam::Bool(false)))]);
    assert_eq!(server.ask(&set(vec![first, other])), Ok(()));
    let read = server.reads("wares", 1).expect("for everyone");
    let [bread, salt] = read.as_slice() else {
        panic!("{read:?}");
    };
    let columns = |ware| {
        [
            ScreenValue::Item(ware),
            ScreenValue::Number(3),
            ScreenValue::Flag(true),
            ScreenValue::Text(BoundedText::new("\u{e9}t\u{e9}s").expect("short")),
        ]
    };
    let one = std::num::NonZeroU16::MIN;
    assert_eq!(bread.refused, None);
    assert_eq!(bread.columns.as_slice(), columns(Some((COINS, one))));
    assert_eq!(salt.refused, Some(1), "the place of the reason");
    assert_eq!(salt.columns.as_slice(), columns(None));
}

/// A sound row goes with each: nothing of what was asked is done, and the script reads what is wrong.
#[test]
fn rows_are_set_all_or_none() {
    let mut server = Server::new();
    let long = "x".repeat(MAX_ID_BYTES + 1);
    let column = "c".repeat(5_000);
    let wrong: [(With<'_>, &str); 16] = [
        (&[("id", None)], "`id`"),
        (&[("id", Some(text("")))], "`id`"),
        (&[("id", Some(text(&long)))], "`id`"),
        (&[("id", Some(ScriptParam::Int(4)))], "`id`"),
        (&[("id", Some(text("salt")))], "twice"),
        (&[("refused", Some(text("dear")))], "no reason"),
        (&[("refused", Some(ScriptParam::Bool(true)))], "`refused`"),
        (&[(column.as_str(), Some(ScriptParam::Int(1)))], "no column"),
        (&[("price", None)], "no `price`"),
        (&[("price", Some(ScriptParam::Int(100)))], "`price`"),
        (
            &[("price", Some(ScriptParam::Int(3_000_000_000)))],
            "`price`",
        ),
        // Not even a number that is read.
        (&[("price", Some(ScriptParam::Int(i64::MIN)))], "\"price\""),
        (&[("price", Some(text("3")))], "`price`"),
        (&[("ready", Some(ScriptParam::Int(1)))], "`ready`"),
        (&[("by", Some(text("five!")))], "`by`"),
        (&[("ware", Some(text("ns:gone")))], "`ware`"),
    ];
    for (with, says) in wrong {
        let sound = row(&[("id", Some(text("salt")))]);
        let why = server.ask(&set(vec![sound, row(with)]));
        let why = why.expect_err(says);
        assert!(why.contains(says), "{why}");
        assert!(why.len() < 400, "a script's words are cut: {}", why.len());
        assert_eq!(server.reads("wares", 1), Some(Vec::new()), "{says}");
    }
    let no_rows = Command::ListsSet(ListsSetCommand {
        source: "wares".to_owned(),
        rows: vec![1, 5, 0xff],
    });
    assert!(server.ask(&no_rows).is_err());
}

/// A pack's sources are its own, and one for some players is for them alone.
#[test]
fn a_source_is_of_its_pack_and_for_whom_it_says() {
    let mut server = Server::new();
    assert!(server.ask_of("other", &set(vec![row(&[])])).is_err());
    let drop = |source: &str| {
        Command::ListsDrop(ListsDropCommand {
            source: source.to_owned(),
        })
    };
    assert!(server.ask_of("other", &drop("wares")).is_err());
    assert!(server.ask(&create("lost", "wares", None)).is_err());
    assert!(
        server
            .ask(&create("lost", "offers", Some(vec![1, 0])))
            .is_err()
    );

    assert_eq!(server.ask(&create("mine", "offers", Some(vec![1]))), Ok(()));
    assert_eq!(
        server.ask(&create("none", "offers", Some(Vec::new()))),
        Ok(())
    );
    let sees = |server: &mut Server| {
        [("mine", 1), ("mine", 2), ("none", 1)].map(|(name, who)| server.reads(name, who).is_some())
    };
    assert_eq!(sees(&mut server), [true, false, false]);
    let source = "mine".to_owned();
    let allow = Command::ListsAllow(ListsAllowCommand { source, player: 2 });
    assert_eq!(server.ask(&allow), Ok(()));
    let source = "mine".to_owned();
    let forbid = Command::ListsForbid(ListsForbidCommand { source, player: 1 });
    assert_eq!(server.ask(&forbid), Ok(()));
    assert_eq!(sees(&mut server), [false, true, false]);
    let source = "wares".to_owned();
    let allow = Command::ListsAllow(ListsAllowCommand { source, player: 2 });
    assert!(server.ask(&allow).is_err(), "it is for everyone");

    assert_eq!(server.ask(&set(vec![row(&[])])), Ok(()));
    let remove = Command::ListsRemove(ListsRemoveCommand {
        source: "wares".to_owned(),
        ids: vec!["gone".to_owned(), "bread".to_owned()],
    });
    assert_eq!(server.ask(&remove), Ok(()));
    assert_eq!(server.reads("wares", 1), Some(Vec::new()));
    assert_eq!(server.ask(&drop("wares")), Ok(()));
    assert!(server.ask(&drop("wares")).is_err());
    assert_eq!(server.reads("wares", 1), None);
}
