//! Wire format tests of inventories and screens (protocol v22, ADR 0025 and 0071): the client's
//! `ClientIntent::Slot`, `OpenInventory`, `ScreenAction`, `CloseScreen`, `ScreenInput` and `ScreenConfirm`, and
//! the server's `UiToClient`. Round trip, golden bytes, maximum size, rejection.

#[path = "support/wire.rs"]
mod wire;

use std::num::NonZeroU16;

use game_protocol::{
    BoundedList, BoundedText, ClientIntent, Container, Improved, InputAnswer, InputValue, ItemId,
    LABEL_BAR_FULL, Label, LabelLine, ListExtent, ListRow, MAX_GONE_ROWS, MAX_IMPROVED,
    MAX_LABEL_ARG_BYTES, MAX_LABEL_ARGS, MAX_LABEL_LINE_BYTES, MAX_LABEL_LINES,
    MAX_ROW_NUMBER_BYTES, MAX_ROW_VALUES, MAX_ROWS_BYTES, MAX_SCREEN_VALUE_BYTES, MAX_SLOT_CHANGES,
    MAX_SPLIT_SLOTS, RecipeStop, RowNumber, RowSays, RowsBytes, RowsUnreadable, ScreenValue, Seen,
    SlotAction, SlotChange, SlotRef, UiToClient, WireStack,
};
use game_voxel::ItemTypeId;
use proptest::prelude::*;
use wire::{encode, hex};

/// Largest `SlotRef`: container variant (1) + session (3) + slot (3).
const MAX_SLOT_REF_SIZE: usize = 1 + 3 + 3;
/// Largest `Seen`: its slot + item (10) + count (3) + revision (5).
const MAX_SEEN_SIZE: usize = MAX_SLOT_REF_SIZE + 10 + 3 + 5;
/// Largest `ClientIntent::Slot`, a split: variant (1) + action (1) + seen + count of slots (1)
/// + the slots.
const MAX_SPLIT_SIZE: usize = 1 + 1 + MAX_SEEN_SIZE + 1 + MAX_SPLIT_SLOTS * MAX_SLOT_REF_SIZE;
/// Largest `SlotChange`: slot (3) + present (1) + type (3) + item (10) + count (3) + wear (3) +
/// mark (5).
const MAX_SLOT_CHANGE_SIZE: usize = 3 + 1 + 3 + 10 + 3 + 3 + 5;
/// Largest `UiToClient`, a full `Slots`: variant (1) + container (4) + revision (5) + clear (1)
/// + count of changes (1) + the changes.
const MAX_UI_SIZE: usize = 1 + 4 + 5 + 1 + 1 + MAX_SLOT_CHANGES * MAX_SLOT_CHANGE_SIZE;

fn container() -> impl Strategy<Value = Container> {
    prop_oneof![
        Just(Container::Player),
        any::<u16>().prop_map(|session| Container::Screen { session }),
    ]
}

fn slot_ref() -> impl Strategy<Value = SlotRef> {
    (container(), any::<u16>()).prop_map(|(container, slot)| SlotRef { container, slot })
}

fn item_id() -> impl Strategy<Value = ItemId> {
    any::<u64>().prop_filter_map("an id is never 0", ItemId::new)
}

fn count() -> impl Strategy<Value = NonZeroU16> {
    any::<u16>().prop_filter_map("a count is never 0", NonZeroU16::new)
}

fn seen() -> impl Strategy<Value = Seen> {
    (slot_ref(), item_id(), count(), any::<u32>()).prop_map(|(at, item, count, revision)| Seen {
        at,
        item,
        count,
        revision,
    })
}

fn slot_action() -> impl Strategy<Value = SlotAction> {
    let over = proptest::collection::vec(slot_ref(), 0..=MAX_SPLIT_SLOTS)
        .prop_filter_map("within the bound", BoundedList::new);
    prop_oneof![
        (seen(), slot_ref(), count()).prop_map(|(from, to, count)| SlotAction::Move {
            from,
            to,
            count
        }),
        (seen(), over).prop_map(|(from, over)| SlotAction::Split { from, over }),
        seen().prop_map(|into| SlotAction::Merge { into }),
        seen().prop_map(|from| SlotAction::QuickMove { from }),
        (seen(), count()).prop_map(|(from, count)| SlotAction::Drop { from, count }),
        (seen(), slot_ref()).prop_map(|(from, to)| SlotAction::Swap { from, to }),
        container().prop_map(|container| SlotAction::Sort { container }),
        Just(SlotAction::QuickStack),
        any::<u8>().prop_map(|slot| SlotAction::SelectHotbar { slot }),
        (any::<u16>(), any::<u16>(), proptest::option::of(slot_ref()))
            .prop_map(|(recipe, times, to)| SlotAction::Craft { recipe, times, to }),
        (any::<u16>(), any::<u16>())
            .prop_map(|(recipe, times)| SlotAction::FillGrid { recipe, times }),
        (
            any::<u16>(),
            count(),
            proptest::option::of(slot_ref()),
            any::<u32>()
        )
            .prop_map(|(item, count, to, revision)| SlotAction::Take {
                item: ItemTypeId(item),
                count,
                to,
                revision,
            }),
        (seen(), count()).prop_map(|(from, count)| SlotAction::Discard { from, count }),
        any::<u32>().prop_map(|revision| SlotAction::DiscardAll { revision }),
    ]
}

fn input_value() -> impl Strategy<Value = InputValue> {
    prop_oneof![
        any::<u8>().prop_map(InputValue::Choice),
        prop::option::of(any::<u64>()).prop_map(|row| InputValue::Row(row.map(RowNumber))),
    ]
}

fn client_intent() -> impl Strategy<Value = ClientIntent> {
    prop_oneof![
        slot_action().prop_map(ClientIntent::Slot),
        Just(ClientIntent::OpenInventory),
        (any::<u16>(), any::<u8>())
            .prop_map(|(session, action)| ClientIntent::ScreenAction { session, action }),
        any::<u16>().prop_map(|session| ClientIntent::CloseScreen { session }),
        (any::<u16>(), any::<u8>(), input_value()).prop_map(|(session, input, value)| {
            ClientIntent::ScreenInput {
                session,
                input,
                value,
            }
        }),
        (any::<u16>(), any::<u8>(), any::<u32>()).prop_map(|(session, action, offer)| {
            ClientIntent::ScreenConfirm {
                session,
                action,
                offer,
            }
        }),
    ]
}

fn wire_stack() -> impl Strategy<Value = WireStack> {
    let fields = (any::<u16>(), item_id(), count(), any::<u16>(), any::<u32>());
    fields.prop_map(|(kind, item, count, wear, mark)| WireStack {
        kind: ItemTypeId(kind),
        item,
        count,
        wear,
        mark,
    })
}

fn label() -> impl Strategy<Value = Label> {
    let args = proptest::collection::vec(".{0,32}", 0..=MAX_LABEL_ARGS);
    let line = (".{0,64}", args).prop_map(|(text, args)| LabelLine {
        text: BoundedText::truncated(&text),
        args: BoundedList::new(args.iter().map(|a| BoundedText::truncated(a)).collect())
            .unwrap_or_default(),
    });
    let lines = proptest::collection::vec(line, 0..=MAX_LABEL_LINES);
    let one = (proptest::option::of(any::<u16>()), any::<u8>())
        .prop_map(|(number, level)| Improved { number, level });
    let improved = proptest::collection::vec(one, 0..=MAX_IMPROVED);
    let bar = proptest::option::of(any::<u16>());
    (lines, bar, improved).prop_map(|(lines, bar, improved)| Label {
        lines: BoundedList::new(lines).unwrap_or_default(),
        bar,
        improved: BoundedList::new(improved).unwrap_or_default(),
    })
}

fn screen_value() -> impl Strategy<Value = ScreenValue> {
    prop_oneof![
        any::<i32>().prop_map(ScreenValue::Number),
        any::<bool>().prop_map(ScreenValue::Flag),
        ".{0,64}".prop_map(|text| ScreenValue::Text(BoundedText::truncated(&text))),
        proptest::option::of((any::<u16>().prop_map(ItemTypeId), count()))
            .prop_map(ScreenValue::Item),
    ]
}

fn row_says() -> impl Strategy<Value = RowSays> {
    let columns = prop::collection::vec(screen_value(), 0..=MAX_ROW_VALUES)
        .prop_filter_map("within the bound", BoundedList::new);
    (prop::option::of(any::<u8>()), columns)
        .prop_map(|(refused, columns)| RowSays { refused, columns })
}

fn list_row() -> impl Strategy<Value = ListRow> {
    (any::<u64>().prop_map(RowNumber), row_says())
        .prop_map(|(number, says)| ListRow { number, says })
}

/// As many of `rows` as one message takes, and how many that is.
fn packed(rows: &[ListRow]) -> (RowsBytes, usize) {
    let mut bytes = RowsBytes::default();
    let taken = (rows.iter())
        .take_while(|row| bytes.push(row.number, &row.says.encode().unwrap_or_default()))
        .count();
    (bytes, taken)
}

/// What the server tells of the lists of a screen.
fn list_message() -> impl Strategy<Value = UiToClient> {
    let rows = prop::collection::vec(list_row(), 0..12).prop_map(|rows| packed(&rows).0);
    let gone = prop::collection::vec(any::<u64>().prop_map(RowNumber), 0..=MAX_GONE_ROWS)
        .prop_filter_map("within the bound", BoundedList::new);
    prop_oneof![
        (any::<u16>(), any::<u8>()).prop_map(|(session, list)| UiToClient::ListShown {
            session,
            list,
            extent: ListExtent::Whole,
        }),
        (any::<u16>(), any::<u8>(), any::<bool>(), rows).prop_map(
            |(session, list, loaded, rows)| UiToClient::ListRows {
                session,
                list,
                loaded,
                rows,
            }
        ),
        (any::<u16>(), any::<u8>(), gone).prop_map(|(session, list, rows)| UiToClient::ListGone {
            session,
            list,
            rows,
        }),
    ]
}

fn display_message() -> impl Strategy<Value = UiToClient> {
    prop_oneof![
        (any::<u16>(), any::<bool>())
            .prop_map(|(screen, shown)| UiToClient::DisplayShown { screen, shown }),
        (any::<u16>(), any::<u8>(), screen_value())
            .prop_map(|(screen, value, now)| { UiToClient::DisplayValue { screen, value, now } }),
    ]
}

fn ui_message() -> impl Strategy<Value = UiToClient> {
    let changes = proptest::collection::vec(
        (any::<u16>(), proptest::option::of(wire_stack()))
            .prop_map(|(slot, stack)| SlotChange { slot, stack }),
        0..=MAX_SLOT_CHANGES,
    )
    .prop_filter_map("within the bound", BoundedList::new);
    prop_oneof![
        list_message(),
        display_message(),
        (container(), any::<u32>(), any::<bool>(), changes).prop_map(
            |(container, revision, clear, changes)| UiToClient::Slots {
                container,
                revision,
                clear,
                changes,
            }
        ),
        (any::<u16>(), any::<u16>())
            .prop_map(|(session, screen)| UiToClient::OpenScreen { session, screen }),
        (any::<u16>(), any::<u8>(), screen_value()).prop_map(|(session, value, now)| {
            UiToClient::ScreenValue {
                session,
                value,
                now,
            }
        }),
        any::<u16>().prop_map(|session| UiToClient::CloseScreen { session }),
        (
            any::<u16>(),
            any::<u8>(),
            any::<i32>(),
            any::<i32>(),
            any::<u32>()
        )
            .prop_map(
                |(session, value, from, to, ticks)| UiToClient::ScreenCourse {
                    session,
                    value,
                    from,
                    to,
                    ticks,
                }
            ),
        (
            any::<u16>(),
            any::<u16>(),
            any::<u16>(),
            prop::option::of(recipe_stop())
        )
            .prop_map(|(session, recipe, times, stop)| UiToClient::RecipeMade {
                session,
                recipe,
                times,
                stop,
            }),
        (any::<u32>(), label()).prop_map(|(mark, label)| UiToClient::Label { mark, label }),
        (any::<u16>(), any::<u32>(), any::<u32>()).prop_map(|(item, since, until)| {
            UiToClient::Cooldown {
                item: ItemTypeId(item),
                since,
                until,
            }
        }),
        (
            any::<u16>(),
            any::<u8>(),
            input_value(),
            prop::option::of(input_answer())
        )
            .prop_map(|(session, input, now, answer)| UiToClient::ScreenInput {
                session,
                input,
                now,
                answer,
            }),
        (
            any::<u16>(),
            any::<u8>(),
            any::<u8>(),
            prop::option::of(any::<u8>())
        )
            .prop_map(|(session, input, option, refused)| {
                UiToClient::ScreenOption {
                    session,
                    input,
                    option,
                    refused,
                }
            }),
        (any::<u16>(), any::<u8>(), prop::option::of(any::<u32>())).prop_map(
            |(session, action, offer)| UiToClient::ScreenOffer {
                session,
                action,
                offer,
            }
        ),
    ]
}

fn input_answer() -> impl Strategy<Value = InputAnswer> {
    prop::sample::select(vec![
        InputAnswer::Accepted,
        InputAnswer::NotAllowed,
        InputAnswer::TooFast,
        InputAnswer::Dead,
    ])
}

fn recipe_stop() -> impl Strategy<Value = RecipeStop> {
    prop::sample::select(vec![
        RecipeStop::Lacking,
        RecipeStop::NoRoom,
        RecipeStop::NotHere,
        RecipeStop::Changed,
        RecipeStop::Refused,
        RecipeStop::NotNow,
    ])
}

proptest! {
    #[test]
    fn intent_roundtrip(intent in client_intent()) {
        let bytes = encode(&intent);
        prop_assert!(bytes.len() <= MAX_SPLIT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), intent);
    }

    #[test]
    fn ui_roundtrip(message in ui_message()) {
        let bytes = encode(&message);
        prop_assert!(bytes.len() <= MAX_UI_SIZE);
        prop_assert_eq!(postcard::from_bytes::<UiToClient>(&bytes).unwrap(), message);
    }

    /// The rows of a message are read as they were added, up to the first that has no room.
    #[test]
    fn rows_are_read_as_they_were_added(rows in prop::collection::vec(list_row(), 0..24)) {
        let (bytes, taken) = packed(&rows);
        prop_assert!(bytes.len() <= MAX_ROWS_BYTES);
        prop_assert_eq!(bytes.read().unwrap(), &rows[..taken]);
    }

    /// Any input decodes to a value or an error, never a panic.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
        let _ = postcard::from_bytes::<ClientIntent>(&bytes);
        let _ = postcard::from_bytes::<UiToClient>(&bytes);
        // The same as the rows of a list, which are read apart: variant 12, screen 0, list 0, not loaded.
        let mut rows = vec![12, 0, 0, 0, u8::try_from(bytes.len()).unwrap()];
        rows.extend(&bytes);
        let Ok(UiToClient::ListRows { rows, .. }) = postcard::from_bytes(&rows) else {
            panic!("any bytes are taken as the rows of a message");
        };
        let _ = rows.read();
    }
}

/// The widest slot of all.
const FAR_SLOT: SlotRef = SlotRef {
    container: Container::Screen { session: u16::MAX },
    slot: u16::MAX,
};

#[test]
fn largest_messages_hit_the_max_size() {
    let from = Seen {
        at: FAR_SLOT,
        item: ItemId::new(u64::MAX).unwrap(),
        count: NonZeroU16::MAX,
        revision: u32::MAX,
    };
    let split = ClientIntent::Slot(SlotAction::Split {
        from,
        over: BoundedList::new(vec![FAR_SLOT; MAX_SPLIT_SLOTS]).unwrap(),
    });
    assert_eq!(encode(&split).len(), MAX_SPLIT_SIZE);
    let change = SlotChange {
        slot: u16::MAX,
        stack: Some(WireStack {
            kind: ItemTypeId(u16::MAX),
            item: from.item,
            count: NonZeroU16::MAX,
            wear: u16::MAX,
            mark: u32::MAX,
        }),
    };
    let slots = UiToClient::Slots {
        container: Container::Screen { session: u16::MAX },
        revision: u32::MAX,
        clear: true,
        changes: BoundedList::new(vec![change; MAX_SLOT_CHANGES]).unwrap(),
    };
    assert_eq!(encode(&slots).len(), MAX_UI_SIZE);
    let text = UiToClient::ScreenValue {
        session: u16::MAX,
        value: u8::MAX,
        now: ScreenValue::Text(BoundedText::truncated(
            &"x".repeat(2 * MAX_SCREEN_VALUE_BYTES),
        )),
    };
    assert!(encode(&text).len() <= MAX_UI_SIZE);
    let widest = LabelLine {
        text: BoundedText::truncated(&"x".repeat(MAX_LABEL_LINE_BYTES)),
        args: BoundedList::new(vec![
            BoundedText::truncated(&"x".repeat(MAX_LABEL_ARG_BYTES));
            MAX_LABEL_ARGS
        ])
        .unwrap(),
    };
    let label = UiToClient::Label {
        mark: u32::MAX,
        label: Label {
            lines: BoundedList::new(vec![widest; MAX_LABEL_LINES]).unwrap(),
            bar: Some(u16::MAX),
            improved: BoundedList::new(vec![
                Improved {
                    number: Some(u16::MAX),
                    level: u8::MAX,
                };
                MAX_IMPROVED
            ])
            .unwrap(),
        },
    };
    assert!(encode(&label).len() <= MAX_UI_SIZE);
    let mut rows = RowsBytes::default();
    let last = RowNumber(u64::MAX);
    let room = MAX_ROWS_BYTES - MAX_ROW_NUMBER_BYTES;
    assert!(!rows.push(last, &vec![0; room + 1]) && rows.is_empty());
    assert!(rows.push(last, &vec![0; room]), "to the last byte");
    let rows = UiToClient::ListRows {
        session: u16::MAX,
        list: u8::MAX,
        loaded: true,
        rows,
    };
    assert!(encode(&rows).len() <= MAX_UI_SIZE);
    let gone = UiToClient::ListGone {
        session: u16::MAX,
        list: u8::MAX,
        rows: BoundedList::new(vec![last; MAX_GONE_ROWS]).unwrap(),
    };
    assert!(encode(&gone).len() <= MAX_UI_SIZE);
    let said = UiToClient::DisplayValue {
        screen: u16::MAX,
        value: u8::MAX,
        now: ScreenValue::Text(BoundedText::new(&"x".repeat(MAX_SCREEN_VALUE_BYTES)).unwrap()),
    };
    assert!(encode(&said).len() <= MAX_UI_SIZE);
    // Under the 1200-byte fragmentation threshold: one packet each.
    const { assert!(MAX_SPLIT_SIZE < 1200 && MAX_UI_SIZE < 1200) };
}

#[test]
fn invalid_bytes_are_rejected() {
    // A merge into slot 0 of the player, item 42, 5 of it, revision 1: the valid form.
    assert!(postcard::from_bytes::<ClientIntent>(&[8, 2, 0, 0, 42, 5, 1]).is_ok());
    // Item 0 does not exist.
    assert!(postcard::from_bytes::<ClientIntent>(&[8, 2, 0, 0, 0, 5, 1]).is_err());
    // A count of 0.
    assert!(postcard::from_bytes::<ClientIntent>(&[8, 2, 0, 0, 42, 0, 1]).is_err());
    // A throw of 0.
    assert!(postcard::from_bytes::<ClientIntent>(&[8, 4, 0, 0, 42, 5, 1, 0]).is_err());
    // Container variant 2 and slot action 14 do not exist.
    assert!(postcard::from_bytes::<ClientIntent>(&[8, 6, 2]).is_err());
    assert!(postcard::from_bytes::<ClientIntent>(&[8, 14, 0, 0]).is_err());
    // UiToClient variant 16, ListExtent variant 1, ScreenValue variant 4 and RecipeStop variant 6 do not exist.
    assert!(postcard::from_bytes::<UiToClient>(&[16, 0, 0, 0, 0, 0]).is_err());
    assert!(postcard::from_bytes::<UiToClient>(&[14, 0, 1]).is_ok());
    assert!(postcard::from_bytes::<UiToClient>(&[14, 0, 2]).is_err());
    assert!(postcard::from_bytes::<UiToClient>(&[15, 0, 0, 1, 1]).is_ok());
    assert!(postcard::from_bytes::<UiToClient>(&[15, 0, 0, 4, 0]).is_err());
    assert!(postcard::from_bytes::<UiToClient>(&[11, 1, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<UiToClient>(&[11, 1, 0, 1]).is_err());
    // Neither do InputValue variant 2 nor InputAnswer variant 4.
    assert!(postcard::from_bytes::<ClientIntent>(&[18, 1, 0, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[18, 1, 0, 1, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[18, 1, 0, 2, 0]).is_err());
    assert!(postcard::from_bytes::<UiToClient>(&[8, 1, 0, 0, 0, 1, 3]).is_ok());
    assert!(postcard::from_bytes::<UiToClient>(&[8, 1, 0, 0, 0, 1, 4]).is_err());
    assert!(postcard::from_bytes::<UiToClient>(&[5, 1, 1, 0, 1, 5]).is_ok());
    assert!(postcard::from_bytes::<UiToClient>(&[5, 1, 1, 0, 1, 6]).is_err());
    assert!(postcard::from_bytes::<UiToClient>(&[2, 1, 0, 4, 0]).is_err());
    // A split over one slot more than allowed, every slot whole.
    let mut split = vec![8, 1, 0, 0, 42, 5, 1, 65];
    split.extend([0, 0].repeat(MAX_SPLIT_SLOTS + 1));
    assert!(postcard::from_bytes::<ClientIntent>(&split).is_err());
    // One slot change more than allowed, every change whole.
    let mut slots = vec![0, 0, 1, 1, 43];
    slots.extend([0, 0].repeat(MAX_SLOT_CHANGES + 1));
    assert!(postcard::from_bytes::<UiToClient>(&slots).is_err());
    // One label line more than allowed, every line whole.
    let mut label = vec![6, 1, 5];
    label.extend([0, 0].repeat(MAX_LABEL_LINES + 1));
    label.push(0);
    assert!(postcard::from_bytes::<UiToClient>(&label).is_err());
    // One row gone more than allowed, every one whole.
    let mut gone = vec![13, 1, 0, 101];
    gone.extend([1].repeat(MAX_GONE_ROWS + 1));
    assert!(postcard::from_bytes::<UiToClient>(&gone).is_err());
    // More bytes of rows than allowed: 1151.
    let mut rows = vec![12, 1, 0, 0, 0xff, 0x08];
    rows.extend([0].repeat(MAX_ROWS_BYTES + 1));
    assert!(postcard::from_bytes::<UiToClient>(&rows).is_err());
    // Rows cut in the middle, and one with a column more than allowed.
    for wrong in [vec![1, 0], [vec![1, 0, 9], [1, 0].repeat(9)].concat()] {
        let mut rows = vec![12, 1, 0, 0, u8::try_from(wrong.len()).unwrap()];
        rows.extend(wrong);
        let Ok(UiToClient::ListRows { rows, .. }) = postcard::from_bytes(&rows) else {
            panic!("the message itself is whole");
        };
        assert_eq!(rows.read(), Err(RowsUnreadable));
    }
    // A text over its bound, its bytes all there.
    let mut text = vec![2, 1, 0, 2, 0x81, 0x02];
    text.extend(std::iter::repeat_n(b'x', MAX_SCREEN_VALUE_BYTES + 1));
    assert!(postcard::from_bytes::<UiToClient>(&text).is_err());
}

#[test]
fn golden_wire_format() {
    let five = NonZeroU16::new(5).unwrap();
    let one = NonZeroU16::MIN;
    let player = |slot| SlotRef {
        container: Container::Player,
        slot,
    };
    let screen = |slot| SlotRef {
        container: Container::Screen { session: 7 },
        slot,
    };
    let seen = Seen {
        at: player(0),
        item: ItemId::new(42).unwrap(),
        count: five,
        revision: 1,
    };
    let actions = [
        (
            "move 2 of the stack to slot 9",
            SlotAction::Move {
                from: seen,
                to: player(9),
                count: NonZeroU16::new(2).unwrap(),
            },
        ),
        (
            "split it over slot 1 and slot 2 of screen 7",
            SlotAction::Split {
                from: seen,
                over: BoundedList::new(vec![player(1), screen(2)]).unwrap(),
            },
        ),
        ("merge into it", SlotAction::Merge { into: seen }),
        ("quick move it", SlotAction::QuickMove { from: seen }),
        (
            "throw 1 of it",
            SlotAction::Drop {
                from: seen,
                count: one,
            },
        ),
        (
            "swap it with slot 0 of screen 7",
            SlotAction::Swap {
                from: seen,
                to: screen(0),
            },
        ),
        (
            "sort screen 7",
            SlotAction::Sort {
                container: Container::Screen { session: 7 },
            },
        ),
        ("quick stack", SlotAction::QuickStack),
        ("select hotbar slot 3", SlotAction::SelectHotbar { slot: 3 }),
        (
            "craft recipe 300 twice",
            SlotAction::Craft {
                recipe: 300,
                times: 2,
                to: None,
            },
        ),
        (
            "craft recipe 1 into slot 9",
            SlotAction::Craft {
                recipe: 1,
                times: 1,
                to: Some(player(9)),
            },
        ),
        (
            "lay recipe 300 in the grid, 64 times",
            SlotAction::FillGrid {
                recipe: 300,
                times: 64,
            },
        ),
        (
            "take one new item of type 300 into slot 9",
            SlotAction::Take {
                item: ItemTypeId(300),
                count: one,
                to: Some(player(9)),
                revision: 1,
            },
        ),
        (
            "take one new item of type 1",
            SlotAction::Take {
                item: ItemTypeId(1),
                count: one,
                to: None,
                revision: 300,
            },
        ),
        (
            "one of it is gone for good",
            SlotAction::Discard {
                from: seen,
                count: one,
            },
        ),
        (
            "all is gone for good",
            SlotAction::DiscardAll { revision: 1 },
        ),
    ];
    let intents = [
        ("open my inventory", ClientIntent::OpenInventory),
        (
            "action 4 of screen 1",
            ClientIntent::ScreenAction {
                session: 1,
                action: 4,
            },
        ),
        ("close screen 1", ClientIntent::CloseScreen { session: 1 }),
        (
            "option 2 of input 3 of screen 1",
            ClientIntent::ScreenInput {
                session: 1,
                input: 3,
                value: InputValue::Choice(2),
            },
        ),
        (
            "row 300 for input 3 of screen 1",
            ClientIntent::ScreenInput {
                session: 1,
                input: 3,
                value: InputValue::Row(Some(RowNumber(300))),
            },
        ),
        (
            "no row for input 3 of screen 1",
            ClientIntent::ScreenInput {
                session: 1,
                input: 3,
                value: InputValue::Row(None),
            },
        ),
        (
            "action 4 of screen 1, for offer 300",
            ClientIntent::ScreenConfirm {
                session: 1,
                action: 4,
                offer: 300,
            },
        ),
    ];
    let input = |answer| UiToClient::ScreenInput {
        session: 1,
        input: 3,
        now: InputValue::Choice(2),
        answer,
    };
    let value = |value, now| UiToClient::ScreenValue {
        session: 1,
        value,
        now,
    };
    let ui = [
        (
            "the inventory whole: 5 of type 3 (item 42) in slot 0, slot 1 empty",
            UiToClient::Slots {
                container: Container::Player,
                revision: 1,
                clear: true,
                changes: BoundedList::new(vec![
                    SlotChange {
                        slot: 0,
                        stack: Some(WireStack {
                            kind: ItemTypeId(3),
                            item: seen.item,
                            count: five,
                            wear: 0,
                            mark: 0,
                        }),
                    },
                    SlotChange {
                        slot: 1,
                        stack: None,
                    },
                ])
                .unwrap(),
            },
        ),
        (
            "screen 7's slot 300 changed: 1 of type 200 (item 70000), worn 12",
            UiToClient::Slots {
                container: Container::Screen { session: 7 },
                revision: 300,
                clear: false,
                changes: BoundedList::new(vec![SlotChange {
                    slot: 300,
                    stack: Some(WireStack {
                        kind: ItemTypeId(200),
                        item: ItemId::new(70_000).unwrap(),
                        count: one,
                        wear: 12,
                        mark: 9,
                    }),
                }])
                .unwrap(),
            },
        ),
        (
            "open screen 0 as session 1",
            UiToClient::OpenScreen {
                session: 1,
                screen: 0,
            },
        ),
        ("value 2 is -5", value(2, ScreenValue::Number(-5))),
        ("value 0 is true", value(0, ScreenValue::Flag(true))),
        (
            "value 1 is the text ab",
            value(1, ScreenValue::Text(BoundedText::truncated("ab"))),
        ),
        (
            "value 3 shows 5 of type 3",
            value(3, ScreenValue::Item(Some((ItemTypeId(3), five)))),
        ),
        ("value 3 shows nothing", value(3, ScreenValue::Item(None))),
        ("close screen 1", UiToClient::CloseScreen { session: 1 }),
        (
            "value 2 goes from -5 to 100 in 300 ticks",
            UiToClient::ScreenCourse {
                session: 1,
                value: 2,
                from: -5,
                to: 100,
                ticks: 300,
            },
        ),
        (
            "recipe 300 made 3 times, then no room",
            UiToClient::RecipeMade {
                session: 1,
                recipe: 300,
                times: 3,
                stop: Some(RecipeStop::NoRoom),
            },
        ),
        (
            "recipe 2 made once, as asked",
            UiToClient::RecipeMade {
                session: 1,
                recipe: 2,
                times: 1,
                stop: None,
            },
        ),
        (
            "what stacks of mark 9 show: a line with one value, the bar half full",
            UiToClient::Label {
                mark: 9,
                label: Label {
                    lines: BoundedList::new(vec![LabelLine {
                        text: BoundedText::truncated("ab"),
                        args: BoundedList::new(vec![BoundedText::truncated("7")]).unwrap(),
                    }])
                    .unwrap(),
                    bar: Some(LABEL_BAR_FULL / 2),
                    improved: BoundedList::default(),
                },
            },
        ),
        (
            "stacks of mark 10 have improvement 300 at level 2, and one of no pack at level 1",
            UiToClient::Label {
                mark: 10,
                label: Label {
                    improved: BoundedList::new(vec![
                        Improved {
                            number: Some(300),
                            level: 2,
                        },
                        Improved {
                            number: None,
                            level: 1,
                        },
                    ])
                    .unwrap(),
                    ..Label::default()
                },
            },
        ),
        (
            "type 200 is waited for from tick 100 to tick 1000",
            UiToClient::Cooldown {
                item: ItemTypeId(200),
                since: 100,
                until: 1000,
            },
        ),
        ("input 3 holds option 2, set by the server", input(None)),
        (
            "input 3 holds option 2, as asked",
            input(Some(InputAnswer::Accepted)),
        ),
        (
            "input 3 still holds option 2",
            input(Some(InputAnswer::NotAllowed)),
        ),
        (
            "option 2 of input 3 is refused for reason 0",
            UiToClient::ScreenOption {
                session: 1,
                input: 3,
                option: 2,
                refused: Some(0),
            },
        ),
        (
            "option 2 of input 3 is allowed",
            UiToClient::ScreenOption {
                session: 1,
                input: 3,
                option: 2,
                refused: None,
            },
        ),
        (
            "action 4 commits to offer 300",
            UiToClient::ScreenOffer {
                session: 1,
                action: 4,
                offer: Some(300),
            },
        ),
        (
            "action 4 commits to nothing yet",
            UiToClient::ScreenOffer {
                session: 1,
                action: 4,
                offer: None,
            },
        ),
    ];
    let says = |refused, columns: &[ScreenValue]| {
        let columns = BoundedList::new(columns.to_vec()).unwrap();
        RowSays { refused, columns }.encode().unwrap()
    };
    let mut rows = RowsBytes::default();
    let bread = [
        ScreenValue::Item(Some((ItemTypeId(3), five))),
        ScreenValue::Number(12),
    ];
    assert!(rows.push(RowNumber(300), &says(None, &bread)));
    assert!(rows.push(RowNumber(301), &says(Some(1), &[ScreenValue::Flag(true)])));
    let lists = [
        (
            "list 2 of screen 1 is shown, whole",
            UiToClient::ListShown {
                session: 1,
                list: 2,
                extent: ListExtent::Whole,
            },
        ),
        (
            "row 300 of list 2, 5 of type 3 then 12, and row 301, refused for reason 1, true: all have come",
            UiToClient::ListRows {
                session: 1,
                list: 2,
                loaded: true,
                rows,
            },
        ),
        (
            "rows 1 and 300 of list 2 are gone",
            UiToClient::ListGone {
                session: 1,
                list: 2,
                rows: BoundedList::new(vec![RowNumber(1), RowNumber(300)]).unwrap(),
            },
        ),
    ];
    let displays = [
        (
            "screen 300 is shown over the game",
            UiToClient::DisplayShown {
                screen: 300,
                shown: true,
            },
        ),
        (
            "value 1 of screen 300, over the game, is the text ab",
            UiToClient::DisplayValue {
                screen: 300,
                value: 1,
                now: ScreenValue::Text(BoundedText::new("ab").unwrap()),
            },
        ),
        (
            "screen 300 is over the game no more",
            UiToClient::DisplayShown {
                screen: 300,
                shown: false,
            },
        ),
    ];
    let mut dump = String::new();
    for (name, action) in actions {
        dump += &format!(
            "ClientIntent {name}: {}\n",
            hex(&ClientIntent::Slot(action))
        );
    }
    for (name, intent) in intents {
        dump += &format!("ClientIntent {name}: {}\n", hex(&intent));
    }
    for (name, message) in ui.into_iter().chain(lists).chain(displays) {
        dump += &format!("UiToClient {name}: {}\n", hex(&message));
    }
    insta::assert_snapshot!(dump);
}
