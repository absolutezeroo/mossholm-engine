//! A button through its states: what it shows, and what must not move meanwhile.

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::ui::widget::NodeImageMode;

use super::super::super::look::{image, picture};
use super::super::super::test_support::{add_layout, bounds, focus_on, kit_app, theme};
use super::super::button;
use super::*;

fn textures(hover: Option<&str>, pressed: Option<&str>, disabled: Option<&str>) -> ButtonTextures {
    let own = |name: Option<&str>| name.map(str::to_owned);
    ButtonTextures {
        normal: "calm".to_owned(),
        hover: own(hover),
        pressed: own(pressed),
        disabled: own(disabled),
    }
}

/// Puts `entity` in a state, then runs what follows the picking, which would take the hover back.
fn show(app: &mut App, entity: Entity, (disabled, pressed, hovered): (bool, bool, bool)) {
    let mut button = app.world_mut().entity_mut(entity);
    button.insert(Hovered(hovered));
    if disabled {
        button.insert(InteractionDisabled);
    } else {
        button.remove::<InteractionDisabled>();
    }
    if pressed {
        button.insert(Pressed);
    } else {
        button.remove::<Pressed>();
    }
    app.world_mut().run_schedule(Update);
    app.world_mut().run_schedule(PostUpdate);
}

/// The file name of the texture `entity` shows.
fn shown(app: &App, entity: Entity) -> String {
    let node = app.world().get::<ImageNode>(entity).unwrap();
    let path = node.image.path().expect("a texture of a file");
    path.path()
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}

/// A button wearing `textures`, laid out by Bevy.
fn dressed(textures: &ButtonTextures) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins((crate::ui::theme::plugin, super::super::plugin));
    add_layout(&mut app, UVec2::new(1280, 720));
    let theme = theme(&app);
    let server = app.world().resource::<AssetServer>().clone();
    let load = |name: &str| image(Some(&server), "", "ns", name);
    let bundle = (
        button("go", "Go", &theme),
        picture(load(&textures.normal), Some(4), 1.0),
        ButtonPictures::new(textures, load),
    );
    let entity = app.world_mut().spawn(bundle).id();
    app.update();
    (app, entity)
}

const RESTING: (bool, bool, bool) = (false, false, false);
const HOVERED: (bool, bool, bool) = (false, false, true);
const PRESSED: (bool, bool, bool) = (false, true, true);
const DISABLED: (bool, bool, bool) = (true, true, true);

#[test]
fn disabled_goes_before_pressed_and_pressed_before_hovered() {
    for disabled in [false, true] {
        for pressed in [false, true] {
            for selected in [false, true] {
                for hovered in [false, true] {
                    let wanted = match (disabled, pressed, selected, hovered) {
                        (true, _, _, _) => ButtonFace::Disabled,
                        (false, true, _, _) => ButtonFace::Pressed,
                        (false, false, true, _) => ButtonFace::Selected,
                        (false, false, false, true) => ButtonFace::Hovered,
                        (false, false, false, false) => ButtonFace::Resting,
                    };
                    let found = ButtonFace::of(disabled, pressed, selected, hovered);
                    assert_eq!(found, wanted);
                }
            }
        }
    }
}

#[test]
fn each_state_shows_its_texture_and_one_left_out_the_normal_one() {
    for (textures, wanted) in [
        (
            textures(Some("lit"), Some("sunk"), Some("grey")),
            ["calm", "lit", "sunk", "grey"],
        ),
        (
            textures(None, Some("sunk"), None),
            ["calm", "calm", "sunk", "calm"],
        ),
        (textures(None, None, None), ["calm"; 4]),
    ] {
        let (mut app, entity) = dressed(&textures);
        for (state, wanted) in [RESTING, HOVERED, PRESSED, DISABLED]
            .into_iter()
            .zip(wanted)
        {
            show(&mut app, entity, state);
            assert_eq!(shown(&app, entity), wanted, "{state:?} of {textures:?}");
        }
        show(&mut app, entity, RESTING);
        assert_eq!(shown(&app, entity), "calm", "back at rest");
    }
}

/// What a click falls on stays where it is, the label too; the nine-slice holds for every texture; and
/// a state only shows what the button held before it.
#[test]
fn a_state_changes_nothing_but_the_picture() {
    let (mut app, entity) = dressed(&textures(Some("lit"), Some("sunk"), Some("grey")));
    let label = app.world().get::<Children>(entity).unwrap()[0];
    let at = (bounds(&app, entity), bounds(&app, label));
    assert!(at.0.width() > 0.0);
    let held: Vec<AssetId<Image>> = {
        let pictures = app.world().get::<ButtonPictures>(entity).unwrap();
        [
            &pictures.resting,
            &pictures.hovered,
            &pictures.pressed,
            &pictures.disabled,
        ]
        .map(Handle::id)
        .to_vec()
    };
    let entities = app.world().entities().count_spawned();
    let mode = app
        .world()
        .get::<ImageNode>(entity)
        .unwrap()
        .image_mode
        .clone();
    assert!(matches!(&mode, NodeImageMode::Sliced(slicer) if slicer.border.min_inset.x == 4.0));
    for state in [HOVERED, PRESSED, DISABLED, RESTING] {
        show(&mut app, entity, state);
        assert_eq!((bounds(&app, entity), bounds(&app, label)), at, "{state:?}");
        assert_eq!(app.world().get::<Children>(entity).unwrap()[0], label);
        let node = app.world().get::<ImageNode>(entity).unwrap();
        assert_eq!(node.image_mode, mode, "{state:?}");
        assert!(held.contains(&node.image.id()), "{state:?}");
        assert_eq!(
            app.world().entities().count_spawned(),
            entities,
            "{state:?}"
        );
    }
}

/// The keyboard's focus and the mouse are apart: the focused button is outlined in every state, and
/// neither takes the other's mark.
#[test]
fn the_focus_and_the_hover_are_apart() {
    let mut app = kit_app();
    let theme = theme(&app);
    let focused = app.world_mut().spawn(button("a", "A", &theme)).id();
    let other = app.world_mut().spawn(button("b", "B", &theme)).id();
    assert!(app.world().get::<TabIndex>(focused).is_some());
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocusVisible>()
        .0 = true;
    focus_on(&mut app, focused);
    let face = |app: &App, entity: Entity| *app.world().get::<ButtonFace>(entity).unwrap();
    assert_eq!(
        face(&app, focused),
        ButtonFace::Resting,
        "focus is no state"
    );
    show(&mut app, other, HOVERED);
    assert_eq!(face(&app, other), ButtonFace::Hovered);
    assert!(app.world().get::<Outline>(other).is_none());
    for state in [HOVERED, PRESSED, DISABLED, RESTING] {
        show(&mut app, focused, state);
        assert!(app.world().get::<Outline>(focused).is_some(), "{state:?}");
        assert_eq!(crate::ui::test_support::focused(&app), Some(focused));
    }
}
