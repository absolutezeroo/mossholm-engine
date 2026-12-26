//! The title's main screen (`MenuScreen::Main`): the game's name, why the last session ended
//! ([`MenuNotice`]), Solo when the binary can start a world ([`SoloAvailable`]: it opens the
//! world list, `MenuScreen::Solo`), Multiplayer (`MenuScreen::Multiplayer`), Options
//! (`MenuScreen::Options`), Quit, and in a corner the version of the program. Where each is and
//! how it looks is the menu look `title` (`super::look`).

use bevy::input_focus::tab_navigation::TabGroup;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::MenuScreen;
use super::look::{self, Facts, Item, Menus, Parts};
use crate::session::MenuNotice;
use crate::texts::Texts;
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
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    notice: Option<Res<'_, MenuNotice>>,
    solo: Option<Res<'_, SoloAvailable>>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    let solo = solo.is_some();
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        let action = match action {
            "solo" if solo => TitleAction::Solo,
            "multiplayer" => TitleAction::Multiplayer,
            "options" => TitleAction::Options,
            "quit" => TitleAction::Quit,
            _ => return false,
        };
        button.insert(action);
        true
    };
    let facts = Facts {
        holds: &|condition| condition == "solo" && solo,
        act: &act,
        value: &|_| None,
        items: &|_| Vec::new(),
        widget: &|_, _, _| None,
        notice: notice.as_ref().map(|notice| notice.0.as_str()),
        status: None,
        focus: true,
        backdrop: theme.backdrop,
    };
    look::spawn(
        &mut commands,
        "title",
        DespawnOnExit(MenuScreen::Main),
        parts,
        facts,
    );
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
