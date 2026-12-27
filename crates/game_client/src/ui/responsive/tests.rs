//! Elements laid out for real in windows of several sizes: which rules are in the nodes, when nothing
//! is written, and what stays through a change.

use bevy::input_focus::FocusCause;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::text::{EditableText, TextEdit};
use bevy::ui_widgets::{ScrollArea, ScrollAreaPlugin};
use game_content::screens::{Flow, Length, ResponsiveRule, Room};

use super::super::focus::UiRow;
use super::super::scroll::spawn_scroll;
use super::super::test_support::{add_layout, bounds, resize, theme};
use super::super::text_field::text_field;
use super::*;

/// A parent as wide as the window less twice 50 of padding, with a child whose rules are `rules`.
fn app_with(size: UVec2, rules: Vec<ResponsiveRule>) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins((super::super::theme::plugin, super::super::scroll::plugin))
        .add_plugins(plugin);
    add_layout(&mut app, size);
    let layout = Layout {
        gap: 1,
        width: Some(Length::Percent(100)),
        responsive: rules,
        ..Layout::default()
    };
    let parent = app
        .world_mut()
        .spawn(Node {
            width: percent(100),
            height: percent(100),
            padding: UiRect::all(px(50)),
            ..default()
        })
        .id();
    let framed = Node {
        border: UiRect::all(px(3)),
        border_radius: BorderRadius::all(px(4)),
        ..node(&layout, 1.0)
    };
    let child = app
        .world_mut()
        .spawn((framed, Responsive::of(&layout).unwrap(), ChildOf(parent)))
        .id();
    settle(&mut app);
    (app, child)
}

fn settle(app: &mut App) {
    for _ in 0..4 {
        app.update();
    }
}

fn gap(app: &App, entity: Entity) -> Val {
    app.world().get::<Node>(entity).unwrap().column_gap
}

fn under(max_width: u16, gap: u16) -> ResponsiveRule {
    ResponsiveRule {
        when: Room {
            max_width: Some(max_width),
            ..Room::default()
        },
        gap: Some(gap),
        ..ResponsiveRule::default()
    }
}

#[test]
fn an_element_without_rules_is_not_followed() {
    assert!(Responsive::of(&Layout::default()).is_none());
}

/// The parent's room, not the window's nor the element's own: 1000 wide leaves 900.
#[test]
fn the_room_is_the_parents_inside_its_padding() {
    for (window, expected) in [(999, 2), (1000, 1), (1001, 1)] {
        let (app, child) = app_with(UVec2::new(window, 600), vec![under(900, 2)]);
        assert_eq!(gap(&app, child), px(expected), "{window}");
    }
}

/// The interface twice as large leaves half the room.
#[test]
fn the_room_is_in_the_interfaces_pixels() {
    let (mut app, child) = app_with(UVec2::new(1900, 1200), vec![under(900, 2)]);
    assert_eq!(gap(&app, child), px(1));
    app.world_mut().resource_mut::<UiScale>().0 = 2.0;
    settle(&mut app);
    assert_eq!(gap(&app, child), px(2), "950 less 100");
}

/// Failed before: Bevy rounds a padding of 40.75 pixels to 41 on both sides, and a room of 900 was
/// measured as 899.4.
#[test]
fn the_room_does_not_follow_the_rounding_of_the_padding() {
    let (mut app, child) = app_with(UVec2::new(815, 600), vec![under(900, 2)]);
    app.world_mut().resource_mut::<UiScale>().0 = 0.815;
    settle(&mut app);
    assert_eq!(gap(&app, child), px(1), "1000 less 100");
    resize(&mut app, UVec2::new(814, 600));
    settle(&mut app);
    assert_eq!(gap(&app, child), px(2));
}

/// One room, one layout: from above, from below, and again and again; and the frame around the element
/// stays.
#[test]
fn a_room_gives_one_layout_whichever_side_it_is_come_from() {
    let (mut app, child) = app_with(UVec2::new(1400, 600), vec![under(900, 2), under(600, 3)]);
    let mut sizes = Vec::new();
    for _ in 0..5 {
        sizes.extend([1001, 1000, 999, 701, 700, 699, 700, 999, 1000]);
    }
    for width in sizes {
        resize(&mut app, UVec2::new(width, 600));
        settle(&mut app);
        let expected = match width - 100 {
            ..600 => 3,
            600..900 => 2,
            _ => 1,
        };
        assert_eq!(gap(&app, child), px(expected), "{width}");
        let node = app.world().get::<Node>(child).unwrap();
        assert_eq!(node.border, UiRect::all(px(3)));
        assert_eq!(node.border_radius, BorderRadius::all(px(4)));
    }
}

/// Nothing is written while nothing changes: no layout is asked for by the rules themselves.
#[test]
fn a_node_is_written_only_when_its_layout_changes() {
    #[derive(Resource, Default)]
    struct Written(usize);

    let (mut app, _) = app_with(UVec2::new(800, 600), vec![under(900, 2)]);
    app.init_resource::<Written>().add_systems(
        Update,
        |nodes: Query<'_, '_, (), (Changed<Node>, With<Responsive>)>,
         mut written: ResMut<'_, Written>| { written.0 += nodes.iter().count() },
    );
    app.update();
    app.world_mut().resource_mut::<Written>().0 = 0;
    settle(&mut app);
    resize(&mut app, UVec2::new(790, 600));
    settle(&mut app);
    assert_eq!(
        app.world().resource::<Written>().0,
        0,
        "the same rule holds"
    );
    resize(&mut app, UVec2::new(1200, 600));
    settle(&mut app);
    assert_eq!(app.world().resource::<Written>().0, 1);
}

#[test]
fn a_hidden_decoration_takes_no_room_and_comes_back() {
    let hides = ResponsiveRule {
        when: Room {
            max_height: Some(300),
            ..Room::default()
        },
        hidden: Some(true),
        ..ResponsiveRule::default()
    };
    let (mut app, child) = app_with(UVec2::new(800, 390), vec![hides]);
    let display = |app: &App| app.world().get::<Node>(child).unwrap().display;
    assert_eq!(display(&app), Display::None);
    resize(&mut app, UVec2::new(800, 400));
    settle(&mut app);
    assert_eq!(display(&app), Display::Flex);
}

/// The keyboard's row stays in sight in a column whose rows get higher; without the keyboard, the
/// scroll is the player's.
#[test]
fn the_focused_row_stays_in_sight_when_its_column_is_laid_out_again() {
    for keyboard in [true, false] {
        let turns = ResponsiveRule {
            direction: Some(Flow::Column),
            ..under(900, 1)
        };
        let (mut app, _) = app_with(UVec2::new(1400, 400), vec![turns.clone()]);
        app.add_plugins(ScrollAreaPlugin)
            .init_resource::<InputFocus>();
        app.insert_resource(InputFocusVisible(keyboard));
        let theme = theme(&app);
        let mut area = Entity::PLACEHOLDER;
        let mut widgets = Vec::new();
        let frame = app
            .world_mut()
            .spawn(Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                ..default()
            })
            .id();
        app.world_mut()
            .commands()
            .entity(frame)
            .with_children(|frame| area = spawn_scroll(frame, (), &theme));
        app.update();
        let layout = Layout {
            responsive: vec![turns],
            ..Layout::default()
        };
        for _ in 0..12 {
            let responsive = Responsive::of(&layout).unwrap();
            let row = (node(&layout, 1.0), responsive, UiRow, ChildOf(area));
            let row = app.world_mut().spawn(row).id();
            for _ in 0..2 {
                let cell = Node {
                    width: px(100),
                    height: px(40),
                    flex_shrink: 0.0,
                    ..default()
                };
                widgets.push(
                    app.world_mut()
                        .spawn((cell, TabIndex(0), ChildOf(row)))
                        .id(),
                );
            }
        }
        settle(&mut app);
        assert!(app.world().entity(area).contains::<ScrollArea>());
        // The eleventh row, out of sight once the rows are twice as high.
        let focused = widgets[20];
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(focused, FocusCause::Navigated);
        settle(&mut app);
        resize(&mut app, UVec2::new(700, 400));
        settle(&mut app);
        let (seen, at) = (bounds(&app, area), bounds(&app, focused));
        let whole = at.min.y >= seen.min.y - 1.0 && at.max.y <= seen.max.y + 1.0;
        assert_eq!(whole, keyboard, "{at:?} in {seen:?}");
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(focused));
    }
}

/// A name half typed, the part of it selected and the cursor are the same on the other side.
#[test]
fn what_is_typed_and_selected_stays() {
    let turns = ResponsiveRule {
        direction: Some(Flow::Column),
        width: Some(Length::Px(320)),
        ..under(900, 2)
    };
    let (mut app, panel) = app_with(UVec2::new(1400, 600), vec![turns]);
    let theme = theme(&app);
    let field = app
        .world_mut()
        .spawn((
            text_field("Viking Bay".to_owned(), false, &theme),
            ChildOf(panel),
        ))
        .id();
    app.init_resource::<InputFocus>();
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(field, FocusCause::Navigated);
    settle(&mut app);
    {
        let mut text = app.world_mut().get_mut::<EditableText>(field).unwrap();
        text.queue_edit(TextEdit::TextEnd(false));
        text.queue_edit(TextEdit::WordLeft(true));
    }
    settle(&mut app);
    let held = |app: &App| {
        let text = app.world().get::<EditableText>(field).unwrap();
        let selection = text.editor.raw_selection();
        (
            text.value().to_string(),
            text.editor.selected_text().map(str::to_owned),
            selection.anchor().index(),
            selection.focus().index(),
        )
    };
    let before = held(&app);
    assert_eq!(before.0, "Viking Bay");
    assert_eq!(before.1.as_deref(), Some("Bay"));
    for width in [900, 1400, 999, 1000, 900] {
        resize(&mut app, UVec2::new(width, 600));
        settle(&mut app);
        assert_eq!(held(&app), before, "{width}");
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
    }
    let direction = app.world().get::<Node>(panel).unwrap().flex_direction;
    assert_eq!(direction, FlexDirection::Column, "it was laid out again");
}
