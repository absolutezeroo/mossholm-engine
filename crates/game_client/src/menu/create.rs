//! The world creation form (`MenuScreen::CreateWorld`): a name (any text, checked
//! again by the binary), an optional seed (digits only, `EditableTextFilter`; empty =
//! random), the mode its players start in (a button, one after the other: for good, ADR 0099), "Allow cheats" (a
//! toggle, what the mode proposes until it is pressed: for good, ADR 0031), what becomes of
//! the stacks of who dies (a toggle, what the game proposes: for good too, ADR 0091), the
//! game and its packs when there is something to choose ([`packs`]),
//! Create (or Enter in a field) and Cancel. Create asks the binary
//! ([`SoloRequest::Create`]) and returns to the world list, which shows the new world, or why
//! it could not be made. Where each piece is and how it looks is `assets/ui/menus/create.ron`
//! (ADR 0079).

mod packs;

use std::collections::{BTreeMap, BTreeSet};

use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::{AutoFocus, FocusedInput};
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use game_content::pack::OnDeath;

use super::MenuScreen;
use super::solo::SoloRequest;
use crate::looks::{
    self, DrawAgain, DrawnAgain, Facts, Item, MenuValue, Menus, Parts, Widget, show_value,
};
use crate::texts::{Said, Texts};
use crate::ui::escape::EscapePresses;
use crate::ui::recall::Step;
use crate::ui::theme::UiTheme;
use packs::{GameChooser, PackSwitch};

pub use packs::{AddOnChoice, GameChoice, InstalledGames, ModeChoice};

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
    /// The mode its players start in, by its id, once the player chose; until then what the game proposes.
    mode: Option<String>,
    /// Whether it will allow cheats, once the player chose; until then what the mode proposes.
    cheats: Option<bool>,
    /// What becomes of the stacks of who dies, once the player chose; until then what the game
    /// proposes.
    on_death: Option<OnDeath>,
    /// Its game pack; `None` when the binary named none ([`InstalledGames`]).
    game: Option<String>,
    /// The packs added to it, by id.
    packs: BTreeSet<String>,
}

impl Choices {
    fn chosen_game<'a>(&self, installed: &'a InstalledGames) -> Option<&'a GameChoice> {
        (installed.0.iter()).find(|game| self.game.as_ref() == Some(&game.id))
    }

    /// The modes of the game and of the packs added to it, each once, by id.
    fn modes<'a>(&self, installed: &'a InstalledGames) -> Vec<&'a ModeChoice> {
        let game = self.chosen_game(installed);
        let packs = (game.into_iter().flat_map(|game| &game.add_ons))
            .filter(|pack| self.packs.contains(&pack.id))
            .flat_map(|pack| &pack.modes);
        let own = game.into_iter().flat_map(|game| &game.modes);
        let all: BTreeMap<&str, &ModeChoice> = own
            .chain(packs)
            .map(|mode| (mode.id.as_str(), mode))
            .collect();
        all.into_values().collect()
    }

    /// The mode the world would be made in now; `None` for a game without any.
    fn mode<'a>(&self, installed: &'a InstalledGames) -> Option<&'a ModeChoice> {
        let modes = self.modes(installed);
        let named = |id: Option<&String>| {
            id.and_then(|id| modes.iter().copied().find(|mode| mode.id == *id))
        };
        let first = || self.chosen_game(installed)?.first_mode.as_ref();
        named(self.mode.as_ref()).or_else(|| named(first()))
    }

    /// The mode after the one it would be made in now.
    fn next_mode(&self, installed: &InstalledGames) -> Option<String> {
        let modes = self.modes(installed);
        let now = self.mode(installed);
        let place = now.and_then(|now| modes.iter().position(|mode| mode.id == now.id));
        let next = place.map_or(0, |place| place + 1);
        modes
            .get(next)
            .or(modes.first())
            .map(|mode| mode.id.clone())
    }

    /// Whether it would allow cheats, as it would be made now.
    fn cheats(&self, installed: &InstalledGames) -> bool {
        let proposed = || {
            self.mode(installed)
                .is_some_and(|mode| mode.proposes_cheats)
        };
        self.cheats.unwrap_or_else(proposed)
    }

    /// What becomes of the stacks of who dies in the world, as it would be made now.
    fn on_death(&self, installed: &InstalledGames) -> OnDeath {
        let game = self.chosen_game(installed);
        let proposed = || game.map(|game| game.on_death).unwrap_or_default();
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

/// The label of the button for the mode.
fn mode_label(mode: Option<&ModeChoice>, texts: &Texts) -> String {
    mode.map_or_else(
        || texts.get("mossholm.create.no_mode"),
        |mode| {
            let name = texts.name("mode", &mode.id);
            texts.say("mossholm.create.mode", &[&name])
        },
    )
}

/// What the text `pack.mode.name.about` says of the mode, nothing without.
fn mode_note(mode: Option<&ModeChoice>, texts: &Texts) -> String {
    mode.and_then(|mode| mode.id.split_once(':'))
        .and_then(|(pack, name)| texts.find(&format!("{pack}.mode.{name}.about")))
        .unwrap_or_default()
}

/// Says the mode the world would be made in, and the cheats it proposes.
fn show_mode(
    values: &mut Query<'_, '_, (&MenuValue, &mut Text)>,
    choices: &Choices,
    installed: &InstalledGames,
    texts: &Texts,
) {
    let mode = choices.mode(installed);
    show_value(values, "mode", &mode_label(mode, texts));
    show_value(values, "mode-note", &mode_note(mode, texts));
    show_value(
        values,
        "cheats",
        &cheats_label(choices.cheats(installed), texts),
    );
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
    NextMode,
    ToggleCheats,
    ToggleOnDeath,
    Create,
    Cancel,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Submitted>()
        .init_resource::<Choices>()
        .add_plugins(packs::plugin)
        .add_systems(OnEnter(MenuScreen::CreateWorld), (start, open_form).chain())
        .add_systems(
            DrawAgain,
            open_form.run_if(in_state(MenuScreen::CreateWorld)),
        )
        .add_observer(on_activate)
        .add_observer(submit_on_enter);
}

/// Nothing is chosen yet, but the first game.
fn start(
    mut submitted: ResMut<'_, Submitted>,
    mut choices: ResMut<'_, Choices>,
    installed: Res<'_, InstalledGames>,
) {
    submitted.0 = false;
    *choices = Choices {
        game: installed.0.first().map(|game| game.id.clone()),
        ..Choices::default()
    };
}

fn open_form(
    mut commands: Commands<'_, '_>,
    choices: Res<'_, Choices>,
    installed: Res<'_, InstalledGames>,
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
            "mode" => button.insert(CreateAction::NextMode),
            "allow-cheats" => button.insert(CreateAction::ToggleCheats),
            "on-death" => button.insert(CreateAction::ToggleOnDeath),
            "create" => button.insert(CreateAction::Create),
            "cancel" => button.insert((CreateAction::Cancel, EscapePresses::Screen)),
            _ => return false,
        };
        true
    };
    let value = |name: &str| match name {
        "mode" => Some(mode_label(choices.mode(installed), texts)),
        "mode-note" => Some(mode_note(choices.mode(installed), texts)),
        "cheats" => Some(cheats_label(choices.cheats(installed), texts)),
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
        long: None,
        widget: &widget,
        notice: None,
        status: None,
        focus: false,
        backdrop: parts.theme.backdrop,
    };
    match column {
        Some(column) => looks::refill(commands, column, "create", parts, facts),
        None => {
            let despawn = (
                DespawnOnExit(MenuScreen::CreateWorld),
                Step("create"),
                DrawnAgain,
            );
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
    (choices, installed): (&Choices, &InstalledGames),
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
                allow_cheats: choices.cheats(installed),
                mode: choices.mode(installed).map(|mode| mode.id.clone()),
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
        CreateAction::NextMode => {
            choices.mode = choices.next_mode(&installed);
            show_mode(&mut values, &choices, &installed, &texts);
        }
        CreateAction::ToggleCheats => {
            let other = !choices.cheats(&installed);
            choices.cheats = Some(other);
            show_value(&mut values, "cheats", &cheats_label(other, &texts));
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
            (&choices, &installed),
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
    (installed, choices): (Res<'_, InstalledGames>, Res<'_, Choices>),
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
        (&choices, &installed),
        &fields,
        &mut values,
        &mut next,
        &texts,
        &mut commands,
    );
}

#[cfg(test)]
mod tests;
