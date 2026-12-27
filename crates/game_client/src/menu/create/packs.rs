//! What a new world is made of (ADR 0072): the game, asked only when several are installed, and
//! the packs added to it, each a switch, shown only when some fit the game chosen. The binary says
//! what is installed ([`InstalledGames`]); the form sends what was chosen.

use std::collections::BTreeSet;

use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;
use game_content::pack::OnDeath;

use super::Choices;
use crate::looks::{MenuScroll, MenuValue, Menus, Parts, show_value};
use crate::texts::Texts;
use crate::ui::switch::show_switch;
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
    /// What it proposes for the stacks of who dies.
    pub on_death: OnDeath,
    /// The modes it has (ADR 0099), itself or by what it depends on.
    pub modes: Vec<ModeChoice>,
    /// The one it proposes, by its id.
    pub first_mode: Option<String>,
    pub add_ons: Vec<AddOnChoice>,
}

/// A mode the players of a world can start in.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct ModeChoice {
    /// Its full name, `pack:name`.
    pub id: String,
    /// Whether a world in it is proposed with cheats.
    pub proposes_cheats: bool,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct AddOnChoice {
    pub id: String,
    pub title: String,
    /// The modes it brings.
    pub modes: Vec<ModeChoice>,
}

/// The cycler choosing the game.
#[derive(Component)]
pub(super) struct GameChooser;

/// The switch of the pack of this id.
#[derive(Component)]
pub(super) struct PackSwitch(pub String);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<InstalledGames>()
        .add_observer(on_game)
        .add_observer(on_pack);
}

/// Another game: its own packs, none chosen yet.
fn on_game(
    change: On<'_, '_, ValueChange<usize>>,
    choosers: Query<'_, '_, (), With<GameChooser>>,
    columns: Query<'_, '_, Entity, With<MenuScroll>>,
    mut values: Query<'_, '_, (&MenuValue, &mut Text)>,
    installed: Res<'_, InstalledGames>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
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
    let on_death = super::on_death_label(choices.on_death(&installed), &texts);
    show_value(&mut values, "on-death", &on_death);
    super::show_mode(&mut values, &choices, &installed, &texts);
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    for column in &columns {
        super::draw(&mut commands, Some(column), &installed, &choices, parts);
    }
}

fn on_pack(
    change: On<'_, '_, ValueChange<bool>>,
    switches: Query<'_, '_, &PackSwitch>,
    mut values: Query<'_, '_, (&MenuValue, &mut Text)>,
    installed: Res<'_, InstalledGames>,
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
    // The mode chosen may have gone with its pack.
    super::show_mode(&mut values, &choices, &installed, &texts);
    let word = texts.on_or_off(change.value);
    show_switch(&mut commands, change.source, change.value, word);
}
