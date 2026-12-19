//! The crosshair: a small plus at the centre of the screen, where the aiming ray goes in both
//! views (`aim`: the ray goes from the camera through the screen centre). Shown in game while
//! the player's controls are on (`input_gate`): hidden by the pause menu, the console, a text
//! field and the F4 free camera, whose aim it would not show. Its size and colours are the UI
//! theme's (`UiTheme`), code values until the art pass.

use bevy::picking::Pickable;
use bevy::prelude::*;

use crate::ClientPhase;
use crate::player::input_gate::PlayerControls;
use crate::ui::theme::UiTheme;

#[cfg(test)]
mod tests;

/// The crosshair's root node.
#[derive(Component)]
pub struct Crosshair;

pub fn plugin(app: &mut App) {
    app.add_systems(OnEnter(ClientPhase::InGame), spawn_crosshair)
        .add_systems(
            Update,
            show_crosshair
                .run_if(in_state(ClientPhase::InGame))
                .run_if(any_with_component::<Crosshair>),
        );
}

/// A square of the theme's size centred on the screen, holding a horizontal and a vertical
/// bar, each outlined so it shows on bright and dark terrain alike; never picked (clicks go
/// to the world).
fn spawn_crosshair(mut commands: Commands<'_, '_>, theme: Res<'_, UiTheme>) {
    let (size, thickness) = (theme.crosshair_size, theme.crosshair_thickness);
    let bar = |width: f32, height: f32| {
        (
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px((size - width) / 2.0),
                top: Val::Px((size - height) / 2.0),
                width: Val::Px(width),
                height: Val::Px(height),
                ..default()
            },
            BackgroundColor(theme.crosshair),
            Outline::new(Val::Px(1.0), Val::ZERO, theme.crosshair_outline),
            Pickable::IGNORE,
        )
    };
    commands
        .spawn((
            Crosshair,
            DespawnOnExit(ClientPhase::InGame),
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
        ))
        .with_children(|root| {
            root.spawn(bar(size, thickness));
            root.spawn(bar(thickness, size));
        });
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
