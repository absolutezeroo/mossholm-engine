//! The crosshair: spawned once in game, centred, hidden while the controls are off, gone with
//! the game.

use bevy::prelude::*;

use super::Crosshair;
use crate::ClientPhase;
use crate::app_state::AppState;
use crate::menu::Pause;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        crate::app_state::plugin,
        crate::ui::theme::plugin,
        super::plugin,
    ))
    // The net plugin's and the menu's in the real app.
    .add_sub_state::<ClientPhase>()
    .add_sub_state::<Pause>();
    app.update();
    app
}

fn phase(app: &mut App, phase: ClientPhase) {
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(phase);
    app.update();
}

fn crosshairs(app: &mut App) -> Vec<(Visibility, Node)> {
    app.world_mut()
        .query_filtered::<(&Visibility, &Node), With<Crosshair>>()
        .iter(app.world())
        .map(|(visibility, node)| (*visibility, node.clone()))
        .collect()
}

#[test]
fn the_crosshair_is_centred_in_game_and_hidden_while_paused() {
    let mut app = app();
    phase(&mut app, ClientPhase::LoadingContent);
    assert!(crosshairs(&mut app).is_empty(), "not before the game");
    phase(&mut app, ClientPhase::InGame);
    let shown = crosshairs(&mut app);
    assert_eq!(shown.len(), 1);
    let (visibility, node) = &shown[0];
    assert_eq!(*visibility, Visibility::Inherited);
    assert_eq!(
        (node.left, node.top),
        (Val::Percent(50.0), Val::Percent(50.0))
    );
    assert_eq!(node.margin.left, Val::Px(-node.width_px() / 2.0));

    app.world_mut()
        .resource_mut::<NextState<Pause>>()
        .set(Pause::Paused);
    app.update();
    assert_eq!(crosshairs(&mut app)[0].0, Visibility::Hidden);
    app.world_mut()
        .resource_mut::<NextState<Pause>>()
        .set(Pause::Running);
    app.update();
    assert_eq!(crosshairs(&mut app)[0].0, Visibility::Inherited);

    phase(&mut app, ClientPhase::Connecting);
    assert!(crosshairs(&mut app).is_empty(), "gone with the game");
}

/// The width a crosshair node was given, in pixels.
trait WidthPx {
    fn width_px(&self) -> f32;
}

impl WidthPx for Node {
    fn width_px(&self) -> f32 {
        match self.width {
            Val::Px(px) => px,
            other => panic!("not in pixels: {other:?}"),
        }
    }
}

/// The shipped crosshair is the pack's 15 × 15 pixel art, with transparency around it (the
/// texture a texture pack replaces).
#[test]
fn the_shipped_crosshair_is_pixel_art_with_transparency() {
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/mossholm/assets/textures/gui/crosshair.png"
    ));
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .unwrap()
        .into_rgba8();
    assert_eq!(image.dimensions(), (15, 15));
    assert_eq!(image.get_pixel(0, 0)[3], 0, "transparent corners");
    assert!(image.get_pixel(7, 7)[3] > 200, "an opaque centre");
    assert_eq!(
        super::CROSSHAIR_TEXTURE,
        "assets/textures/gui/crosshair.png"
    );
}
