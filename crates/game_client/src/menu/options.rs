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
//! A change applies at once through `settings::change_setting`, the only setter; a dragged
//! slider is saved when released. "Undo changes" puts back what the file said when the screen
//! opened. A value still being typed is taken when the page or the screen goes away, and a
//! slider still held is saved.

mod keys;
mod rows;

#[cfg(feature = "debug_remote")]
pub(crate) use rows::SettingRow;

use bevy::input::InputSystems;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{FocusCause, InputFocus, InputFocusSystems};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ScrollArea, ValueChange};

use super::title::text;
use super::{MenuScreen, Pause};
use crate::input::Keymap;
use crate::input::action::ActionList;
use crate::input::label::KeyLabels;
use crate::player::input_gate::PlayerControls;
use crate::schedule::ClientSet;
use crate::settings::{
    FieldValue, Level, Page, Save, SettingError, SettingKey, SettingsStore, change_setting,
};
use crate::texts::Texts;
use crate::ui::button::button;
use crate::ui::cycler::cycler;
use crate::ui::focus::{RowNavigation, UiRow};
use crate::ui::scroll::spawn_scroll;
use crate::ui::tabs::{UiTab, spawn_tabs};
use crate::ui::text_field::take_edits;
use crate::ui::theme::UiTheme;
use crate::video::screens::Screens;

/// The game's own pages, in the tab strip's order: button name, key of the label. The packs' come
/// before the last one.
const PAGES: [(Page, &str, &str); 4] = [
    (Page::Video, "tab:video", "mossholm.options.page.video"),
    (
        Page::Controls,
        "tab:controls",
        "mossholm.options.page.controls",
    ),
    (Page::Keys, "tab:keys", "mossholm.options.page.keys"),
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

/// Holds the chosen page's widgets.
#[derive(Component)]
struct Panel;

/// The scrolled column holding the setting rows.
#[derive(Component)]
struct RowList;

/// Advanced's level choice.
#[derive(Component)]
struct LevelChoice;

/// The line saying that changes are not saved, and what it says.
#[derive(Component, Default)]
struct SaveNotice(String);

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum OptionsAction {
    Undo,
    Done,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<OptionsScreen>()
        .add_computed_state::<OptionsOpen>()
        .add_systems(OnEnter(OptionsOpen), (start, spawn_screen, fill_panel).chain())
        // Not `DespawnOnExit`: what is still typed is read first.
        .add_systems(OnExit(OptionsOpen), close_options)
        .add_systems(
            PreUpdate,
            leave_on_escape
                .run_if(in_state(MenuScreen::Options))
                // As `pause::toggle_pause`, which does the same for `Pause::Options`.
                .after(InputSystems)
                .after(crate::debug::chord::read_chords)
                .after(crate::console::swallow_keys)
                .after(super::escape::press_back)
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
    theme: Res<'_, UiTheme>,
    store: Option<Res<'_, SettingsStore>>,
    texts: Res<'_, Texts>,
    mut screen: ResMut<'_, OptionsScreen>,
) {
    screen.tabs = tabs(store.as_deref(), &texts);
    let theme = theme.clone();
    let page = screen.page;
    let strip = screen.tabs.clone();
    commands
        .spawn((
            Node {
                width: percent(100),
                // The window's, or the page would never scroll: see `title::screen_root_in`.
                height: vh(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(theme.gap),
                padding: UiRect::all(px(theme.gap * 1.5)),
                ..default()
            },
            BackgroundColor(theme.backdrop),
            TabGroup::default(),
            RowNavigation,
            OptionsRoot,
        ))
        .with_children(|root| {
            root.spawn(text(
                texts.get("mossholm.options.title"),
                theme.title_font_size * 0.6,
                theme.text,
            ));
            let strip: Vec<(&str, &str)> = strip
                .iter()
                .map(|tab| (tab.name.as_str(), tab.label.as_str()))
                .collect();
            spawn_tabs(root, &strip, page, &theme);
            root.spawn((
                text("", theme.small_font_size, theme.notice_text),
                line_node(""),
                SaveNotice::default(),
            ));
            root.spawn((
                Node {
                    width: percent(100),
                    max_width: px(theme.page_width),
                    flex_grow: 1.0,
                    flex_basis: px(0),
                    // Else the panel is as tall as its rows, and pushes the buttons away.
                    min_height: px(0),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(theme.gap),
                    ..default()
                },
                Panel,
            ));
            root.spawn((
                Node {
                    column_gap: px(theme.gap),
                    flex_shrink: 0.0,
                    ..default()
                },
                UiRow,
            ))
            .with_children(|footer| {
                footer.spawn((
                    button("done", texts.get("mossholm.options.done"), &theme),
                    OptionsAction::Done,
                ));
                footer.spawn((
                    button("undo-changes", texts.get("mossholm.options.undo"), &theme),
                    OptionsAction::Undo,
                    InteractionDisabled,
                ));
            });
        });
}

/// Fills the empty panel with the chosen page.
fn fill_panel(
    mut commands: Commands<'_, '_>,
    (theme, texts): (Res<'_, UiTheme>, Res<'_, Texts>),
    screen: Res<'_, OptionsScreen>,
    panel: Single<'_, '_, Entity, With<Panel>>,
    store: Option<Res<'_, SettingsStore>>,
    (keymap, labels, actions): (Res<'_, Keymap>, Res<'_, KeyLabels>, Res<'_, ActionList>),
    screens: Option<Res<'_, Screens>>,
) {
    let theme = theme.clone();
    let mut list = Entity::PLACEHOLDER;
    commands.entity(*panel).with_children(|panel| {
        if screen.page() == Page::Advanced {
            panel
                .spawn((
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: px(theme.gap),
                        flex_shrink: 0.0,
                        ..default()
                    },
                    UiRow,
                ))
                .with_children(|row| {
                    row.spawn(text(
                        texts.get("mossholm.options.show"),
                        theme.row_font_size,
                        theme.text,
                    ));
                    row.spawn((
                        cycler(
                            "level",
                            LEVELS.map(|(_, label)| texts.get(label)).to_vec(),
                            screen.level,
                            &theme,
                        ),
                        LevelChoice,
                    ));
                });
        }
        list = spawn_scroll(panel, RowList, &theme);
    });
    if screen.page() == Page::Keys {
        commands.entity(list).with_children(|list| {
            keys::spawn_page(list, &actions, &keymap, &labels, &texts, &theme);
        });
        return;
    }
    if let Some(store) = store {
        spawn_rows(
            &mut commands,
            list,
            &screen,
            &store,
            screens.as_deref(),
            &texts,
            &theme,
        );
    }
}

/// Replaces the rows of Advanced after a change of level.
fn refill_rows(
    mut commands: Commands<'_, '_>,
    theme: Res<'_, UiTheme>,
    screen: Res<'_, OptionsScreen>,
    list: Single<'_, '_, Entity, (With<RowList>, With<ScrollArea>)>,
    store: Option<Res<'_, SettingsStore>>,
    screens: Option<Res<'_, Screens>>,
    texts: Res<'_, Texts>,
) {
    commands
        .entity(*list)
        .despawn_children()
        .insert(ScrollPosition::default());
    if let Some(store) = store {
        spawn_rows(
            &mut commands,
            *list,
            &screen,
            &store,
            screens.as_deref(),
            &texts,
            &theme,
        );
    }
}

/// The rows of the chosen page: its settings, or for Advanced all those up to the level, under
/// their section's name.
fn spawn_rows(
    commands: &mut Commands<'_, '_>,
    list: Entity,
    screen: &OptionsScreen,
    store: &SettingsStore,
    screens: Option<&Screens>,
    texts: &Texts,
    theme: &UiTheme,
) {
    let page = screen.page();
    let level = screen.level();
    let advanced = page == Page::Advanced;
    commands.entity(list).with_children(|list| {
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
                list.spawn(text(title, theme.button_font_size, theme.text));
            }
            rows::spawn_row(list, meta, store, screens, texts, theme);
        }
    });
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

/// Another language, or its files read again: the screen is made again in the new words.
fn follow_texts(
    texts: Res<'_, Texts>,
    open: Option<Res<'_, State<OptionsOpen>>>,
    mut commands: Commands<'_, '_>,
) {
    if texts.is_changed() && open.is_some() {
        commands.queue(reword);
    }
}

/// The page, its scroll and the focused setting stay, and what "Undo changes" puts back.
fn reword(world: &mut World) {
    let focused = world
        .get_resource::<InputFocus>()
        .and_then(InputFocus::get)
        .and_then(|focused| rows::setting_of(world, focused));
    let mut scrolls = world.query_filtered::<&ScrollPosition, With<RowList>>();
    let scroll = scrolls.single(world).ok().cloned();
    close_options(world);
    run(world, spawn_screen);
    run(world, fill_panel);
    let mut lists = world.query_filtered::<&mut ScrollPosition, With<RowList>>();
    if let (Some(scroll), Ok(mut list)) = (scroll, lists.single_mut(world)) {
        *list = scroll;
    }
    let widget = focused.and_then(|setting| rows::widget_of(world, setting));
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
        let mut panels = world.query_filtered::<Entity, With<Panel>>();
        let Ok(panel) = panels.single(world) else {
            return;
        };
        finish_edits(world);
        world.resource_mut::<OptionsScreen>().page = page;
        world.entity_mut(panel).despawn_children();
        run(world, fill_panel);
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

/// The node of a line that takes no room while it says nothing.
fn line_node(said: &str) -> Node {
    Node {
        display: if said.is_empty() {
            Display::None
        } else {
            Display::Flex
        },
        flex_shrink: 0.0,
        ..default()
    }
}

/// Says why changes are not saved, if they are not.
fn follow_saves(
    store: Option<Res<'_, SettingsStore>>,
    texts: Res<'_, Texts>,
    mut notices: Query<'_, '_, (Entity, &mut SaveNotice)>,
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
    for (entity, mut notice) in &mut notices {
        if notice.0 != said {
            notice.0.clone_from(&said);
            commands
                .entity(entity)
                .insert((Text::new(said.clone()), line_node(&said)));
        }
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
