//! Buttons on a clock of the test's own, ten milliseconds a frame: what is seen at each moment, what an
//! interruption leaves as it was, and what is never touched.

use std::time::Duration;

use bevy::picking::hover::Hovered;
use bevy::time::TimeUpdateStrategy;
use bevy::ui::{InteractionDisabled, Pressed};
use game_content::screens::{ButtonTextures, Curve, Offset};

use super::super::button;
use super::*;
use crate::ui::look::picture;

/// What was written of any button since the last frame: its node, then all the rest.
#[derive(Resource, Default)]
struct Written(usize, usize);

type Painted = Or<(
    Changed<ImageNode>,
    Changed<BackgroundColor>,
    Changed<TextColor>,
    Changed<UiTransform>,
    Changed<Visibility>,
    Changed<Passage>,
)>;

fn count(
    nodes: Query<'_, '_, (), Changed<Node>>,
    painted: Query<'_, '_, (), Painted>,
    mut written: ResMut<'_, Written>,
) {
    *written = Written(nodes.iter().count(), painted.iter().count());
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            10,
        )))
        .init_resource::<InterfaceSettings>()
        .init_resource::<Written>()
        .add_plugins((
            crate::schedule::plugin,
            crate::ui::theme::plugin,
            super::super::plugin,
        ))
        .add_systems(Last, count);
    app.update();
    app
}

/// A button of four textures: 100 ms to light up and back, 50 to sink, and its words go down with it.
fn spawn(app: &mut App) -> Entity {
    let theme = app.world().resource::<UiTheme>().clone();
    let mut images = app.world_mut().resource_mut::<Assets<Image>>();
    let [calm, lit, sunk, grey] = std::array::from_fn(|_| images.add(Image::default()));
    let textures = ButtonTextures {
        normal: "calm".to_owned(),
        hover: Some("lit".to_owned()),
        pressed: Some("sunk".to_owned()),
        disabled: Some("grey".to_owned()),
    };
    let pictures = ButtonPictures::new(&textures, |name| match name {
        "calm" => calm.clone(),
        "lit" => lit.clone(),
        "sunk" => sunk.clone(),
        _ => grey.clone(),
    });
    let bundle = (
        button("go", "Go", &theme),
        picture(calm.clone(), Some(4), 1.0),
        pictures,
    );
    let entity = app.world_mut().spawn(bundle).id();
    let state = |text: &str, y: i16| {
        Some(StateLook {
            text: Some(text.to_owned()),
            shift: Some(Offset { x: 0, y }),
        })
    };
    let states = ButtonStates {
        hover: state("ff0000", 0),
        pressed: state("0000ff", 2),
        disabled: None,
    };
    let motion = ButtonMotion {
        normal: 100,
        hover: 100,
        pressed: 50,
        disabled: 0,
        curve: Curve::Linear,
    };
    give(app.world_mut(), entity, Some(&states), Some(motion));
    app.update();
    entity
}

fn hover(app: &mut App, button: Entity, over: bool) {
    app.world_mut().entity_mut(button).insert(Hovered(over));
}

fn frames(app: &mut App, count: usize) {
    for _ in 0..count {
        app.update();
    }
}

fn shares(app: &App, button: Entity) -> Shares {
    app.world().get::<Passage>(button).unwrap().shares
}

fn assert_near(found: &[f32], wanted: &[f32]) {
    assert_eq!(found.len(), wanted.len());
    let near = std::iter::zip(found, wanted).all(|(found, wanted)| (found - wanted).abs() < 0.001);
    assert!(near, "{found:?}, not {wanted:?}");
}

/// What the eye gets of each texture, from the lowest: what those over it let through.
fn seen(app: &App, button: Entity) -> Vec<f32> {
    let world = app.world();
    let layers = &world.get::<Passage>(button).unwrap().layers;
    let alpha = |layer: &Layer| world.get::<ImageNode>(layer.node).unwrap().color.alpha();
    let mut through = 1.0;
    let mut seen: Vec<f32> = (layers.iter().rev())
        .map(|layer| {
            let own = through * alpha(layer);
            through -= own;
            own
        })
        .collect();
    seen.reverse();
    seen
}

#[test]
fn a_button_lights_up_in_its_time() {
    let mut app = app();
    let button = spawn(&mut app);
    assert_eq!(shares(&app, button), only(ButtonFace::Resting));
    hover(&mut app, button, true);
    frames(&mut app, 5);
    assert_near(&seen(&app, button), &[0.5, 0.5, 0.0, 0.0]);
    let theme = app.world().resource::<UiTheme>().clone();
    let middle = app.world().get::<BackgroundColor>(button).unwrap().0;
    assert_ne!(middle, theme.button);
    assert_ne!(middle, theme.button_hovered);
    // One frame more than its time: ten hundredths of a second add up to a little less than a tenth.
    frames(&mut app, 6);
    assert_eq!(shares(&app, button), only(ButtonFace::Hovered));
    // Exactly the state's own, to the bit.
    assert_eq!(seen(&app, button), [0.0, 1.0, 0.0, 0.0]);
    let world = app.world();
    let shown = world.get::<BackgroundColor>(button).unwrap().0;
    assert_eq!(shown, theme.button_hovered);
    let label = world.get::<Children>(button).unwrap()[0];
    let words = world.get::<TextColor>(label).unwrap().0;
    assert_eq!(words, Color::from(Srgba::hex("ff0000").unwrap()));
}

/// Left half way, it goes back from there in half the time.
#[test]
fn a_passage_left_half_way_comes_back_from_there() {
    let mut app = app();
    let button = spawn(&mut app);
    hover(&mut app, button, true);
    frames(&mut app, 5);
    hover(&mut app, button, false);
    frames(&mut app, 1);
    assert_near(&seen(&app, button), &[0.6, 0.4, 0.0, 0.0]);
    // As above, one more.
    frames(&mut app, 5);
    assert_eq!(shares(&app, button), only(ButtonFace::Resting));
}

/// Whatever states follow one another, however fast: no jump as one is left, what is seen is the shares, and
/// their sum is 1.
#[test]
fn any_interruption_goes_on_from_what_is_seen() {
    let mut app = app();
    let button = spawn(&mut app);
    let mut passage = app
        .world_mut()
        .entity_mut(button)
        .take::<Passage>()
        .unwrap();
    passage.motion.disabled = 80;
    let mut seed = 7_u32;
    for _ in 0..500 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let face = FACES[(seed >> 16) as usize % FACES.len()];
        let before = passage.shares;
        // The very moment it changes.
        passage.advance(face, 0.0, false);
        if passage.lasts > 0.0 {
            assert_near(&passage.shares, &before);
        }
        passage.advance(face, 0.013, false);
        assert_near(&[passage.shares.iter().sum()], &[1.0]);

        let [resting, hovered, pressed, selected, disabled] = passage.shares;
        let opacities: Vec<f32> = passage.opacities().map(|(_, opacity)| opacity).collect();
        let mut through = 1.0;
        let mut seen: Vec<f32> = (opacities.iter().rev())
            .map(|opacity| {
                let own = through * opacity;
                through -= own;
                own
            })
            .collect();
        seen.reverse();
        assert_near(&seen, &[resting, hovered, pressed + selected, disabled]);
    }
}

#[test]
fn a_state_without_a_time_is_there_in_one_frame() {
    let mut app = app();
    let button = spawn(&mut app);
    hover(&mut app, button, true);
    frames(&mut app, 3);
    app.world_mut()
        .entity_mut(button)
        .insert(InteractionDisabled);
    frames(&mut app, 1);
    assert_eq!(shares(&app, button), only(ButtonFace::Disabled));
}

#[test]
fn less_motion_ends_what_moves_and_starts_nothing() {
    let mut app = app();
    let button = spawn(&mut app);
    hover(&mut app, button, true);
    frames(&mut app, 3);
    assert_ne!(shares(&app, button), only(ButtonFace::Hovered));
    app.world_mut()
        .resource_mut::<InterfaceSettings>()
        .less_motion = true;
    frames(&mut app, 1);
    assert_eq!(seen(&app, button), [0.0, 1.0, 0.0, 0.0]);
    hover(&mut app, button, false);
    frames(&mut app, 1);
    assert_eq!(seen(&app, button), [1.0, 0.0, 0.0, 0.0]);
}

/// Pressed, the words go down and the button does not; and nothing over it takes the click.
#[test]
fn only_what_is_inside_moves() {
    let mut app = app();
    let button = spawn(&mut app);
    let label = app.world().get::<Children>(button).unwrap()[0];
    let node = app.world().get::<Node>(button).unwrap().clone();
    app.world_mut()
        .entity_mut(button)
        .insert((Hovered(true), Pressed));
    for _ in 0..8 {
        app.update();
        assert_eq!(
            app.world().resource::<Written>().0,
            0,
            "a node is laid out again"
        );
    }
    let world = app.world();
    assert_eq!(*world.get::<Node>(button).unwrap(), node);
    let place = |entity: Entity| *world.get::<UiTransform>(entity).unwrap();
    assert_eq!(place(button), UiTransform::IDENTITY);
    let down = UiTransform::from_translation(Val2::px(0.0, 2.0));
    assert_eq!(place(label), down);
    for child in world.get::<Children>(button).unwrap() {
        assert_eq!(world.get::<Pickable>(*child), Some(&Pickable::IGNORE));
    }
}

/// Two hundred buttons at rest are written nothing of, and one that lights up touches itself alone.
#[test]
fn buttons_that_have_arrived_are_left_alone() {
    let mut app = app();
    let buttons: Vec<Entity> = (0..200).map(|_| spawn(&mut app)).collect();
    frames(&mut app, 2);
    let written = |app: &App| app.world().resource::<Written>().1;
    assert_eq!(written(&app), 0);
    hover(&mut app, buttons[100], true);
    frames(&mut app, 2);
    // The button, its words, and the texture that comes.
    assert!((1..=4).contains(&written(&app)), "{}", written(&app));
    frames(&mut app, 12);
    assert_eq!(written(&app), 0, "once it has arrived");
}

#[test]
fn a_button_may_go_half_way() {
    let mut app = app();
    let button = spawn(&mut app);
    hover(&mut app, button, true);
    frames(&mut app, 3);
    app.world_mut().entity_mut(button).despawn();
    frames(&mut app, 3);
    let world = app.world_mut();
    assert_eq!(world.query::<&ImageNode>().iter(world).count(), 0);
}
