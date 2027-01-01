//! The player's actions and the keys that trigger them (ADR 0049, stage O-9 of
//! `docs/specs/options-menu.md`): what reads an input for the player names an action
//! ([`Actions`]), never a key.
//!
//! - An action is a **name** (`mossholm.jump`), not a Rust type: `bevy_enhanced_input` sees one
//!   type of action, spawned once per [`ActionMeta`], so an action a pack declares
//!   (`settings::packs`, [`ActionList`]) needs no code here.
//! - [`KeyBindings`] is the `keys` section of `client.ron`: only what the player changed. An
//!   entry that cannot be read leaves its action on its default keys, with a warning; the name
//!   of an unknown action is kept (its mod may come back).
//! - A controller's buttons are apart ([`Device`]): a player who changes the key of an action keeps its button. In the
//!   interface a controller presses keys (`player::pad`).
//! - [`Keymap`] is the outcome, the triggers of every action, handed to the crate at start-up
//!   and on each change (from the next frame).
//!
//! The actions are evaluated in `PreUpdate`, after the F3 chords and the console have hidden
//! their keys. They say what is pressed, not whether the player may act: their readers keep
//! running under `player::input_gate::player_controls_active`. Escape, F4, the F3 chords and
//! the console's `/` are not actions.

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::system::SystemParam;
use bevy::input::InputSystems;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::InputFocusSystems;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{
    Action, ActionEvents, ActionOf, Binding, BindingOf, Bindings, Clamp, DeadZone,
    EnhancedInputPlugin, EnhancedInputSystems, InputAction, InputContextAppExt as _, TriggerState,
};
use serde::{Deserialize, Serialize};

pub mod action;
pub mod label;
pub mod pad;
pub mod trigger;

use action::{ActionList, ActionMeta};
use pad::PadSettings;
use trigger::Trigger;

/// What an action is triggered by, each with its own list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Device {
    /// The keyboard and the mouse.
    Keys,
    /// A controller.
    Pad,
}

impl Device {
    fn of(trigger: Trigger) -> Self {
        if trigger.is_of_pad() {
            Self::Pad
        } else {
            Self::Keys
        }
    }
}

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
    /// The buttons of a controller.
    pub pads: BTreeMap<String, KeyNames>,
}

impl KeyBindings {
    pub fn on(&self, device: Device) -> &BTreeMap<String, KeyNames> {
        match device {
            Device::Keys => &self.bindings,
            Device::Pad => &self.pads,
        }
    }

    pub fn on_mut(&mut self, device: Device) -> &mut BTreeMap<String, KeyNames> {
        match device {
            Device::Keys => &mut self.bindings,
            Device::Pad => &mut self.pads,
        }
    }

    /// Gives `action` these keys, or buttons. The game's default ones are no change, so they are not
    /// written; a pack's are: chosen, they no longer give way.
    pub fn set(&mut self, device: Device, action: &ActionMeta, triggers: &[Trigger]) {
        let bindings = self.on_mut(device);
        if triggers == action.defaults_on(device) && action.pack.is_empty() {
            bindings.remove(action.name);
        } else {
            let names = triggers.iter().map(|trigger| trigger.name()).collect();
            bindings.insert(action.name.to_owned(), KeyNames(names));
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
    /// The first name that is not a key's, or a button's, of `device` is the error.
    fn triggers(&self, device: Device) -> Result<Vec<Trigger>, String> {
        self.0
            .iter()
            .map(|name| {
                Trigger::named(name)
                    .filter(|trigger| Device::of(*trigger) == device)
                    .ok_or_else(|| name.clone())
            })
            .collect()
    }
}

/// The triggers of every action, the player's changes applied, on each device.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Keymap {
    keys: Bound,
    pads: Bound,
}

/// The triggers of every action on one device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bound {
    triggers: BTreeMap<&'static str, Vec<Trigger>>,
    /// The default keys a pack's action goes without: another action has them.
    taken: BTreeMap<&'static str, Vec<Trigger>>,
    /// The actions whose keys the player chose.
    changed: BTreeSet<&'static str>,
}

impl Keymap {
    /// `actions` with the player's `bindings`, and a warning per entry that cannot be read.
    fn new(actions: &[ActionMeta], bindings: &KeyBindings) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let mut on = |device| Bound::new(actions, bindings, device, &mut warnings);
        let (keys, pads) = (on(Device::Keys), on(Device::Pad));
        (Self { keys, pads }, warnings)
    }

    pub fn on(&self, device: Device) -> &Bound {
        match device {
            Device::Keys => &self.keys,
            Device::Pad => &self.pads,
        }
    }

    /// The keys and the mouse buttons of `action`; none if it is unbound or unknown.
    pub fn triggers(&self, action: &str) -> &[Trigger] {
        self.keys.triggers(action)
    }

    /// All that triggers `action`.
    fn all(&self, action: &str) -> Vec<Trigger> {
        [self.keys.triggers(action), self.pads.triggers(action)].concat()
    }
}

impl Bound {
    /// A pack's default key never takes one that is used: by the game, by a key the player chose, or by a pack before
    /// it.
    fn new(
        actions: &[ActionMeta],
        bindings: &KeyBindings,
        device: Device,
        warnings: &mut Vec<String>,
    ) -> Self {
        let section = match device {
            Device::Keys => "keys.bindings",
            Device::Pad => "keys.pads",
        };
        let mut keymap = Self::default();
        let mut waiting = Vec::new();
        for action in actions {
            let chosen = bindings.on(device).get(action.name);
            if chosen.is_some() {
                keymap.changed.insert(action.name);
            }
            match chosen.map(|names| names.triggers(device)) {
                Some(Ok(triggers)) => {
                    keymap.triggers.insert(action.name, triggers);
                    continue;
                }
                Some(Err(name)) => warnings.push(format!(
                    "{section}: `{name}` is not one; `{}` keeps its default",
                    action.name
                )),
                None => {}
            }
            if action.pack.is_empty() {
                keymap
                    .triggers
                    .insert(action.name, action.defaults_on(device).to_vec());
            } else {
                waiting.push(action);
            }
        }
        for action in waiting {
            let (taken, free) = (action.defaults_on(device).iter()).partition(|&trigger| {
                keymap
                    .triggers
                    .values()
                    .flatten()
                    .any(|used| used == trigger)
            });
            keymap.triggers.insert(action.name, free);
            keymap.taken.insert(action.name, taken);
        }
        keymap
    }

    /// The triggers of `action`; none if it is unbound or unknown.
    pub fn triggers(&self, action: &str) -> &[Trigger] {
        self.triggers.get(action).map_or(&[], Vec::as_slice)
    }

    /// The default keys `action` goes without, used by another.
    pub fn taken(&self, action: &str) -> &[Trigger] {
        self.taken.get(action).map_or(&[], Vec::as_slice)
    }

    /// The player chose the keys of `action`.
    pub fn is_changed(&self, action: &str) -> bool {
        self.changed.contains(action)
    }
}

impl FromWorld for Keymap {
    fn from_world(world: &mut World) -> Self {
        let actions = world.get_resource_or_init::<ActionList>().0.clone();
        Self::new(&actions, world.resource::<KeyBindings>()).0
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
    pad: Res<'_, PadSettings>,
    mut entities: ResMut<'_, ActionEntities>,
    mut commands: Commands<'_, '_>,
) {
    let context = commands.spawn(InGame).id();
    for &name in keymap.keys.triggers.keys() {
        let action = commands
            .spawn((Action::<Pressed>::new(), ActionOf::<InGame>::new(context)))
            .id();
        bind(&mut commands, action, &keymap.all(name), &pad);
        entities.0.insert(name, action);
    }
}

fn bind(commands: &mut Commands<'_, '_>, action: Entity, triggers: &[Trigger], pad: &PadSettings) {
    commands.entity(action).despawn_related::<Bindings>();
    for trigger in triggers {
        let mut binding = commands.spawn((BindingOf(action), Binding::from(*trigger)));
        if let Trigger::Stick(way) = trigger {
            // Half of an axis, from where it counts as pressed.
            let (_, over) = way.axis();
            let half = if over { Clamp::pos() } else { Clamp::neg() };
            let zone = DeadZone {
                lower_threshold: pad.stick_press,
                ..default()
            };
            binding.insert((half, zone));
        }
    }
}

/// The changed keys, from the next frame.
fn rebind(
    bindings: Res<'_, KeyBindings>,
    actions: Res<'_, ActionList>,
    entities: Res<'_, ActionEntities>,
    pad: Res<'_, PadSettings>,
    mut keymap: ResMut<'_, Keymap>,
    mut commands: Commands<'_, '_>,
) {
    let (changed, warnings) = Keymap::new(&actions.0, &bindings);
    for warning in warnings {
        warn!("{warning}");
    }
    for (name, &action) in &entities.0 {
        let triggers = changed.all(name);
        let on_stick = triggers.iter().any(|on| matches!(on, Trigger::Stick(_)));
        if (pad.is_changed() && on_stick) || keymap.all(name) != triggers {
            bind(&mut commands, action, &triggers, &pad);
        }
    }
    keymap.set_if_neq(changed);
}

/// What takes the keys as they go down, and hides them from the actions and the menus: the console,
/// while it is open.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct TakesKeys;

/// The keys without the actions: for each plugin whose systems read [`Keymap`] or
/// [`label::KeyLabels`] only.
pub fn ensure_keymap(app: &mut App) {
    if app.world().contains_resource::<Keymap>() {
        return;
    }
    app.init_resource::<KeyBindings>()
        .init_resource::<ActionList>()
        .init_resource::<Keymap>()
        .init_resource::<PadSettings>()
        .init_resource::<pad::PadAsked>()
        .init_resource::<ActionEntities>()
        .init_resource::<label::KeyLabels>()
        .add_message::<KeyboardInput>()
        .add_systems(
            PreUpdate,
            label::learn_labels
                .after(InputSystems)
                // Which takes its letter from a key pressed with F3.
                .before(crate::debug_options::chord::read_chords)
                .before(TakesKeys)
                .before(InputFocusSystems::Dispatch),
        )
        .add_systems(
            Last,
            // Eager: a condition that is skipped keeps its change for the next frame.
            rebind.run_if(
                resource_changed::<KeyBindings>.or_eager(resource_changed::<PadSettings>),
            ),
        );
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
                .after(crate::debug_options::chord::read_chords)
                .after(TakesKeys),
        )
        .add_systems(Startup, spawn_actions);
}

#[cfg(test)]
mod tests;
