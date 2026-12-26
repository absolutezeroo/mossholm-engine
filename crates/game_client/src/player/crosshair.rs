//! The crosshair: an image at the centre of the screen, where the aiming ray goes in both
//! views (`aim`: the ray goes from the camera through the screen centre). Like Minecraft's,
//! it is a texture of the client's pack, [`CROSSHAIR_TEXTURE`] (15 × 15 pixel art drawn
//! `UiTheme::crosshair_size` wide without smoothing), so a texture pack replaces it by giving
//! a file at that path. Shown in game while the player's controls are on (`input_gate`):
//! hidden by the pause menu, the console, a text field and the F4 free camera, whose aim it
//! would not show.

use bevy::image::{ImageLoaderSettings, ImageSampler};
use bevy::picking::Pickable;
use bevy::prelude::*;
use game_content::pack::ENGINE_PACK_ID;

use crate::ClientPhase;
use crate::player::input_gate::PlayerControls;
use crate::ui::theme::UiTheme;

#[cfg(test)]
mod tests;

/// The crosshair's file inside the engine pack (the asset server's root is the content folder:
/// read as `<pack>/<this>`).
pub const CROSSHAIR_TEXTURE: &str = "assets/textures/gui/crosshair.png";

/// The crosshair's node.
#[derive(Component)]
pub struct Crosshair;

pub fn plugin(app: &mut App) {
    app.add_systems(OnEnter(ClientPhase::InGame), spawn_crosshair)
        .add_systems(
            Update,
            show_crosshair
                .run_if(in_state(ClientPhase::InGame))
                .run_if(any_with_component::<Crosshair>)
                .in_set(crate::schedule::ClientSet::Ui)
                // After what may move the keyboard focus this frame.
                .after(crate::console::keep_field_focused)
                .after(crate::menu::show_lan_status),
        );
}

/// The crosshair image, `UiTheme::crosshair_size` wide, centred on the screen; never picked
/// (clicks go to the world). Without an asset server (headless tests) the node has no image.
fn spawn_crosshair(
    mut commands: Commands<'_, '_>,
    theme: Res<'_, UiTheme>,
    server: Option<Res<'_, AssetServer>>,
) {
    let image = server.map_or_else(Handle::default, |server| {
        // Pixel art: scaled without smoothing, as the block textures' nearest look.
        server
            .load_builder()
            .with_settings(|settings: &mut ImageLoaderSettings| {
                settings.sampler = ImageSampler::nearest();
            })
            .load(format!("{ENGINE_PACK_ID}/{CROSSHAIR_TEXTURE}"))
    });
    let size = theme.crosshair_size;
    commands.spawn((
        Crosshair,
        DespawnOnExit(ClientPhase::InGame),
        ImageNode::new(image),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.0),
            top: Val::Percent(50.0),
            width: Val::Px(size),
            height: Val::Px(size),
            margin: UiRect {
                left: Val::Px(-size / 2.0),
                top: Val::Px(-size / 2.0),
                ..default()
            },
            ..default()
        },
        Pickable::IGNORE,
    ));
}

/// Shows the crosshair only while the player's controls are on.
fn show_crosshair(
    controls: PlayerControls<'_, '_>,
    mut crosshairs: Query<'_, '_, &mut Visibility, With<Crosshair>>,
) {
    let wanted = if controls.active() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut crosshairs {
        visibility.set_if_neq(wanted);
    }
}
