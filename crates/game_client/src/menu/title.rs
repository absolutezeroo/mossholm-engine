//! The title's main screen (`MenuScreen::Main`): the game's name, why the last session ended
//! ([`MenuNotice`]), Solo when the binary can start a world ([`SoloAvailable`]: it opens the
//! world list, `MenuScreen::Solo`), Multiplayer (`MenuScreen::Multiplayer`), Options
//! (`MenuScreen::Options`), Quit, and in a corner the version of the program.

use bevy::input_focus::AutoFocus;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::MenuScreen;
use crate::session::MenuNotice;
use crate::texts::Texts;
use crate::ui::button::button;
use crate::ui::theme::UiTheme;

/// Inserted by a binary that can start a single-player world (the `game` binary): the title
/// offers Solo, and answers the [`super::SoloRequest`]s.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct SoloAvailable;

/// What a main screen button does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleAction {
    Solo,
    Multiplayer,
    Options,
    Quit,
}

pub fn plugin(app: &mut App) {
    app.add_systems(OnEnter(MenuScreen::Main), spawn_title)
        .add_observer(on_activate);
}

/// A full-screen column of the theme's backdrop, despawned with `screen`.
pub(super) fn screen_root(theme: &UiTheme, screen: MenuScreen) -> impl Bundle {
    screen_root_in(theme, theme.backdrop, DespawnOnExit(screen))
}

/// A full-screen column of `backdrop`, despawned as `despawn` says (a state's exit).
pub(super) fn screen_root_in(
    theme: &UiTheme,
    backdrop: Color,
    despawn: impl Component,
) -> impl Bundle {
    (
        Node {
            width: percent(100),
            // Not `percent(100)`: Bevy lays a root out in a grid row that grows with it, so a
            // list in it would never have to scroll.
            height: vh(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            // In a window too small for the screen, its top stays in sight.
            justify_content: JustifyContent::CenterSafe,
            row_gap: px(theme.gap),
            ..default()
        },
        BackgroundColor(backdrop),
        TabGroup::default(),
        despawn,
    )
}

/// A text line in the theme.
pub(super) fn text(value: impl Into<String>, size: f32, colour: Color) -> impl Bundle {
    (
        Text::new(value),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(colour),
    )
}

fn spawn_title(
    mut commands: Commands<'_, '_>,
    theme: Res<'_, UiTheme>,
    notice: Option<Res<'_, MenuNotice>>,
    solo: Option<Res<'_, SoloAvailable>>,
    texts: Res<'_, Texts>,
) {
    let notice = notice.map(|notice| notice.0.clone());
    let theme = theme.clone();
    let version = match game_content::program_commit() {
        Some(_) => game_content::program_version(),
        None => texts.say(
            "mossholm.menu.development_build",
            &[&env!("CARGO_PKG_VERSION")],
        ),
    };
    commands
        .spawn(screen_root(&theme, MenuScreen::Main))
        .with_children(|screen| {
            screen.spawn((
                text(crate::GAME_TITLE, theme.title_font_size, theme.text),
                Node {
                    margin: UiRect::bottom(px(theme.gap * 2.0)),
                    ..default()
                },
            ));
            if let Some(notice) = notice {
                screen.spawn((
                    text(notice, theme.notice_font_size, theme.notice_text),
                    TextLayout::justify(Justify::Center),
                    Node {
                        max_width: px(theme.button_width * 3.0),
                        margin: UiRect::bottom(px(theme.gap)),
                        ..default()
                    },
                ));
            }
            if solo.is_some() {
                screen.spawn((
                    button("solo", texts.get("mossholm.menu.solo"), &theme),
                    TitleAction::Solo,
                    AutoFocus,
                ));
            }
            screen.spawn((
                button(
                    "multiplayer",
                    texts.get("mossholm.menu.multiplayer"),
                    &theme,
                ),
                TitleAction::Multiplayer,
            ));
            screen.spawn((
                button("options", texts.get("mossholm.menu.options"), &theme),
                TitleAction::Options,
            ));
            screen.spawn((
                button("quit", texts.get("mossholm.menu.quit"), &theme),
                TitleAction::Quit,
            ));
            // What to say when reporting a defect, out of the column's way.
            screen.spawn((
                text(version, theme.small_font_size, theme.faint_text),
                Node {
                    position_type: PositionType::Absolute,
                    right: px(theme.gap),
                    bottom: px(theme.gap),
                    ..default()
                },
            ));
        });
}

/// A main screen button was activated (click, or Enter or Space while focused).
fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (&TitleAction, Has<InteractionDisabled>)>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    mut next: ResMut<'_, NextState<MenuScreen>>,
    mut exit: MessageWriter<'_, AppExit>,
) {
    let Ok((action, disabled)) = actions.get(activate.entity) else {
        return;
    };
    // A disabled button never acts, whoever triggered its `Activate`.
    if disabled || screen.is_none_or(|screen| *screen.get() != MenuScreen::Main) {
        return;
    }
    match action {
        TitleAction::Solo => next.set_if_different(MenuScreen::Solo),
        TitleAction::Multiplayer => next.set_if_different(MenuScreen::Multiplayer),
        TitleAction::Options => next.set_if_different(MenuScreen::Options),
        TitleAction::Quit => {
            exit.write(AppExit::Success);
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
