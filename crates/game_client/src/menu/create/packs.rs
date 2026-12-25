//! What a new world is made of (ADR 0072): the game, asked only when several are installed, and
//! the packs added to it, each a switch, shown only when some fit the game chosen. The binary says
//! what is installed ([`InstalledGames`]); the form sends what was chosen.

use std::collections::BTreeSet;

use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;

use super::Choices;
use crate::menu::title::text;
use crate::texts::Texts;
use crate::ui::cycler::cycler;
use crate::ui::focus::UiRow;
use crate::ui::scroll::spawn_list;
use crate::ui::switch::{show_switch, switch};
use crate::ui::theme::UiTheme;

/// The games a world can be made with, filled by the binary that offers Solo; the first is the
/// one offered. Empty: the form asks nothing, and the binary takes its own.
#[derive(Resource, Clone, Default, Debug, PartialEq, Eq)]
pub struct InstalledGames(pub Vec<GameChoice>);

/// A game pack, and the packs that can be added to it.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct GameChoice {
    pub id: String,
    pub title: String,
    pub add_ons: Vec<AddOnChoice>,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct AddOnChoice {
    pub id: String,
    pub title: String,
}

/// The cycler choosing the game.
#[derive(Component)]
struct GameChooser;

/// The list of the chosen game's packs.
#[derive(Component)]
struct PackRows;

/// The switch of the pack of this id.
#[derive(Component)]
struct PackSwitch(String);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<InstalledGames>()
        .add_observer(on_game)
        .add_observer(on_pack);
}

/// The choosers, for the first game installed; nothing when there is nothing to choose.
pub(super) fn spawn_choosers(
    screen: &mut ChildSpawnerCommands<'_>,
    installed: &InstalledGames,
    texts: &Texts,
    theme: &UiTheme,
) {
    let games = &installed.0;
    if games.len() > 1 {
        let titles = games.iter().map(|game| game.title.clone()).collect();
        screen.spawn(text(
            texts.get("mossholm.create.game"),
            theme.notice_font_size,
            theme.text,
        ));
        screen.spawn((cycler("game", titles, 0, theme), GameChooser));
    }
    if games.iter().all(|game| game.add_ons.is_empty()) {
        return;
    }
    let rows = Node {
        row_gap: px(theme.gap * 0.5),
        ..default()
    };
    let list = spawn_list(screen, PackRows, rows, theme);
    if let Some(game) = games.first() {
        screen
            .commands()
            .entity(list)
            .with_children(|rows| spawn_rows(rows, game, texts, theme));
    }
}

fn spawn_rows(
    rows: &mut ChildSpawnerCommands<'_>,
    game: &GameChoice,
    texts: &Texts,
    theme: &UiTheme,
) {
    if game.add_ons.is_empty() {
        return;
    }
    rows.spawn(text(
        texts.get("mossholm.create.packs"),
        theme.notice_font_size,
        theme.text,
    ));
    for pack in &game.add_ons {
        rows.spawn((
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                column_gap: px(theme.gap),
                ..default()
            },
            UiRow,
        ))
        .with_children(|row| {
            row.spawn(text(pack.title.clone(), theme.row_font_size, theme.text));
            row.spawn((
                switch(format!("pack:{}", pack.id), texts.on_or_off(false), theme),
                PackSwitch(pack.id.clone()),
            ));
        });
    }
}

/// Another game: its own packs, none chosen yet.
fn on_game(
    change: On<'_, '_, ValueChange<usize>>,
    choosers: Query<'_, '_, (), With<GameChooser>>,
    lists: Query<'_, '_, Entity, With<PackRows>>,
    installed: Res<'_, InstalledGames>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    mut choices: ResMut<'_, Choices>,
    mut commands: Commands<'_, '_>,
) {
    if !choosers.contains(change.source) {
        return;
    }
    let Some(game) = installed.0.get(change.value) else {
        return;
    };
    choices.game = Some(game.id.clone());
    choices.packs = BTreeSet::new();
    for list in &lists {
        commands
            .entity(list)
            .despawn_children()
            .with_children(|rows| spawn_rows(rows, game, &texts, &theme));
    }
}

fn on_pack(
    change: On<'_, '_, ValueChange<bool>>,
    switches: Query<'_, '_, &PackSwitch>,
    texts: Res<'_, Texts>,
    mut choices: ResMut<'_, Choices>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(PackSwitch(pack)) = switches.get(change.source) else {
        return;
    };
    if change.value {
        choices.packs.insert(pack.clone());
    } else {
        choices.packs.remove(pack);
    }
    let word = texts.on_or_off(change.value);
    show_switch(&mut commands, change.source, change.value, word);
}
