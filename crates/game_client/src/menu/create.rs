//! The world creation form (`MenuScreen::CreateWorld`): a name (any text, checked
//! again by the binary), an optional seed (digits only, `EditableTextFilter`; empty =
//! random), "Allow cheats" (a toggle, off by default: chosen for good, ADR 0031), what becomes of
//! the stacks of who dies (a toggle, what the game proposes: for good too, ADR 0091), the
//! game and its packs when there is something to choose ([`packs`]),
//! Create (or Enter in a field) and Cancel. Create asks the binary
//! ([`SoloRequest::Create`]) and returns to the world list, which shows the new world, or why
//! it could not be made. Where each piece is and how it looks is `assets/ui/menus/create.ron`
//! (ADR 0079).

mod packs;

use std::collections::BTreeSet;

use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::{AutoFocus, FocusedInput};
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use game_content::pack::OnDeath;

use super::MenuScreen;
use super::escape::EscapePresses;
use super::solo::SoloRequest;
use crate::looks::{self, Facts, Item, MenuValue, Menus, Parts, Widget, show_value};
use crate::texts::{Said, Texts};
use crate::ui::theme::UiTheme;
use packs::{GameChooser, PackSwitch};

pub use packs::{AddOnChoice, GameChoice, InstalledGames};

/// Longest world name typed, in characters (the store's own limit, `MAX_DISPLAY_NAME_CHARS`).
pub const NAME_CHARS: usize = 32;
/// Longest seed typed: `u64::MAX` has 20 digits.
const SEED_DIGITS: usize = 20;

/// A form field, by name: tools fill it (`game/menu`'s `fill`) and the form reads it.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct UiField {
    pub name: &'static str,
}

/// Whether this visit of the form already sent it: written at once (the screen changes the
/// next frame), so Enter and a click in one frame create one world, not two.
#[derive(Resource, Default)]
struct Submitted(bool);

/// What was chosen for the world being made, beside the fields: anew on every visit.
#[derive(Resource, Default)]
struct Choices {
    /// Whether it will allow cheats.
    cheats: bool,
    /// What becomes of the stacks of who dies, once the player chose; until then what the game
    /// proposes.
    on_death: Option<OnDeath>,
    /// Its game pack; `None` when the binary named none ([`InstalledGames`]).
    game: Option<String>,
    /// The packs added to it, by id.
    packs: BTreeSet<String>,
}

impl Choices {
    /// What becomes of the stacks of who dies in the world, as it would be made now.
    fn on_death(&self, installed: &InstalledGames) -> OnDeath {
        let proposed = || {
            let mut games = installed.0.iter();
            let game = games.find(|game| self.game.as_ref() == Some(&game.id));
            game.map(|game| game.on_death).unwrap_or_default()
        };
        self.on_death.unwrap_or_else(proposed)
    }
}

/// The label of the toggle for the stacks of who dies.
fn on_death_label(on_death: OnDeath, texts: &Texts) -> String {
    texts.get(match on_death {
        OnDeath::Drop => "mossholm.create.on_death_drop",
        OnDeath::Keep => "mossholm.create.on_death_keep",
    })
}

/// The cheats toggle's label.
fn cheats_label(allowed: bool, texts: &Texts) -> String {
    texts.get(if allowed {
        "mossholm.create.cheats_on"
    } else {
        "mossholm.create.cheats_off"
    })
}

/// What a form button does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum CreateAction {
    ToggleCheats,
    ToggleOnDeath,
    Create,
    Cancel,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Submitted>()
        .init_resource::<Choices>()
        .add_plugins(packs::plugin)
        .add_systems(OnEnter(MenuScreen::CreateWorld), open_form)
        .add_observer(on_activate)
        .add_observer(submit_on_enter);
}

fn open_form(
    mut commands: Commands<'_, '_>,
    mut submitted: ResMut<'_, Submitted>,
    mut choices: ResMut<'_, Choices>,
    installed: Res<'_, InstalledGames>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    submitted.0 = false;
    *choices = Choices {
        game: installed.0.first().map(|game| game.id.clone()),
        ..Choices::default()
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    draw(&mut commands, None, &installed, &choices, parts);
}

/// Builds the form from its look, or only what changes of it with the game in `column`.
fn draw(
    commands: &mut Commands<'_, '_>,
    column: Option<Entity>,
    installed: &InstalledGames,
    choices: &Choices,
    parts: Parts<'_>,
) {
    let texts = parts.texts;
    let games = &installed.0;
    let chosen = games
        .iter()
        .position(|game| choices.game.as_ref() == Some(&game.id))
        .unwrap_or(0);
    let add_ons = games
        .get(chosen)
        .map(|game| game.add_ons.as_slice())
        .unwrap_or_default();
    let holds = |condition: &str| match condition {
        "games" => games.len() > 1,
        "add-ons" => !add_ons.is_empty(),
        _ => false,
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        match action {
            "allow-cheats" => button.insert(CreateAction::ToggleCheats),
            "on-death" => button.insert(CreateAction::ToggleOnDeath),
            "create" => button.insert(CreateAction::Create),
            "cancel" => button.insert((CreateAction::Cancel, EscapePresses::Screen)),
            _ => return false,
        };
        true
    };
    let value = |name: &str| match name {
        "cheats" => Some(cheats_label(choices.cheats, texts)),
        "on-death" => Some(on_death_label(choices.on_death(installed), texts)),
        // Nothing to say until the form is sent.
        "error" => Some(String::new()),
        _ => None,
    };
    let items = |name: &str| -> Vec<Item> {
        if name != "packs" {
            return Vec::new();
        }
        add_ons
            .iter()
            .map(|pack| Item {
                id: pack.id.clone(),
                values: vec![("name", pack.title.clone())],
                ..Item::default()
            })
            .collect()
    };
    let widget =
        |entity: &mut EntityCommands<'_>, of: &str, item: Option<&Item>| -> Option<Widget> {
            match of {
                "world-name" => {
                    entity.insert((UiField { name: "world-name" }, AutoFocus));
                    Some(Widget::TextField {
                        initial: texts.get("mossholm.create.default_name"),
                        max: NAME_CHARS,
                    })
                }
                "seed" => {
                    let digits = EditableTextFilter::new(|c| c.is_ascii_digit());
                    entity.insert((UiField { name: "seed" }, digits));
                    Some(Widget::TextField {
                        initial: String::new(),
                        max: SEED_DIGITS,
                    })
                }
                "game" => {
                    entity.insert(GameChooser);
                    Some(Widget::Cycler {
                        choices: games.iter().map(|game| game.title.clone()).collect(),
                        selected: chosen,
                    })
                }
                "pack" => {
                    let id = &item?.id;
                    let on = choices.packs.contains(id);
                    entity.insert(PackSwitch(id.clone()));
                    Some(Widget::Switch {
                        on,
                        word: texts.on_or_off(on),
                    })
                }
                _ => None,
            }
        };
    let facts = Facts {
        holds: &holds,
        act: &act,
        value: &value,
        items: &items,
        widget: &widget,
        notice: None,
        status: None,
        focus: false,
        backdrop: parts.theme.backdrop,
    };
    match column {
        Some(column) => looks::refill(commands, column, "create", parts, facts),
        None => {
            let despawn = DespawnOnExit(MenuScreen::CreateWorld);
            looks::spawn(commands, "create", despawn, parts, facts);
        }
    }
}

/// The form's values, checked: the name trimmed and not empty (the binary checks the rest),
/// the seed empty or a `u64`.
pub fn read_form(name: &str, seed: &str) -> Result<(String, Option<u64>), Said> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Said::text("mossholm.create.no_name"));
    }
    let seed = seed.trim();
    let seed = if seed.is_empty() {
        None
    } else {
        Some(
            seed.parse::<u64>()
                .map_err(|_| Said::with("mossholm.create.bad_seed", &[&u64::MAX]))?,
        )
    };
    Ok((name.to_owned(), seed))
}

/// Sends the form, or says why not.
fn submit(
    submitted: &mut Submitted,
    choices: &Choices,
    fields: &Query<'_, '_, (&UiField, &EditableText)>,
    values: &mut Query<'_, '_, (&MenuValue, &mut Text)>,
    next: &mut NextState<MenuScreen>,
    texts: &Texts,
    commands: &mut Commands<'_, '_>,
) {
    let typed = |name: &str| {
        fields
            .iter()
            .find(|(field, _)| field.name == name)
            .map(|(_, text)| text.value().to_string())
            .unwrap_or_default()
    };
    if submitted.0 {
        return;
    }
    match read_form(&typed("world-name"), &typed("seed")) {
        Ok((name, seed)) => {
            submitted.0 = true;
            commands.trigger(SoloRequest::Create {
                name,
                seed,
                allow_cheats: choices.cheats,
                on_death: choices.on_death,
                game: choices.game.clone(),
                packs: choices.packs.iter().cloned().collect(),
            });
            next.set_if_different(MenuScreen::Solo);
        }
        Err(reason) => show_value(values, "error", &reason.word(texts)),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy observer: each argument is a query or a resource it reads"
)]
fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (&CreateAction, Has<InteractionDisabled>)>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    fields: Query<'_, '_, (&UiField, &EditableText)>,
    mut values: Query<'_, '_, (&MenuValue, &mut Text)>,
    (installed, mut choices): (Res<'_, InstalledGames>, ResMut<'_, Choices>),
    mut submitted: ResMut<'_, Submitted>,
    mut next: ResMut<'_, NextState<MenuScreen>>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((action, disabled)) = actions.get(activate.entity) else {
        return;
    };
    if disabled || screen.is_none_or(|screen| *screen.get() != MenuScreen::CreateWorld) {
        return;
    }
    match action {
        CreateAction::ToggleCheats => {
            choices.cheats = !choices.cheats;
            show_value(&mut values, "cheats", &cheats_label(choices.cheats, &texts));
        }
        CreateAction::ToggleOnDeath => {
            let other = match choices.on_death(&installed) {
                OnDeath::Drop => OnDeath::Keep,
                OnDeath::Keep => OnDeath::Drop,
            };
            choices.on_death = Some(other);
            show_value(&mut values, "on-death", &on_death_label(other, &texts));
        }
        CreateAction::Create => submit(
            &mut submitted,
            &choices,
            &fields,
            &mut values,
            &mut next,
            &texts,
            &mut commands,
        ),
        CreateAction::Cancel => next.set_if_different(MenuScreen::Solo),
    }
}

/// Enter in a field sends the form (a one-line `TextInput` lets Enter through).
fn submit_on_enter(
    input: On<'_, '_, FocusedInput<KeyboardInput>>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    fields: Query<'_, '_, (&UiField, &EditableText)>,
    mut values: Query<'_, '_, (&MenuValue, &mut Text)>,
    choices: Res<'_, Choices>,
    mut submitted: ResMut<'_, Submitted>,
    mut next: ResMut<'_, NextState<MenuScreen>>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    let key = &input.input;
    // Once, at the field itself (the event then bubbles up its parents).
    if input.event_target() != input.focused_entity
        || !fields.contains(input.focused_entity)
        || !matches!(key.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
        || key.state != ButtonState::Pressed
        || key.repeat
        || screen.is_none_or(|screen| *screen.get() != MenuScreen::CreateWorld)
    {
        return;
    }
    submit(
        &mut submitted,
        &choices,
        &fields,
        &mut values,
        &mut next,
        &texts,
        &mut commands,
    );
}

#[cfg(test)]
mod tests;
