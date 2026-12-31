//! The options screen (ADR 0048, stage O-4 of `docs/specs/options-menu.md`): one screen opened
//! from the title (`MenuScreen::Options`) and from the pause (`Pause::Options`), both computed
//! into [`OptionsOpen`], which spawns and despawns it. Escape and Done go back to the menu it
//! came from, never into the game.
//!
//! Pages: Video and Controls hold the players' settings, Keys the actions' keys (`keys`), then
//! one per pack that declares settings, and Advanced every setting, section by section, or
//! those up to a chosen level. The rows are made from the
//! settings' metadata (`rows`), so a new setting has its row without a line here.
//!
//! Where each piece is and how a row looks is `assets/ui/menus/options.ron` (ADR 0079).
//!
//! A change applies at once through `settings::change_setting`, the only setter; a dragged
//! slider is saved when released. "Undo changes" puts back what the file said when the screen
//! opened. A value still being typed is taken when the page or the screen goes away, and a
//! slider still held is saved.

mod keys;
mod rows;

#[cfg(feature = "debug_remote")]
pub(crate) use rows::SettingRow;

use bevy::ecs::system::SystemParam;
use bevy::input::InputSystems;
use bevy::input_focus::{FocusCause, InputFocus, InputFocusSystems};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ValueChange};

use super::MenuScreen;
use crate::fields::{FieldValue, Level, Page, SettingKey};
use crate::input::Keymap;
use crate::input::action::ActionList;
use crate::input::label::KeyLabels;
use crate::looks::{self, Facts, Item, MenuScroll, MenuValue, Menus, Parts, Widget};
use crate::player::input_gate::{Pause, PlayerControls};
use crate::schedule::ClientSet;
use crate::settings::{Save, SettingError, SettingsStore, change_setting};
use crate::texts::Texts;
use crate::ui::choice;
use crate::ui::focus::RowNavigation;
use crate::ui::popup;
use crate::ui::recall::Step;
use crate::ui::tabs::UiTab;
use crate::ui::text_field::take_edits;
use crate::ui::theme::UiTheme;
use crate::video::screens::Screens;

/// The game's own pages, in the tab strip's order: button name, key of the label. The packs' come
/// before the last one.
const PAGES: [(Page, &str, &str); 6] = [
    (Page::Video, "tab:video", "mossholm.options.page.video"),
    (Page::Audio, "tab:audio", "mossholm.options.page.audio"),
    (
        Page::Controls,
        "tab:controls",
        "mossholm.options.page.controls",
    ),
    (Page::Keys, "tab:keys", "mossholm.options.page.keys"),
    (Page::Pad, "tab:pad", "mossholm.options.page.pad"),
    (
        Page::Advanced,
        "tab:advanced",
        "mossholm.options.page.advanced",
    ),
];

/// A page as the strip shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OptionsTab {
    page: Page,
    /// The section shown by a pack's page; empty for the game's.
    section: &'static str,
    name: String,
    label: String,
}

/// The game's pages and those of the packs that declare settings.
fn tabs(store: Option<&SettingsStore>, texts: &Texts) -> Vec<OptionsTab> {
    let own = |(page, name, label): (Page, &str, &str)| OptionsTab {
        page,
        section: "",
        name: name.to_owned(),
        label: texts.get(label),
    };
    let mut tabs = PAGES.map(own).to_vec();
    let advanced = tabs.pop();
    for meta in store.map(SettingsStore::fields).unwrap_or_default() {
        let section = meta.key.section;
        if !meta.pack.is_empty() && !tabs.iter().any(|tab| tab.section == section) {
            tabs.push(OptionsTab {
                page: Page::Pack,
                section,
                name: format!("tab:{section}"),
                label: meta.pack.to_owned(),
            });
        }
    }
    tabs.extend(advanced);
    tabs
}

/// What Advanced shows: the settings up to a level, by the key of its label.
const LEVELS: [(Level, &str); 3] = [
    (Level::Player, "mossholm.options.level.player"),
    (Level::Advanced, "mossholm.options.level.advanced"),
    (Level::Developer, "mossholm.options.level.developer"),
];

/// The options screen is shown, from the title or from the pause.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct OptionsOpen;

impl ComputedStates for OptionsOpen {
    type SourceStates = (Option<MenuScreen>, Option<Pause>);

    fn compute((screen, pause): Self::SourceStates) -> Option<Self> {
        (screen == Some(MenuScreen::Options) || pause == Some(Pause::Options)).then_some(Self)
    }
}

/// The screen's own state. The page and level stay for the next opening.
#[derive(Resource, Debug)]
struct OptionsScreen {
    /// Made with the nodes; the packs do not change while the game runs.
    tabs: Vec<OptionsTab>,
    /// Places in `tabs` and [`LEVELS`].
    page: usize,
    level: usize,
    /// Each setting changed since the screen opened, in order, with what the file said of it.
    before: Vec<(SettingKey, Option<FieldValue>)>,
    /// A held slider's setting: applied, not saved yet.
    held: Option<SettingKey>,
}

impl Default for OptionsScreen {
    fn default() -> Self {
        Self {
            tabs: tabs(None, &Texts::default()),
            page: 0,
            // Everything: the owner's choice is an Advanced page that hides nothing.
            level: LEVELS.len() - 1,
            before: Vec::new(),
            held: None,
        }
    }
}

impl OptionsScreen {
    fn page(&self) -> Page {
        self.tabs
            .get(self.page)
            .map_or(Page::Advanced, |tab| tab.page)
    }

    /// The section of the pack whose page is shown.
    fn section(&self) -> &'static str {
        self.tabs.get(self.page).map_or("", |tab| tab.section)
    }

    fn level(&self) -> Level {
        LEVELS
            .get(self.level)
            .map_or(Level::Developer, |(level, _)| *level)
    }
}

#[derive(Component)]
struct OptionsRoot;

/// Advanced's level choice.
#[derive(Component)]
struct LevelChoice;

/// What the line saying that changes are not saved says.
#[derive(Component)]
struct SaveNotice(String);

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum OptionsAction {
    Undo,
    Done,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<OptionsScreen>()
        .add_computed_state::<OptionsOpen>()
        .add_systems(OnEnter(OptionsOpen), (start, spawn_screen, fill_rows).chain())
        // Not `DespawnOnExit`: what is still typed is read first.
        .add_systems(OnExit(OptionsOpen), close_options)
        .add_systems(
            PreUpdate,
            leave_on_escape
                .run_if(in_state(MenuScreen::Options))
                // As `pause::toggle_pause`, which does the same for `Pause::Options`.
                .after(InputSystems)
                .after(crate::debug_options::chord::read_chords)
                .after(crate::console::swallow_keys)
                .after(crate::ui::escape::press_back)
                .before(InputFocusSystems::Dispatch),
        )
        .add_systems(
            Update,
            (follow_saves, follow_undo)
                .run_if(in_state(OptionsOpen))
                .in_set(ClientSet::Ui),
        )
        // Always run, so that a change made before the screen opened is not news once it does.
        .add_systems(
            Update,
            // Last: it makes the screen again, and what the others change would be gone.
            follow_texts
                .after(follow_saves)
                .after(follow_undo)
                .in_set(ClientSet::Ui),
        )
        .add_observer(on_activate)
        .add_observer(choose_page)
        .add_observer(choose_level)
        .add_plugins((rows::plugin, keys::plugin));
}

/// Nothing to undo yet.
fn start(mut screen: ResMut<'_, OptionsScreen>) {
    screen.before.clear();
    screen.held = None;
}

fn spawn_screen(
    mut commands: Commands<'_, '_>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    store: Option<Res<'_, SettingsStore>>,
    mut screen: ResMut<'_, OptionsScreen>,
) {
    screen.tabs = tabs(store.as_deref(), &texts);
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let advanced = screen.page() == Page::Advanced;
    let nothing_to_undo = screen.before.is_empty();
    let holds = |condition: &str| condition == "advanced" && advanced;
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        match action {
            "done" => button.insert(OptionsAction::Done),
            "undo-changes" => {
                if nothing_to_undo {
                    button.insert(InteractionDisabled);
                }
                button.insert(OptionsAction::Undo)
            }
            _ => return false,
        };
        true
    };
    // Said once the screen is there ([`follow_saves`]).
    let value = |name: &str| (name == "save-notice").then(String::new);
    let widget = |entity: &mut EntityCommands<'_>, of: &str, _: Option<&Item>| match of {
        "page" => Some(Widget::Tabs {
            tabs: screen
                .tabs
                .iter()
                .map(|tab| (tab.name.clone(), tab.label.clone()))
                .collect(),
            selected: screen.page,
        }),
        "level" => {
            entity.insert(LevelChoice);
            Some(Widget::Cycler {
                choices: LEVELS.map(|(_, label)| texts.get(label)).to_vec(),
                selected: screen.level,
            })
        }
        _ => None,
    };
    let facts = Facts {
        holds: &holds,
        act: &act,
        value: &value,
        widget: &widget,
        ..Facts::quiet(theme.backdrop)
    };
    let marks = (OptionsRoot, Step("options"));
    if let Some(root) = looks::spawn(&mut commands, "options", marks, parts, facts) {
        commands.entity(root).insert(RowNavigation);
    }
}

/// What the rows are made from.
#[derive(SystemParam)]
struct RowSources<'w> {
    menus: Res<'w, Menus>,
    theme: Res<'w, UiTheme>,
    texts: Res<'w, Texts>,
    server: Option<Res<'w, AssetServer>>,
    store: Option<Res<'w, SettingsStore>>,
    screens: Option<Res<'w, Screens>>,
    keymap: Res<'w, Keymap>,
    labels: Res<'w, KeyLabels>,
    actions: Res<'w, ActionList>,
}

impl RowSources<'_> {
    fn parts(&self) -> Parts<'_> {
        Parts {
            menus: &self.menus,
            theme: &self.theme,
            texts: &self.texts,
            server: self.server.as_deref(),
        }
    }
}

/// Fills the scrolled column with the chosen page's rows.
fn fill_rows(
    mut commands: Commands<'_, '_>,
    screen: Res<'_, OptionsScreen>,
    list: Single<'_, '_, Entity, With<MenuScroll>>,
    sources: RowSources<'_>,
) {
    spawn_rows(&mut commands, *list, &screen, &sources);
}

/// Replaces the rows of Advanced after a change of level.
fn refill_rows(
    mut commands: Commands<'_, '_>,
    screen: Res<'_, OptionsScreen>,
    list: Single<'_, '_, Entity, With<MenuScroll>>,
    sources: RowSources<'_>,
) {
    commands
        .entity(*list)
        .despawn_children()
        .insert(ScrollPosition::default());
    spawn_rows(&mut commands, *list, &screen, &sources);
}

/// The rows of the chosen page: its settings, for Advanced all those up to the level, under their section's name; then,
/// where it has them, the actions' keys or buttons.
fn spawn_rows(
    commands: &mut Commands<'_, '_>,
    list: Entity,
    screen: &OptionsScreen,
    sources: &RowSources<'_>,
) {
    let page = screen.page();
    if page != Page::Keys {
        spawn_settings(commands, list, screen, sources);
    }
    if let Some(device) = keys::device_of(page) {
        let keys = keys::Keys {
            device,
            actions: &sources.actions,
            keymap: &sources.keymap,
            labels: &sources.labels,
        };
        keys::spawn_page(commands, list, keys, sources.parts());
    }
}

/// The settings of the chosen page.
fn spawn_settings(
    commands: &mut Commands<'_, '_>,
    list: Entity,
    screen: &OptionsScreen,
    sources: &RowSources<'_>,
) {
    let page = screen.page();
    let Some(store) = sources.store.as_deref() else {
        return;
    };
    let texts = &sources.texts;
    let level = screen.level();
    let advanced = page == Page::Advanced;
    let mut section = None;
    for meta in store.fields() {
        let is_here = match page {
            Page::Advanced => meta.level <= level,
            Page::Pack => meta.key.section == screen.section(),
            page => meta.page == page,
        };
        if !is_here {
            continue;
        }
        if advanced && section != Some(meta.key.section) {
            section = Some(meta.key.section);
            let title = if meta.pack.is_empty() {
                texts.get(&rows::section_key(meta.key.section))
            } else {
                meta.pack.to_owned()
            };
            let item = Item {
                values: vec![("section", title)],
                ..Item::default()
            };
            let facts = Facts::quiet(sources.theme.backdrop);
            looks::row(
                commands,
                list,
                ("options", "section"),
                &item,
                sources.parts(),
                facts,
            );
        }
        let screens = sources.screens.as_deref();
        rows::spawn_row(commands, list, meta, store, screens, sources.parts());
    }
}

/// Runs `system` now, from an exclusive context.
fn run<M>(world: &mut World, system: impl IntoSystem<(), (), M> + 'static) {
    if let Err(error) = world.run_system_cached(system) {
        error!("the options screen could not be updated: {error}");
    }
}

/// Changes a setting and notes what "Undo changes" puts back; the error is what to say of it.
fn change(
    world: &mut World,
    key: SettingKey,
    value: Option<FieldValue>,
    save: Save,
) -> Result<(), String> {
    let own = |world: &World| {
        world
            .get_resource::<SettingsStore>()
            .and_then(|store| store.own_value(key))
    };
    let before = own(world);
    let outcome = change_setting(world, key, value, save).map_err(|error| match error {
        // What shows it names the setting already.
        SettingError::Refused { reason, .. } => reason,
        other => other.to_string(),
    });
    let after = own(world);
    if outcome.is_err() {
        world.trigger(crate::ui::Refused);
    }
    let mut screen = world.resource_mut::<OptionsScreen>();
    screen.held = (save == Save::Later && outcome.is_ok()).then_some(key);
    if after != before && !screen.before.iter().any(|(changed, _)| *changed == key) {
        screen.before.push((key, before));
    }
    outcome
}

/// Before widgets go away: takes what is still typed and saves a slider still held.
fn finish_edits(world: &mut World) {
    let held = world.resource_mut::<OptionsScreen>().held.take();
    for (field, text) in take_edits(world) {
        rows::apply_text(world, field, &text);
    }
    if let Some(key) = held
        && let Some(store) = world.get_resource::<SettingsStore>()
    {
        let value = store.own_value(key);
        if let Err(error) = change_setting(world, key, value, Save::Now) {
            warn!("a setting is not saved: {error}");
        }
    }
}

fn close_options(world: &mut World) {
    keys::stop_asking(world);
    finish_edits(world);
    despawn_screen(world);
}

/// Another language, or the files of the words, of the menus or of the theme read again: the screen is made again.
fn follow_texts(
    texts: Res<'_, Texts>,
    (menus, theme): (Res<'_, Menus>, Option<Res<'_, UiTheme>>),
    open: Option<Res<'_, State<OptionsOpen>>>,
    mut commands: Commands<'_, '_>,
) {
    let redrawn = menus.is_changed() || theme.is_some_and(|theme| theme.is_changed());
    if (texts.is_changed() || redrawn) && open.is_some() {
        commands.queue(reword);
    }
}

/// The page, its scroll and the focused setting stay, and what "Undo changes" puts back.
fn reword(world: &mut World) {
    popup::close_all(world);
    let focused = world
        .get_resource::<InputFocus>()
        .and_then(InputFocus::get)
        .and_then(|focused| rows::setting_of(world, focused));
    let mut scrolls = world.query_filtered::<&ScrollPosition, With<MenuScroll>>();
    let scroll = scrolls.single(world).ok().cloned();
    close_options(world);
    run(world, spawn_screen);
    run(world, fill_rows);
    let mut lists = world.query_filtered::<&mut ScrollPosition, With<MenuScroll>>();
    if let (Some(scroll), Ok(mut list)) = (scroll, lists.single_mut(world)) {
        *list = scroll;
    }
    let widget = focused.and_then(|setting| rows::widget_of(world, setting));
    let widget = widget.map(|widget| choice::takes_keyboard(world, widget));
    if let (Some(widget), Some(mut focus)) = (widget, world.get_resource_mut::<InputFocus>()) {
        focus.set(widget, FocusCause::Navigated);
    }
}

fn despawn_screen(world: &mut World) {
    let mut roots = world.query_filtered::<Entity, With<OptionsRoot>>();
    let roots: Vec<Entity> = roots.iter(world).collect();
    for root in roots {
        world.despawn(root);
    }
}

/// Puts back what the file said of every setting changed since the screen opened.
fn undo_changes(world: &mut World) {
    finish_edits(world);
    let before = std::mem::take(&mut world.resource_mut::<OptionsScreen>().before);
    for (key, value) in before.into_iter().rev() {
        if let Err(error) = change_setting(world, key, value, Save::Now) {
            warn!("a change is not undone: {error}");
        }
    }
    rows::forget_errors(world);
}

fn choose_page(
    change: On<'_, '_, ValueChange<Option<Entity>>>,
    tabs: Query<'_, '_, &UiTab>,
    mut commands: Commands<'_, '_>,
) {
    let Some(Ok(UiTab(page))) = change.value.map(|tab| tabs.get(tab).copied()) else {
        return;
    };
    commands.queue(move |world: &mut World| {
        if world.resource::<OptionsScreen>().page == page {
            return;
        }
        finish_edits(world);
        world.resource_mut::<OptionsScreen>().page = page;
        // The whole screen: the chosen tab takes the focus again.
        despawn_screen(world);
        run(world, spawn_screen);
        run(world, fill_rows);
    });
}

fn choose_level(
    change: On<'_, '_, ValueChange<usize>>,
    choices: Query<'_, '_, (), With<LevelChoice>>,
    mut commands: Commands<'_, '_>,
) {
    if !choices.contains(change.source) {
        return;
    }
    let level = change.value;
    commands.queue(move |world: &mut World| {
        finish_edits(world);
        world.resource_mut::<OptionsScreen>().level = level;
        run(world, refill_rows);
    });
}

fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (&OptionsAction, Has<InteractionDisabled>)>,
    screen: Option<ResMut<'_, NextState<MenuScreen>>>,
    on_title: Option<Res<'_, State<MenuScreen>>>,
    pause: Option<ResMut<'_, NextState<Pause>>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((action, disabled)) = actions.get(activate.entity) else {
        return;
    };
    if disabled {
        return;
    }
    match action {
        OptionsAction::Undo => commands.queue(undo_changes),
        // Back to the menu it came from: only one of the two states exists.
        OptionsAction::Done => {
            if on_title.is_some() {
                if let Some(mut screen) = screen {
                    screen.set_if_different(MenuScreen::Main);
                }
            } else if let Some(mut pause) = pause {
                pause.set_if_different(Pause::Paused);
            }
        }
    }
}

/// Escape on the title's options goes back to the title; in a text field it only ends the edit.
fn leave_on_escape(
    keys: Res<'_, ButtonInput<KeyCode>>,
    controls: PlayerControls<'_, '_>,
    mut next: ResMut<'_, NextState<MenuScreen>>,
) {
    if keys.just_pressed(KeyCode::Escape) && !controls.typing() {
        next.set_if_different(MenuScreen::Main);
    }
}

/// A line that takes no room while it says nothing.
fn say_line(commands: &mut Commands<'_, '_>, line: Entity, said: String) {
    let display = if said.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    commands
        .entity(line)
        .insert(Text::new(said))
        .entry::<Node>()
        .and_modify(move |mut node| node.display = display);
}

/// Says why changes are not saved, if they are not.
fn follow_saves(
    store: Option<Res<'_, SettingsStore>>,
    texts: Res<'_, Texts>,
    mut lines: Query<'_, '_, (Entity, &MenuValue, Option<&mut SaveNotice>)>,
    mut commands: Commands<'_, '_>,
) {
    let said = match store {
        None => texts.get("mossholm.options.no_file"),
        Some(store) => match (store.read_only(), &store.status().error) {
            (Some(reason), _) => texts.say("mossholm.options.not_kept", &[&reason]),
            (None, Some(error)) => texts.say("mossholm.options.not_saved", &[&error]),
            (None, None) => String::new(),
        },
    };
    for (line, value, notice) in &mut lines {
        if value.0 != "save-notice" {
            continue;
        }
        match notice {
            Some(notice) if notice.0 == said => continue,
            Some(mut notice) => notice.0.clone_from(&said),
            None => {
                commands.entity(line).insert(SaveNotice(said.clone()));
            }
        }
        say_line(&mut commands, line, said.clone());
    }
}

/// "Undo changes" waits for a change.
fn follow_undo(
    screen: Res<'_, OptionsScreen>,
    actions: Query<'_, '_, (Entity, &OptionsAction, Has<InteractionDisabled>)>,
    mut commands: Commands<'_, '_>,
) {
    let nothing = screen.before.is_empty();
    for (entity, action, disabled) in &actions {
        if *action != OptionsAction::Undo || disabled == nothing {
            continue;
        }
        if nothing {
            commands.entity(entity).insert(InteractionDisabled);
        } else {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
}

#[cfg(test)]
mod tests;
