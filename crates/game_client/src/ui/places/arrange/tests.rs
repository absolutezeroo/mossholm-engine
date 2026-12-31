use game_content::screens::Priority;

use super::super::own::{Anchor, OwnPlace};
use super::*;

const ROOM: Room = Room {
    window: Vec2::new(1280.0, 720.0),
    margin: 12.0,
    gap: 8.0,
    clear: 120.0,
};

fn wants(id: &str, at: Region, line: Option<u8>, size: (f32, f32)) -> Wants<'_> {
    Wants {
        id,
        place: DisplayPlace {
            at,
            line,
            order: 0,
            priority: Priority::Normal,
            or: None,
        },
        whole: Vec2::new(size.0, size.1),
        short: None,
        stays: false,
        own: OwnPlace::default(),
    }
}

fn whole(given: Given) -> Rect {
    match given {
        Given::Whole(place) => place,
        other => panic!("{other:?}"),
    }
}

fn corners(place: Rect) -> [f32; 4] {
    [place.min.x, place.min.y, place.max.x, place.max.y]
}

#[test]
fn each_region_is_filled_from_its_edge() {
    let size = (100.0, 40.0);
    for (region, first, second) in [
        (Region::TopLeft, [12.0, 12.0], [12.0, 60.0]),
        (Region::Top, [590.0, 12.0], [590.0, 60.0]),
        (Region::TopRight, [1168.0, 12.0], [1168.0, 60.0]),
        (Region::Left, [12.0, 316.0], [12.0, 364.0]),
        (Region::Right, [1168.0, 316.0], [1168.0, 364.0]),
        (Region::BottomLeft, [12.0, 668.0], [12.0, 620.0]),
        (Region::Bottom, [590.0, 668.0], [590.0, 620.0]),
        (Region::BottomRight, [1168.0, 668.0], [1168.0, 620.0]),
    ] {
        // The furthest first, and one that says no line comes after those that do.
        let both = [
            wants("a:last", region, None, size),
            wants("b:first", region, Some(0), size),
        ];
        let given = arrange(ROOM, &both);
        let at = |given: Given| <[f32; 2]>::from(whole(given).min);
        assert_eq!((at(given[1]), at(given[0])), (first, second), "{region:?}");
    }
}

/// The two gauges of a pack over the block bar, and a wider one over them.
#[test]
fn those_of_one_line_stand_side_by_side() {
    let mut life = wants("p:life", Region::Bottom, Some(1), (228.0, 18.0));
    let mut hunger = wants("p:hunger", Region::Bottom, Some(1), (228.0, 18.0));
    (life.place.order, hunger.place.order) = (0, 1);
    let bar = wants("block_bar", Region::Bottom, Some(0), (464.0, 58.0));
    let breath = wants("p:breath", Region::Bottom, Some(2), (464.0, 18.0));
    let given = arrange(ROOM, &[breath, hunger, life, bar]);
    let places: Vec<_> = given
        .into_iter()
        .map(|given| corners(whole(given)))
        .collect();
    assert_eq!(
        places,
        [
            [408.0, 598.0, 872.0, 616.0],
            [644.0, 624.0, 872.0, 642.0],
            [408.0, 624.0, 636.0, 642.0],
            [408.0, 650.0, 872.0, 708.0],
        ]
    );
    // One that shows nothing leaves no hole.
    let alone = arrange(ROOM, &[breath, bar]);
    assert_eq!(whole(alone[0]).max.y, 642.0);
}

#[test]
fn a_line_wider_than_the_window_is_two() {
    let side = |id| wants(id, Region::Top, Some(0), (700.0, 20.0));
    let given = arrange(ROOM, &[side("a:one"), side("a:two")]);
    assert_eq!(whole(given[0]).min.y, 12.0);
    assert_eq!(whole(given[1]).min.y, 40.0);
}

/// Whole, then in less, then elsewhere, then not at all; the least first.
#[test]
fn the_least_gives_way_first_and_step_by_step() {
    let low = Room {
        window: Vec2::new(400.0, 200.0),
        clear: 0.0,
        ..ROOM
    };
    let mut quest = wants("q:quest", Region::TopRight, Some(1), (150.0, 100.0));
    quest.short = Some(Vec2::new(60.0, 20.0));
    quest.place.or = Some(Region::BottomLeft);
    let of = |height| wants("p:map", Region::TopRight, Some(0), (150.0, height));
    // 176 high inside.
    let both = |map: Wants<'_>| {
        let given = arrange(low, &[quest, map]);
        whole(given[1]);
        given[0]
    };
    assert!(matches!(both(of(60.0)), Given::Whole(_)));
    let Given::Short(place) = both(of(120.0)) else {
        panic!("not shortened")
    };
    assert_eq!(place.min.y, 12.0 + 120.0 + 8.0);
    let Given::Short(place) = both(of(170.0)) else {
        panic!("not elsewhere")
    };
    assert_eq!(corners(place), [12.0, 168.0, 72.0, 188.0]);
    quest.place.or = None;
    assert_eq!(arrange(low, &[quest, of(170.0)])[0], Given::NoRoom);

    // By priority, whatever the line.
    let mut map = of(100.0);
    map.place.priority = Priority::Extra;
    let quest = wants("q:quest", Region::TopRight, Some(1), (150.0, 100.0));
    let given = arrange(low, &[quest, map]);
    assert_eq!(given[1], Given::NoRoom);
    assert_eq!(whole(given[0]).min.y, 12.0);
}

#[test]
fn what_stays_is_there_whatever_the_window() {
    for window in [
        Vec2::ZERO,
        Vec2::new(5.0, 5.0),
        Vec2::new(200.0, 20.0),
        Vec2::new(300.0, 100.0),
    ] {
        let room = Room { window, ..ROOM };
        let mut bar = wants("block_bar", Region::Bottom, Some(0), (464.0, 58.0));
        bar.stays = true;
        let mut notice = wants("notices", Region::Top, Some(0), (200.0, 60.0));
        notice.stays = true;
        let quest = wants("q:quest", Region::Bottom, Some(1), (100.0, 40.0));
        let given = arrange(room, &[quest, bar, notice]);
        assert_eq!(given[0], Given::NoRoom, "{window}");
        assert!(matches!(given[1], Given::Whole(_)), "{window}");
        assert!(matches!(given[2], Given::Whole(_)), "{window}");
    }
}

/// In a window so low that a message that stays has room nowhere else.
#[test]
fn what_stays_goes_over_the_middle_before_it_covers_another() {
    let room = Room {
        window: Vec2::new(300.0, 220.0),
        ..ROOM
    };
    let mut bar = wants("block_bar", Region::Bottom, Some(0), (270.0, 50.0));
    let mut message = wants("messages", Region::BottomRight, Some(0), (200.0, 100.0));
    (bar.stays, message.stays) = (true, true);
    let given = arrange(room, &[bar, message]);
    assert_eq!(whole(given[0]).min.y, 158.0);
    assert_eq!(corners(whole(given[1])), [88.0, 50.0, 288.0, 150.0]);
}

#[test]
fn the_others_go_round_what_the_player_placed() {
    let mut mine = wants("p:life", Region::Bottom, Some(0), (100.0, 40.0));
    mine.own = OwnPlace {
        from: Anchor::TopRight,
        x: -12,
        y: 30,
        ..OwnPlace::default()
    };
    let statuses = wants("statuses", Region::TopRight, Some(0), (200.0, 100.0));
    let given = arrange(ROOM, &[statuses, mine]);
    assert_eq!(corners(whole(given[1])), [1168.0, 30.0, 1268.0, 70.0]);
    assert_eq!(whole(given[0]).min.y, 78.0);
    mine.own.hidden = true;
    let given = arrange(ROOM, &[statuses, mine]);
    assert_eq!(given[1], Given::Hidden);
    assert_eq!(whole(given[0]).min.y, 12.0);
}

#[test]
fn how_many_have_no_room_is_said_where_there_is_some() {
    let words = wants("crowded", Region::TopRight, None, (120.0, 24.0));
    let statuses = wants("statuses", Region::TopRight, Some(0), (200.0, 100.0));
    let given = arrange(ROOM, &[statuses]);
    assert_eq!(whole(beside(ROOM, &words, &given)).min.y, 120.0);
    let full = wants("statuses", Region::TopRight, Some(0), (200.0, 690.0));
    let given = arrange(ROOM, &[full]);
    assert_eq!(beside(ROOM, &words, &given), Given::NoRoom);
}

const NAMES: [&str; 12] = [
    "a:a",
    "a:b",
    "a:c",
    "b:a",
    "b:b",
    "b:c",
    "block_bar",
    "messages",
    "notices",
    "statuses",
    "subtitles",
    "z:z",
];

/// Numbers that look drawn, the same at each run.
struct Drawn(u64);

impl Drawn {
    /// From 0 to `under`, not included.
    fn next(&mut self, under: u16) -> u16 {
        // The step of SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((bits ^ (bits >> 31)) % u64::from(under)) as u16
    }

    fn size(&mut self, width: u16, height: u16) -> Vec2 {
        Vec2::new(
            f32::from(1 + self.next(width)),
            f32::from(1 + self.next(height)),
        )
    }

    fn region(&mut self) -> Region {
        FILLED[usize::from(self.next(8))]
    }

    /// Any display.
    fn wants(&mut self, id: &'static str) -> Wants<'static> {
        let priorities = [Priority::Extra, Priority::Normal, Priority::Essential];
        Wants {
            id,
            place: DisplayPlace {
                at: self.region(),
                line: (self.next(3) > 0).then(|| self.next(4) as u8),
                order: self.next(3) as u8,
                priority: priorities[usize::from(self.next(3))],
                or: (self.next(2) > 0).then(|| self.region()),
            },
            whole: self.size(500, 300),
            short: (self.next(2) > 0).then(|| self.size(100, 60)),
            stays: false,
            own: OwnPlace::default(),
        }
    }
}

/// Nothing covers anything nor the middle, all of it is in the window, and the order they come in is nothing.
#[test]
fn nothing_covers_anything_in_any_order() {
    let mut drawn = Drawn(7);
    let mut left_out = 0;
    for case in 0..2_000 {
        let window = Vec2::new(320.0, 200.0) + drawn.size(2_700, 1_300);
        let room = Room { window, ..ROOM };
        let count = usize::from(1 + drawn.next(12));
        let named: Vec<Wants<'_>> = NAMES[..count].iter().map(|&id| drawn.wants(id)).collect();
        let given = arrange(room, &named);
        let inside = Rect::from_corners(Vec2::ZERO, window);
        let places: Vec<Rect> = (given.iter())
            .filter_map(|given| match given {
                Given::Whole(place) | Given::Short(place) => Some(*place),
                Given::NoRoom | Given::Hidden => None,
            })
            .collect();
        left_out += given.len() - places.len();
        for (index, place) in places.iter().enumerate() {
            assert!(
                inside.contains(place.min) && inside.contains(place.max),
                "{case}: {place:?} in {window}"
            );
            assert!(
                place.intersect(room.middle()).is_empty(),
                "{case}: {place:?} is in the middle of {window}"
            );
            for other in &places[index + 1..] {
                assert!(
                    place.intersect(*other).is_empty(),
                    "{case}: {place:?} covers {other:?}"
                );
            }
        }
        let mut turned = named.clone();
        turned.rotate_left(case % count);
        turned.reverse();
        let again = arrange(room, &turned);
        for (wants, given) in named.iter().zip(&given) {
            let at = (turned.iter().position(|other| other.id == wants.id)).unwrap();
            assert_eq!(again[at], *given, "{case}: {}", wants.id);
        }
    }
    assert!(left_out > 100, "the windows are too large to try anything");
}
