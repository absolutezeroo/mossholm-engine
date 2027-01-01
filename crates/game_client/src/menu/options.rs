//! The options screen (ADR 0048, stage O-4 of `docs/specs/options-menu.md`): one screen opened
//! from the title (`MenuScreen::Options`) and from the pause (`Pause::Options`), both computed
//! into [`OptionsOpen`], which spawns and despawns it. Escape and Done go back to the menu it
//! came from, never into the game.
//!
//! Pages: Video and Controls hold the players' settings, Keys the actions' keys (`keys`), Debug what
//! F3 shows, element by element (`debug_options::shown`; F3+F6 opens it from the game), then
//! one per pack that declares settings, and Advanced every setting, section by section, or
//! those up to a chosen level. The two long ones, Debug and Advanced, are searched. The rows are made from the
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
use crate::debug_options::DebugAction;
use crate::debug_options::shown::{Entry, Preset};
use crate::fields::{FieldMeta, FieldType as _, FieldValue, Level, Page, SettingKey};
use crate::input::Keymap;
use crate::input::action::ActionList;
use crate::input::label::KeyLabels;
use crate::looks::{self, Facts, Item, MenuScroll, MenuValue, Menus, Parts, Widget};
use crate::player::input_gate::{Pause, PlayerControls};
use crate::schedule::ClientSet;
use crate::search::{Words, folded};
use crate::settings::{Save, SettingError, SettingsStore, change_setting};
use crate::texts::Texts;
use crate::ui::choice;
use crate::ui::focus::RowNavigation;
use crate::ui::popup;
use crate::ui::recall::Step;
use crate::ui::search::SearchField;
use crate::ui::tabs::UiTab;
use crate::ui::text_field::take_edits;
use crate::ui::theme::UiTheme;
use crate::video::screens::Screens;

/// The game's own pages, in the tab strip's order: button name, key of the label. The packs' come
/// before the last one.
const PAGES: [(Page, &str, &str); 7] = [
    (Page::Video, "tab:video", "mossholm.options.page.video"),
    (Page::Audio, "tab:audio", "mossholm.options.page.audio"),
    (
        Page::Controls,
        "tab:controls",
        "mossholm.options.page.controls",
    ),
    (Page::Keys, "tab:keys", "mossholm.options.page.keys"),
    (Page::Pad, "tab:pad", "mossholm.options.page.pad"),
    (Page::Debug, "tab:debug", "mossholm.options.page.debug"),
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
    /// What is looked for on a searched page, forgotten with it.
    filter: String,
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
            filter: String::new(),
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

    /// A page too long to be read whole is searched.
    fn is_searched(&self) -> bool {
        matches!(self.page(), Page::Advanced | Page::Debug)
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
    /// Every element of F3 at once.
    Debug(Preset),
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
            PreUpdate,
            open_debug_page
                // Only in game, as the pause.
                .run_if(state_exists::<Pause>)
                .after(crate::debug_options::chord::read_chords)
                // An Escape of the same frame had its say.
                .after(super::pause::toggle_pause)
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
        .add_observer(on_filter)
        .add_plugins((rows::plugin, keys::plugin));
}

/// Nothing to undo yet.
fn start(mut screen: ResMut<'_, OptionsScreen>) {
    screen.before.clear();
    screen.held = None;
    screen.filter.clear();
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
    let (advanced, debug) = (
        screen.page() == Page::Advanced,
        screen.page() == Page::Debug,
    );
    let nothing_to_undo = screen.before.is_empty();
    let holds = |condition: &str| match condition {
        "advanced" => advanced,
        "debug" => debug,
        "searched" => screen.is_searched(),
        _ => false,
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        match action {
            "done" => button.insert(OptionsAction::Done),
            "undo-changes" => {
                if nothing_to_undo {
                    button.insert(InteractionDisabled);
                }
                button.insert(OptionsAction::Undo)
            }
            "debug-default" => button.insert(OptionsAction::Debug(Preset::Default)),
            "debug-performance" => button.insert(OptionsAction::Debug(Preset::Performance)),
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
        "filter" => Some(Widget::search(entity, &screen.filter)),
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

/// Replaces the rows after a change of level, or of what is looked for.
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
    let wanted = Words::of(&screen.filter);
    let mut last = None;
    let mut is_empty = true;
    for meta in store.fields() {
        let is_here = match page {
            Page::Advanced => meta.level <= level,
            Page::Pack => meta.key.section == screen.section(),
            page => meta.page == page,
        };
        let title = title_of(&meta, page, texts);
        if !is_here || !is_found(&meta, title.as_deref(), &wanted, texts) {
            continue;
        }
        is_empty = false;
        let under = title.map(|title| (meta.key.section, title));
        if let Some((_, title)) = under.as_ref().filter(|_| under != last) {
            spawn_title(commands, list, title.clone(), sources);
        }
        last = under;
        let screens = sources.screens.as_deref();
        rows::spawn_row(commands, list, meta, store, screens, sources.parts());
    }
    if is_empty && !wanted.is_empty() {
        let nothing = texts.get("mossholm.options.no_match");
        spawn_title(commands, list, nothing, sources);
    }
}

/// The title that `meta` is under on a page that has some: its section or its pack, its group among what F3 shows.
fn title_of(meta: &FieldMeta, page: Page, texts: &Texts) -> Option<String> {
    match page {
        Page::Advanced if !meta.pack.is_empty() => Some(meta.pack.to_owned()),
        Page::Advanced => Some(texts.get(&rows::section_key(meta.key.section))),
        Page::Debug => Entry::of(meta.key).map(|entry| texts.get(entry.group())),
        _ => None,
    }
}

/// Whether what is looked for is in what the player reads of a setting, its title included.
fn is_found(meta: &FieldMeta, title: Option<&str>, wanted: &Words, texts: &Texts) -> bool {
    if wanted.is_empty() {
        return true;
    }
    let key = meta.key.text_key();
    let doc = texts.find(&format!("{key}.doc")).unwrap_or_default();
    let title = title.unwrap_or_default();
    wanted.are_in(&folded(&format!("{title} {} {doc}", texts.get(&key))))
}

fn spawn_title(
    commands: &mut Commands<'_, '_>,
    list: Entity,
    title: String,
    sources: &RowSources<'_>,
) {
    let item = Item {
        values: vec![("section", title)],
        ..Item::default()
    };
    let facts = Facts::quiet(sources.theme.backdrop);
    let look = ("options", "section");
    looks::row(commands, list, look, &item, sources.parts(), facts);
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
        let mut screen = world.resource_mut::<OptionsScreen>();
        screen.page = page;
        screen.filter.clear();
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

/// Each letter typed in the search of the page, whose rows are found again.
fn on_filter(
    typed: On<'_, '_, ValueChange<String>>,
    fields: Query<'_, '_, (), With<SearchField>>,
    open: Option<Res<'_, State<OptionsOpen>>>,
    mut commands: Commands<'_, '_>,
) {
    if open.is_none() || !fields.contains(typed.source) {
        return;
    }
    let filter = typed.value.clone();
    commands.queue(move |world: &mut World| {
        // The end of the edit tells it once more: the row just clicked stays.
        if world.resource::<OptionsScreen>().filter == filter {
            return;
        }
        finish_edits(world);
        world.resource_mut::<OptionsScreen>().filter = filter;
        run(world, refill_rows);
    });
}

/// Chooses for every element of F3 at once; "Undo changes" takes it back.
fn apply_preset(world: &mut World, preset: Preset) {
    finish_edits(world);
    for &entry in Entry::ALL {
        let when = preset.when(entry).map(|when| when.to_value());
        if let Err(error) = change(world, entry.key(), when, Save::Now) {
            warn!("the debug screen does not change: {error}");
        }
    }
}

/// F3+F6 opens the Debug page from the game or from its pause, and goes back to the game from the options.
/// Nothing over another screen, which has the keys, nor while what is over the game is arranged.
fn open_debug_page(
    mut actions: MessageReader<'_, '_, DebugAction>,
    controls: PlayerControls<'_, '_>,
    pause: Res<'_, State<Pause>>,
    mut next: ResMut<'_, NextState<Pause>>,
    mut screen: ResMut<'_, OptionsScreen>,
) {
    let presses = (actions.read()).filter(|&&action| action == DebugAction::Choose);
    if presses.count() == 0 || controls.keys_taken() || controls.console_open() {
        return;
    }
    match pause.get() {
        Pause::Options => next.set_if_different(Pause::Running),
        Pause::Arranging => {}
        Pause::Running | Pause::Paused => {
            let page = PAGES.iter().position(|(page, ..)| *page == Page::Debug);
            screen.page = page.unwrap_or_default();
            next.set_if_different(Pause::Options);
        }
    }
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
        OptionsAction::Debug(preset) => {
            let preset = *preset;
            commands.queue(move |world: &mut World| apply_preset(world, preset));
        }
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
