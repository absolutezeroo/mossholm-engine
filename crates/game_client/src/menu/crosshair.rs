//! The crosshair: an image at the centre of the screen, where the aiming ray goes in both
//! views (`aim`: the ray goes from the camera through the screen centre). It is the `crosshair`
//! look of the packs ([`crate::looks`]), the engine pack's a texture, `crosshair` (15 × 15 pixel
//! art drawn twice its size without smoothing), so a texture pack replaces it by giving
//! `assets/textures/gui/crosshair.png`. Shown in game while the player's controls are on
//! (`input_gate`): hidden by the pause menu, the console, a text field and the F4 free camera,
//! whose aim it would not show.

use bevy::prelude::*;

use crate::ClientPhase;
use crate::looks::{self, DrawAgain, DrawnAgain, Facts, Menus, Parts};
use crate::player::input_gate::PlayerControls;
use crate::texts::Texts;
use crate::ui::theme::UiTheme;

#[cfg(test)]
mod tests;

/// The crosshair's root.
#[derive(Component)]
pub(super) struct Crosshair;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Menus>()
        .init_resource::<Texts>()
        .add_systems(OnEnter(ClientPhase::InGame), spawn_crosshair)
        .add_systems(
            DrawAgain,
            spawn_crosshair.run_if(in_state(ClientPhase::InGame)),
        )
        .add_systems(
            Update,
            show_crosshair
                .run_if(in_state(ClientPhase::InGame))
                .run_if(any_with_component::<Crosshair>)
                .in_set(crate::schedule::ClientSet::Ui)
                // After what may move the keyboard focus this frame.
                .after(crate::console::keep_field_focused)
                .after(super::show_lan_status)
                // The stack in hand is no part of it.
                .ambiguous_with(crate::screens::Tooltips),
        );
}

/// The look over the whole window, never picked (clicks go to the world). Without an asset
/// server (headless tests) its image is an empty handle.
fn spawn_crosshair(
    mut commands: Commands<'_, '_>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let despawn = (Crosshair, DespawnOnExit(ClientPhase::InGame), DrawnAgain);
    let facts = Facts::quiet(Color::NONE);
    looks::spawn_over_game(&mut commands, "crosshair", despawn, parts, facts);
}

/// Shows the crosshair only while the player's controls are on.
pub(super) fn show_crosshair(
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
