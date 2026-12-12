//! The title screen (`AppState::Title`): the game's name, why the last session ended
//! ([`MenuNotice`]), Solo when the binary can start a world ([`SoloAvailable`]), and Quit.
//! Solo only asks ([`PlaySolo`]): the `game` binary starts its integrated server and the
//! session (the client crate never depends on the server, ADR 0018).

use bevy::input_focus::AutoFocus;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use crate::app_state::AppState;
use crate::session::MenuNotice;
use crate::ui::button::button;
use crate::ui::theme::UiTheme;

/// Solo was chosen on the title screen: the binary that offers it ([`SoloAvailable`]) starts
/// its world and enters `AppState::Session`, or leaves a [`MenuNotice`] saying why not.
#[derive(Event, Clone, Copy, Debug, Default)]
pub struct PlaySolo;

/// Inserted by a binary that can start a single-player world (the `game` binary): the title
/// screen then offers Solo.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct SoloAvailable;

/// What a title screen button does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleAction {
    Solo,
    Quit,
}

/// Whether this title screen already asked for Solo: written at once by the observer (its
/// commands, `InteractionDisabled` included, apply later), so a second activation in the
/// same frame asks nothing. Cleared each time the title screen is shown.
#[derive(Resource, Default)]
struct SoloChosen(bool);

pub fn plugin(app: &mut App) {
    app.init_resource::<SoloChosen>()
        .add_systems(OnEnter(AppState::Title), spawn_title)
        .add_observer(on_activate);
}

fn spawn_title(
    mut commands: Commands<'_, '_>,
    mut chosen: ResMut<'_, SoloChosen>,
    theme: Res<'_, UiTheme>,
    notice: Option<Res<'_, MenuNotice>>,
    solo: Option<Res<'_, SoloAvailable>>,
) {
    chosen.0 = false;
    let notice = notice.map(|notice| notice.0.clone());
    let theme = theme.clone();
    commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(theme.gap),
                ..default()
            },
            BackgroundColor(theme.backdrop),
            TabGroup::default(),
            DespawnOnExit(AppState::Title),
        ))
        .with_children(|screen| {
            screen.spawn((
                Text::new("Voxel MMO"),
                TextFont {
                    font_size: FontSize::Px(theme.title_font_size),
                    ..default()
                },
                TextColor(theme.text),
                Node {
                    margin: UiRect::bottom(px(theme.gap * 2.0)),
                    ..default()
                },
            ));
            if let Some(notice) = notice {
                screen.spawn((
                    Text::new(notice),
                    TextFont {
                        font_size: FontSize::Px(theme.notice_font_size),
                        ..default()
                    },
                    TextColor(theme.notice_text),
                    TextLayout::justify(Justify::Center),
                    Node {
                        max_width: px(theme.button_width * 3.0),
                        margin: UiRect::bottom(px(theme.gap)),
                        ..default()
                    },
                ));
            }
            if solo.is_some() {
                screen.spawn((button("solo", "Solo", &theme), TitleAction::Solo, AutoFocus));
            }
            screen.spawn((button("quit", "Quit", &theme), TitleAction::Quit));
        });
}

/// A title button was activated (click, or Enter or Space while focused). Every title button
/// is disabled after Solo: a second click before the session starts asks nothing more.
fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (Entity, &TitleAction, Has<InteractionDisabled>)>,
    state: Res<'_, State<AppState>>,
    mut chosen: ResMut<'_, SoloChosen>,
    mut exit: MessageWriter<'_, AppExit>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((_, action, disabled)) = actions.get(activate.entity) else {
        return;
    };
    // A disabled button never acts, whoever triggered its `Activate`.
    if disabled || chosen.0 || *state.get() != AppState::Title {
        return;
    }
    match action {
        TitleAction::Solo => {
            chosen.0 = true;
            for (button, _, _) in &actions {
                commands.entity(button).insert(InteractionDisabled);
            }
            commands.trigger(PlaySolo);
        }
        TitleAction::Quit => {
            exit.write(AppExit::Success);
        }
    }
}

#[cfg(test)]
mod tests;
