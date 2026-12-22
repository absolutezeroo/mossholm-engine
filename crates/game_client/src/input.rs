//! The player's actions and the keys that trigger them (ADR 0049, stage O-9 of
//! `docs/specs/options-menu.md`): what reads an input for the player names an action
//! ([`Actions`]), never a key.
//!
//! - An action is a **name** (`mossholm.jump`), not a Rust type: `bevy_enhanced_input` sees one
//!   type of action, spawned once per [`ActionMeta`], so an action declared as data (a mod's,
//!   stage O-13) needs no code here.
//! - [`KeyBindings`] is the `keys` section of `client.ron`: only what the player changed. An
//!   entry that cannot be read leaves its action on its default keys, with a warning; the name
//!   of an unknown action is kept (its mod may come back).
//! - [`Keymap`] is the outcome, the triggers of every action, handed to the crate at start-up
//!   and on each change (from the next frame).
//!
//! The actions are evaluated in `PreUpdate`, after the F3 chords and the console have hidden
//! their keys. They say what is pressed, not whether the player may act: their readers keep
//! running under `player::input_gate::player_controls_active`. Escape, F4, the F3 chords and
//! the console's `/` are not actions.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::input::InputSystems;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::InputFocusSystems;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{
    Action, ActionEvents, ActionOf, Binding, BindingOf, Bindings, EnhancedInputPlugin,
    EnhancedInputSystems, InputAction, InputContextAppExt as _, TriggerState,
};
use serde::{Deserialize, Serialize};

pub mod action;
pub mod label;
pub mod trigger;

use action::ActionMeta;
use trigger::Trigger;

/// The one context: every action of the game (the menus read the interface's own keys).
#[derive(Component)]
struct InGame;

/// The one type of action: which one it is, its entity says ([`ActionEntities`]).
#[derive(InputAction)]
#[action_output(bool)]
struct Pressed;

/// The `keys` section (INV-22): the keys the player changed, by action name.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct KeyBindings {
    pub bindings: BTreeMap<String, KeyNames>,
}

impl KeyBindings {
    /// Gives `action` these keys; its default ones are no change, so they are not written.
    pub fn set(&mut self, action: &ActionMeta, triggers: &[Trigger]) {
        if triggers == action.defaults {
            self.bindings.remove(action.name);
        } else {
            let names = triggers.iter().map(|trigger| trigger.name()).collect();
            self.bindings
                .insert(action.name.to_owned(), KeyNames(names));
        }
    }
}

/// The keys of one action as the file writes them: a list of names, none for no key.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct KeyNames(pub Vec<String>);

/// Never fails: the whole map would be reset for one faulty entry.
impl<'de> Deserialize<'de> for KeyNames {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Written {
            Several(Vec<String>),
            One(String),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Written::deserialize(deserializer)? {
            Written::Several(names) => Self(names),
            Written::One(name) => Self(vec![name]),
            // No key has this name: the action keeps its default keys.
            Written::Other(_) => Self(vec!["unreadable".to_owned()]),
        })
    }
}

impl KeyNames {
    /// The first name that is not a key's is the error.
    fn triggers(&self) -> Result<Vec<Trigger>, String> {
        self.0
            .iter()
            .map(|name| Trigger::named(name).ok_or_else(|| name.clone()))
            .collect()
    }
}

/// The triggers of every action, the player's changes applied.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Keymap(BTreeMap<&'static str, Vec<Trigger>>);

impl Keymap {
    /// `actions` with the player's `bindings`, and a warning per entry that cannot be read.
    fn new(actions: &[ActionMeta], bindings: &KeyBindings) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let triggers = actions
            .iter()
            .map(|action| {
                let changed =
                    bindings
                        .bindings
                        .get(action.name)
                        .and_then(|names| match names.triggers() {
                            Ok(triggers) => Some(triggers),
                            Err(name) => {
                                warnings.push(format!(
                                "keys.bindings: `{name}` is not a key; {} ({}) keeps its default",
                                action.label, action.name
                            ));
                                None
                            }
                        });
                (
                    action.name,
                    changed.unwrap_or_else(|| action.defaults.to_vec()),
                )
            })
            .collect();
        (Self(triggers), warnings)
    }

    /// The triggers of `action`; none if it is unbound or unknown.
    pub fn triggers(&self, action: &str) -> &[Trigger] {
        self.0.get(action).map_or(&[], Vec::as_slice)
    }
}

impl FromWorld for Keymap {
    fn from_world(world: &mut World) -> Self {
        Self::new(action::ACTIONS, world.resource::<KeyBindings>()).0
    }
}

/// The entity of each action.
#[derive(Resource, Default)]
struct ActionEntities(BTreeMap<&'static str, Entity>);

/// What a system reads for the player.
#[derive(SystemParam)]
pub struct Actions<'w, 's> {
    entities: Res<'w, ActionEntities>,
    states: Query<'w, 's, (&'static TriggerState, &'static ActionEvents), With<Action<Pressed>>>,
}

impl Actions<'_, '_> {
    /// One of the action's keys is down this frame.
    pub fn pressed(&self, action: &str) -> bool {
        self.state(action)
            .is_some_and(|(state, _)| *state == TriggerState::Fired)
    }

    /// The action began this frame (a second of its keys while it is down does not begin it).
    pub fn just_pressed(&self, action: &str) -> bool {
        self.state(action)
            .is_some_and(|(_, events)| events.contains(ActionEvents::START))
    }

    fn state(&self, action: &str) -> Option<(&TriggerState, &ActionEvents)> {
        self.states.get(*self.entities.0.get(action)?).ok()
    }
}

fn spawn_actions(
    keymap: Res<'_, Keymap>,
    mut entities: ResMut<'_, ActionEntities>,
    mut commands: Commands<'_, '_>,
) {
    let context = commands.spawn(InGame).id();
    for (&name, triggers) in &keymap.0 {
        let action = commands
            .spawn((Action::<Pressed>::new(), ActionOf::<InGame>::new(context)))
            .id();
        bind(&mut commands, action, triggers);
        entities.0.insert(name, action);
    }
}

fn bind(commands: &mut Commands<'_, '_>, action: Entity, triggers: &[Trigger]) {
    commands.entity(action).despawn_related::<Bindings>();
    for trigger in triggers {
        commands.spawn((BindingOf(action), Binding::from(*trigger)));
    }
}

/// The changed keys, from the next frame.
fn rebind(
    bindings: Res<'_, KeyBindings>,
    entities: Res<'_, ActionEntities>,
    mut keymap: ResMut<'_, Keymap>,
    mut commands: Commands<'_, '_>,
) {
    let (changed, warnings) = Keymap::new(action::ACTIONS, &bindings);
    for warning in warnings {
        warn!("{warning}");
    }
    for (name, triggers) in &changed.0 {
        if keymap.triggers(name) != triggers
            && let Some(&action) = entities.0.get(name)
        {
            bind(&mut commands, action, triggers);
        }
    }
    keymap.set_if_neq(changed);
}

/// The keys without the actions: for each plugin whose systems read [`Keymap`] or
/// [`label::KeyLabels`] only.
pub fn ensure_keymap(app: &mut App) {
    if app.world().contains_resource::<Keymap>() {
        return;
    }
    app.init_resource::<KeyBindings>()
        .init_resource::<Keymap>()
        .init_resource::<ActionEntities>()
        .init_resource::<label::KeyLabels>()
        .add_message::<KeyboardInput>()
        .add_systems(
            PreUpdate,
            label::learn_labels
                .after(InputSystems)
                .before(crate::console::swallow_keys)
                .before(InputFocusSystems::Dispatch),
        )
        .add_systems(Last, rebind.run_if(resource_changed::<KeyBindings>));
}

/// Added by each plugin whose systems read [`Actions`]: once, whichever comes first (a headless
/// test adds only some of them). `App::finish` makes the crate's systems.
pub fn ensure(app: &mut App) {
    if !app.is_plugin_added::<EnhancedInputPlugin>() {
        plugin(app);
    }
}

fn plugin(app: &mut App) {
    ensure_keymap(app);
    app.add_plugins(EnhancedInputPlugin)
        .add_input_context::<InGame>()
        .configure_sets(
            PreUpdate,
            EnhancedInputSystems::Prepare
                .after(crate::debug::chord::read_chords)
                .after(crate::console::swallow_keys),
        )
        .add_systems(Startup, spawn_actions);
}

#[cfg(test)]
mod tests;
