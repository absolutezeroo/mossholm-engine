//! Which elements of the debug screen are seen now ([`Seen`]): what the player chose of each ([`Shown`]), and
//! whether F3 is open. Everything the debug tools draw asks it, and a few chords change a choice
//! ([`DebugAction::Toggle`]).

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::overlay::OverlayState;
use crate::debug_options::DebugAction;
use crate::debug_options::shown::{Entry, Shown, When};
use crate::fields::FieldType as _;
use crate::schedule::ClientSet;
use crate::settings::{Save, SettingError, change_setting};

/// What decides whether an element is seen.
#[derive(SystemParam)]
pub struct Seen<'w> {
    shown: Res<'w, Shown>,
    overlay: Res<'w, OverlayState>,
}

impl Seen<'_> {
    pub fn has(&self, entry: Entry) -> bool {
        self.shown.when(entry).is_seen(self.overlay.shown)
    }

    /// Something of the text is to be written: a line, or the help.
    pub(super) fn has_text(&self) -> bool {
        let mut lines = Entry::ALL.iter().filter(|entry| entry.is_line());
        self.has_help() || lines.any(|&entry| self.has(entry))
    }

    pub(super) fn has_help(&self) -> bool {
        self.overlay.shown && self.overlay.help
    }

    /// Since the system that asks last ran.
    pub(super) fn has_changed(&self) -> bool {
        self.shown.is_changed() || self.overlay.is_changed()
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Shown>()
        .add_systems(Update, toggle_entries.in_set(ClientSet::Controls));
}

/// As a node of the interface says it.
pub(super) fn visibility(is_seen: bool) -> Visibility {
    if is_seen {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

fn toggle_entries(mut actions: MessageReader<'_, '_, DebugAction>, mut commands: Commands<'_, '_>) {
    for &action in actions.read() {
        if let DebugAction::Toggle(entry) = action {
            commands.queue(move |world: &mut World| toggle(world, entry));
        }
    }
}

/// What is seen is hidden for good, what is not stays: as in the options, and kept as they are.
fn toggle(world: &mut World, entry: Entry) {
    let f3_is_open = world
        .get_resource::<OverlayState>()
        .is_some_and(|overlay| overlay.shown);
    let is_seen = world
        .get_resource_or_init::<Shown>()
        .when(entry)
        .is_seen(f3_is_open);
    let when = if is_seen { When::Never } else { When::Always };
    match change_setting(world, entry.key(), Some(when.to_value()), Save::Now) {
        Ok(()) => {}
        // A tool that loaded no file: changed for as long as it runs.
        Err(SettingError::NoStore) => world.resource_mut::<Shown>().set(entry, when),
        Err(error) => warn!("the debug screen does not change: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::store_for_tests;

    fn app() -> App {
        let mut app = App::new();
        app.add_message::<DebugAction>()
            .init_resource::<OverlayState>()
            .add_plugins(plugin);
        app
    }

    fn press(app: &mut App, times: usize) -> When {
        for _ in 0..times {
            let action = DebugAction::Toggle(Entry::ChunkBorders);
            app.world_mut().write_message(action);
        }
        app.update();
        app.world().resource::<Shown>().chunk_borders
    }

    #[test]
    fn a_chord_shows_an_element_then_hides_it() {
        let mut app = app();
        assert_eq!(press(&mut app, 1), When::Always);
        assert_eq!(press(&mut app, 1), When::Never);
        assert_eq!(press(&mut app, 2), When::Never, "twice in a frame");
    }

    /// Seen because F3 is open, the press hides it: never one that changes nothing on the screen.
    #[test]
    fn a_chord_always_changes_what_is_seen() {
        for (f3_is_open, expected) in [(true, When::Never), (false, When::Always)] {
            let mut app = app();
            app.world_mut().resource_mut::<Shown>().chunk_borders = When::WithF3;
            app.world_mut().resource_mut::<OverlayState>().shown = f3_is_open;
            assert_eq!(press(&mut app, 1), expected);
        }
    }

    /// What a chord changed is there at the next start, as what the options changed.
    #[test]
    fn a_chord_is_kept_as_the_options_keep_it() {
        let mut app = app();
        let (store, _written) = store_for_tests(Vec::new());
        app.insert_resource(store);
        assert_eq!(press(&mut app, 1), When::Always);
        let store = app.world().resource::<crate::settings::SettingsStore>();
        let kept = store.own_value(Entry::ChunkBorders.key());
        assert_eq!(kept, Some(When::Always.to_value()));
    }
}
