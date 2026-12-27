//! The tab strip: `bevy_ui_widgets::TabList`, one Tab stop, Left and Right choosing at once.
//! Choosing a tab emits `ValueChange<Option<Entity>>` from the strip; the screen reads the
//! tab's [`UiTab`] and replaces its panel (one panel exists at a time).

use bevy::input_focus::AutoFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::ui_widgets::{
    Activate, ControlOrientation, SelectedTab, Tab, TabActivation, TabList, ValueChange,
};

use super::button::row_face;
use super::focus::UiRow;
use super::theme::UiTheme;

/// A tab, by its place in the strip.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiTab(pub usize);

/// Spawns a strip of `tabs` (`(name, label)`) with the one at `selected` chosen and focused.
pub fn spawn_tabs(
    parent: &mut ChildSpawnerCommands<'_>,
    tabs: &[(&str, &str)],
    selected: usize,
    theme: &UiTheme,
) {
    let mut chosen = None;
    let mut strip = parent.spawn((
        Node {
            column_gap: px(theme.tab_gap),
            // Packs add tabs: a second line rather than tabs off the screen.
            row_gap: px(theme.tab_gap),
            flex_wrap: FlexWrap::Wrap,
            justify_content: JustifyContent::Center,
            // The whole room: a strip exactly as wide as its tabs may send the last one to a second line
            // nobody counted, when their widths are rounded.
            width: percent(100),
            flex_shrink: 0.0,
            ..default()
        },
        TabList {
            orientation: ControlOrientation::Horizontal,
            activation: TabActivation::Automatic,
        },
        UiRow,
    ));
    strip.with_children(|strip| {
        for (place, (name, label)) in tabs.iter().enumerate() {
            let is_chosen = place == selected;
            let mut tab = strip.spawn((
                row_face(
                    (*name).to_owned(),
                    (*label).to_owned(),
                    theme,
                    theme.compact_button_width,
                ),
                Tab,
                TabIndex(if is_chosen { 0 } else { -1 }),
                UiTab(place),
            ));
            if is_chosen {
                tab.insert(AutoFocus);
                chosen = Some(tab.id());
            }
        }
    });
    strip.insert(SelectedTab(chosen)).observe(keep_choice);
}

/// Marks the tab chosen, as Bevy's `tablist_self_update` does, unless the strip is gone: an
/// observer of the whole app runs before the strip's own, and a screen that shows another page
/// may build itself again, its strip with it.
fn keep_choice(change: On<'_, '_, ValueChange<Option<Entity>>>, mut commands: Commands<'_, '_>) {
    // `try_insert` does nothing on a despawned entity, where `insert` is an error.
    commands
        .entity(change.source)
        .try_insert(SelectedTab(change.value));
}

/// Tools activate any named button (`game/menu`): on a tab, that chooses it.
fn choose_on_activate(
    activate: On<'_, '_, Activate>,
    tabs: Query<'_, '_, &ChildOf, With<UiTab>>,
    strips: Query<'_, '_, &SelectedTab>,
    mut commands: Commands<'_, '_>,
) {
    let chosen = Some(activate.entity);
    if let Ok(parent) = tabs.get(activate.entity)
        && strips
            .get(parent.parent())
            .is_ok_and(|selected| selected.0 != chosen)
    {
        commands.trigger(ValueChange::<Option<Entity>> {
            source: parent.parent(),
            value: chosen,
            is_final: true,
        });
    }
}

pub fn plugin(app: &mut App) {
    app.add_observer(choose_on_activate);
}

#[cfg(test)]
mod tests;
