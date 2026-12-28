//! Which pictures are asked for, what becomes of an answer, and what is no picture. The rows are
//! placed by hand: no window, no layout.

use bevy::math::Affine2;

use super::*;

const COLUMN: Vec2 = Vec2::new(600.0, 300.0);
const ROW: f32 = 100.0;

/// A PNG of `width` by `height`.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut file = Cursor::new(Vec::new());
    ::image::RgbaImage::new(width, height)
        .write_to(&mut file, ::image::ImageFormat::Png)
        .unwrap();
    file.into_inner()
}

fn key(id: u16) -> PreviewKey {
    PreviewKey {
        id: id.to_string(),
        stamp: PreviewStamp {
            modified: None,
            bytes: 1,
        },
    }
}

/// A column that shows three rows, and `rows` of them from its top.
fn listing(rows: u16) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .add_plugins(plugin);
    let node = ComputedNode {
        size: COLUMN,
        ..default()
    };
    app.world_mut()
        .spawn((MenuScroll, node, at(COLUMN.y / 2.0)));
    list(&mut app, rows);
    app
}

fn at(y: f32) -> UiGlobalTransform {
    Affine2::from_translation(Vec2::new(0.0, y)).into()
}

fn list(app: &mut App, rows: u16) {
    for row in 0..rows {
        let node = ComputedNode {
            size: Vec2::new(128.0, 72.0),
            ..default()
        };
        let previewed = Previewed {
            key: key(row),
            fallback: Handle::default(),
        };
        let place = at((f32::from(row) + 0.5) * ROW);
        app.world_mut()
            .spawn((previewed, ImageNode::default(), node, place));
    }
}

/// Moves every row up by `rows` rows, as a scroll does.
fn scroll(app: &mut App, rows: f32) {
    let world = app.world_mut();
    let mut places = world.query_filtered::<&mut UiGlobalTransform, With<Previewed>>();
    for mut place in places.iter_mut(world) {
        let y = place.translation.y - rows * ROW;
        *place = at(y);
    }
}

fn previews(app: &mut App) -> Mut<'_, WorldPreviews> {
    app.world_mut().resource_mut::<WorldPreviews>()
}

/// Answers the picture wanted now with a good one, if there is one, then runs a frame.
fn read_one(app: &mut App) -> Option<String> {
    let wanted = previews(app).take_wanted()?;
    let id = wanted.id.clone();
    previews(app).answer(wanted, decode(&png(4, 4)));
    app.update();
    Some(id)
}

fn shows_picture(app: &mut App, id: u16) -> bool {
    let world = app.world_mut();
    let mut rows = world.query::<(&Previewed, &ImageNode)>();
    let (row, picture) = rows
        .iter(world)
        .find(|(row, _)| row.key.id == id.to_string())
        .unwrap();
    picture.image != row.fallback
}

#[test]
fn a_list_of_a_thousand_asks_for_what_is_near_from_the_top() {
    let mut app = listing(1_000);
    app.update();
    let mut read = Vec::new();
    while let Some(id) = read_one(&mut app) {
        read.push(id);
        assert!(read.len() <= 32, "without end");
    }
    // Three in sight, and as many as the column is high below them.
    let near = previews(&mut app).kept.len();
    assert_eq!(near, read.len());
    assert!((6..=7).contains(&near), "{read:?}");
    assert_eq!(&read[..3], ["0", "1", "2"], "in sight first");
    assert!(shows_picture(&mut app, 0));
    assert!(!shows_picture(&mut app, 500));
}

#[test]
fn what_is_scrolled_away_gives_its_place_and_never_more_than_the_cap_is_held() {
    let mut app = listing(1_000);
    app.update();
    for _ in 0..30 {
        while read_one(&mut app).is_some() {
            assert!(previews(&mut app).kept.len() <= MAX_KEPT);
        }
        scroll(&mut app, 5.0);
        app.update();
    }
    assert!(!shows_picture(&mut app, 0), "long gone");
    assert!(shows_picture(&mut app, 150), "read before it was in sight");
    assert_eq!(previews(&mut app).kept.len(), MAX_KEPT);
}

/// One at a time, never twice, and in sight again without being read again.
#[test]
fn a_picture_is_asked_for_once() {
    let mut app = listing(1);
    app.update();
    let wanted = previews(&mut app).take_wanted().unwrap();
    app.update();
    assert_eq!(previews(&mut app).take_wanted(), None, "being read");
    previews(&mut app).answer(wanted, decode(&png(4, 4)));
    app.update();
    assert!(shows_picture(&mut app, 0));

    // The list is built again: the same picture from the first frame.
    let world = app.world_mut();
    let rows: Vec<Entity> = world
        .query_filtered::<Entity, With<Previewed>>()
        .iter(world)
        .collect();
    for row in rows {
        world.despawn(row);
    }
    list(&mut app, 1);
    app.update();
    assert!(shows_picture(&mut app, 0));
    assert_eq!(previews(&mut app).take_wanted(), None);
}

#[test]
fn an_answer_nothing_shows_any_more_is_dropped() {
    // Its row went, or has another picture since.
    let mut app = listing(1);
    app.update();
    let old = previews(&mut app).take_wanted().unwrap();
    let world = app.world_mut();
    let mut rows = world.query::<&mut Previewed>();
    rows.single_mut(world).unwrap().key.stamp.bytes = 2;
    previews(&mut app).answer(old, decode(&png(4, 4)));
    app.update();
    assert!(!shows_picture(&mut app, 0));
    assert!(previews(&mut app).kept.is_empty());
    assert_eq!(read_one(&mut app).as_deref(), Some("0"), "the new one");
    assert!(shows_picture(&mut app, 0));

    // The menu was closed meanwhile.
    let mut app = listing(1);
    app.update();
    let late = previews(&mut app).take_wanted().unwrap();
    app.add_systems(Last, forget);
    app.update();
    previews(&mut app).answer(late, decode(&png(4, 4)));
    assert!(previews(&mut app).answered.is_none());
}

/// Refused once, told as refused, and never asked for again.
#[test]
fn a_damaged_picture_leaves_what_stands_for_it() {
    let mut app = listing(1);
    app.update();
    let wanted = previews(&mut app).take_wanted().unwrap();
    previews(&mut app).answer(wanted, decode(b"no picture"));
    app.update();
    app.update();
    assert!(!shows_picture(&mut app, 0));
    assert!(app.world().resource::<RefusedPreviews>().contains(&key(0)));
    assert_eq!(previews(&mut app).take_wanted(), None);
}

#[test]
fn only_a_whole_png_of_a_bounded_size_is_a_picture() {
    let good = png(480, 270);
    let picture = decode(&good).unwrap();
    assert_eq!((picture.width, picture.height), (480, 270));
    assert_eq!(picture.rgba.len(), 480 * 270 * 4);
    let (wide, tall) = (png(MAX_PREVIEW_SIDE + 1, 1), png(1, MAX_PREVIEW_SIDE + 1));
    let bad: [&[u8]; 7] = [
        b"",
        b"no picture",
        &good[..20],
        &good[..good.len() / 2],
        // Another format.
        b"\xff\xd8\xff\xe0\x00\x10JFIF\x00",
        &wide,
        &tall,
    ];
    for bad in bad {
        decode(bad).expect_err("refused");
    }
}

/// A header that promises far more than the file has is judged on what it says alone.
#[test]
fn a_size_too_large_is_refused_before_its_pixels() {
    let mut huge = png(1, 1);
    // The width and the height, after the signature, the length and the name of the first chunk.
    huge[16..24].copy_from_slice(&[0x40, 0, 0, 0, 0x40, 0, 0, 0]);
    decode(&huge).expect_err("refused");
}

#[test]
fn an_item_always_has_the_same_stand_in() {
    let choices = ["a", "b", "c"].map(str::to_owned);
    for id in ["home", "home-2", ""] {
        assert_eq!(stands_for(&choices, id), stands_for(&choices, id));
        assert!(stands_for(&choices, id).is_some());
    }
    let of = |id: usize| stands_for(&choices, &format!("world-{id}"));
    let all: HashSet<_> = (0..50).map(of).collect();
    assert_eq!(all.len(), 3, "each is used");
    assert_eq!(stands_for(&[], "home"), None);
}
