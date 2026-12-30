//! The world list (`MenuScreen::Solo`): the worlds of the binary's worlds folder
//! ([`WorldList`], filled by the binary that offers Solo), each with Play and Delete (after a
//! confirmation), and Back. A world holding blocks no loaded pack defines (ADR 0037) is
//! listed as such, and its Play opens a panel that names them and says what removing them
//! does; only "Back up and remove" plays it (no "play anyway"). A world whose last start could
//! not read chunks around its spawn point is treated the same way ("Back up and repair"). Every
//! action is a [`SoloRequest`]: the client never touches world files (it may not depend on the
//! server crate that owns them, ADR 0018); the `game` binary answers off the main thread and
//! refills the list. Where each piece is and how it looks is `assets/ui/menus/solo.ron`
//! (ADR 0079): the rows and the panels are its lists, filled here.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::FocusedInput;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, SelectAllOnFocus, ValueChange};
use game_content::pack::OnDeath;

use self::view::{Built, Order, Standing, WorldView};
use super::MenuScreen;
use super::create::NAME_CHARS;
use crate::fields::{FieldValue, SettingKey};
use crate::looks::actions::{ItemActions, Opening};
use crate::looks::{
    self, DrawAgain, DrawnAgain, Facts, Item, LongItems, MenuScroll, MenuValue, Menus, Parts,
    RowLook, Widget,
};
use crate::messages::{PlayerMessage, Tell};
use crate::previews::{self, PreviewKey, PreviewStamp, RefusedPreviews};
use crate::search::MAX_SEARCH_CHARS;
use crate::settings::{Save, SettingsStore, change_setting};
use crate::texts::{InterfaceSettings, Said, Texts, WorldOrder};
use crate::ui::escape::EscapePresses;
use crate::ui::long::{KnownHeights, LongList, LongLists, RowKey};
use crate::ui::recall::{Arranges, SafeAnswer, Step};
use crate::ui::scroll;
use crate::ui::search::{self, SearchField};
use crate::ui::theme::UiTheme;

mod view;

/// The number of the list of a menu, which has one.
const ONLY: u8 = 0;

/// Makes `entity`, a field of a menu's look, its search, where `typed` is typed already.
fn search_field(entity: &mut EntityCommands<'_>, typed: &str) -> Widget {
    search::searches(entity, ONLY, typed);
    Widget::TextField {
        initial: typed.to_owned(),
        max: MAX_SEARCH_CHARS,
    }
}

/// A world as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldEntry {
    /// Its folder name: what plays and deletes it.
    pub id: String,
    pub name: String,
    pub last_played: Option<SystemTime>,
    pub status: WorldStatus,
    /// The titles of what it is made of beyond the usual: its game when several are installed,
    /// then the packs added to it (ADR 0072).
    pub packs: Vec<String>,
    /// The mode its players start in, by its full name (ADR 0099); `None` where it has none.
    pub mode: Option<String>,
    /// Whether it allows cheats (chosen when it was created, ADR 0031).
    pub allow_cheats: bool,
    /// Whether a cheat was ever used in it.
    pub cheats_used: bool,
    /// Its picture, when its folder has one.
    pub preview: Option<PreviewStamp>,
}

impl WorldEntry {
    fn preview_key(&self) -> Option<PreviewKey> {
        self.preview.map(|stamp| PreviewKey {
            id: self.id.clone(),
            stamp,
        })
    }
}

/// Whether a listed world can be played or deleted now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldStatus {
    Ready,
    /// Open in another game or server: neither played nor deleted.
    Locked,
    /// This build cannot read it (the reason): deleted only.
    Unreadable(Said),
    /// A deletion stopped half way: deleted only.
    PartlyDeleted,
    /// Blocks no loaded pack defines (ADR 0037): Play asks before they are removed.
    MissingContent(MissingSummary),
    /// A removal of missing content was interrupted: Play resumes it without asking again.
    RemovalInterrupted,
    /// Saved chunks around its spawn point its last start could not read: Play asks before they
    /// are generated again.
    DamagedSpawn(DamagedSummary),
    /// Another version of the world generator made its land: Play asks before the land nobody went
    /// to comes from this build's.
    NewLand(NewLandSummary),
}

/// What agreeing to a world's new land takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewLandSummary {
    /// The consent token the server asks for (`SoloRequest::PlayWithNewLand`).
    pub token: String,
}

/// A world's unreadable spawn chunks as the list and the panel show them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DamagedSummary {
    pub chunks: usize,
    /// The consent token the server asks for (`SoloRequest::PlayRegeneratingSpawn`).
    pub token: String,
}

/// A world's missing content as the list and the panel show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingSummary {
    /// Each pack missing blocks come from, with how many, sorted.
    pub packs: Vec<(String, usize)>,
    /// The missing block names, sorted.
    pub blocks: Vec<String>,
    /// The consent token the server asks for (`SoloRequest::PlayRemovingMissing`).
    pub token: String,
}

impl MissingSummary {
    /// `forest (2), ruins (1)`.
    fn packs_text(&self) -> String {
        self.packs
            .iter()
            .map(|(pack, blocks)| format!("{pack} ({blocks})"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// How many missing blocks the panel names before "and N more".
const NAMED_BLOCKS: usize = 5;

/// The world list the Solo screen shows. Written by the binary that offers Solo.
#[derive(Resource, Default, Debug)]
pub struct WorldList {
    pub worlds: Vec<WorldEntry>,
    /// The list was read at least once (until then the screen says it is loading).
    pub loaded: bool,
    /// A request is being answered: the actions wait.
    pub busy: bool,
    /// That request copies a world: it may last.
    pub copying: bool,
    /// Why the last request failed.
    pub error: Option<String>,
    /// The world a request just made, to bring in sight.
    pub made: Option<String>,
}

/// What the Solo screen asks of the binary.
#[derive(Event, Clone, Debug, PartialEq, Eq)]
pub enum SoloRequest {
    /// Read the worlds folder again.
    Refresh,
    /// Start the world `id` and enter its session.
    Play(String),
    /// Delete the world `id`, then read the folder again.
    Delete(String),
    /// Give the world `id` the name `name` to show (the binary checks it), then read the folder again.
    Rename { id: String, name: String },
    /// Copy the world `id`, then read the folder again.
    Copy(String),
    /// Show the folder of the world `id` in the system's file explorer.
    ShowFolder(String),
    /// Back up the world `id`, remove its missing content (the player confirmed the panel),
    /// then play it. `token` is the one the list showed: the server refuses it if the content
    /// changed since.
    PlayRemovingMissing { id: String, token: String },
    /// Back up the world `id`, generate its unreadable spawn chunks again (the player confirmed
    /// the panel), then play it. `token` is the one the list showed.
    PlayRegeneratingSpawn { id: String, token: String },
    /// Back up the world `id`, go on with this build's land where nobody went (the player confirmed
    /// the panel), then play it. `token` is the one the list showed.
    PlayWithNewLand { id: String, token: String },
    /// Create a world named `name` (the binary checks it), with `seed` or a random one, that
    /// allows cheats or not (for good, ADR 0031), whose players start in `mode`, by its full name (for good too, ADR
    /// 0099; what the packs propose without), where who dies drops or keeps what they hold (for
    /// good too, ADR 0091; what the game proposes without), of the game pack `game` (the binary's own
    /// without) and with `packs` added to it (ADR 0072), then read the folder again.
    Create {
        name: String,
        seed: Option<u64>,
        allow_cheats: bool,
        mode: Option<String>,
        on_death: Option<OnDeath>,
        game: Option<String>,
        packs: Vec<String>,
    },
}

/// What a row says of a world's cheats: used, else allowed, else nothing.
fn cheats_text(world: &WorldEntry, texts: &Texts) -> Option<String> {
    if world.cheats_used {
        Some(texts.get("mossholm.solo.cheats_used"))
    } else {
        world
            .allow_cheats
            .then(|| texts.get("mossholm.solo.cheats_allowed"))
    }
}

/// What a Solo screen button does.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
enum SoloAction {
    Play(String),
    /// Play a world with missing content: opens the panel first (id, name, what is missing).
    PlayMissing(String, String, MissingSummary),
    ConfirmRemoveMissing,
    CancelRemoveMissing,
    /// Play a world with unreadable spawn chunks: opens the panel first (id, name, how many).
    PlayDamaged(String, String, DamagedSummary),
    ConfirmRepair,
    CancelRepair,
    /// Play a world whose land is older: opens the panel first (id, name, its token).
    PlayNewLand(String, String, NewLandSummary),
    ConfirmNewLand,
    CancelNewLand,
    /// Asks for a confirmation first (the world's id and name).
    Delete(String, String),
    ConfirmDelete,
    CancelDelete,
    /// Asks for the new name first (the world's id and name).
    Rename(String, String),
    ConfirmRename,
    CancelRename,
    Copy(String),
    ShowFolder(String),
    NewWorld,
    Back,
    /// Turns the order of the list round.
    Reverse,
}

/// What is typed in the search. Kept while the player goes to the creation form and back, forgotten on the
/// title and by a world just made, which is to be seen.
#[derive(Resource, Default)]
struct WorldSearch(String);

/// The choice of the order.
#[derive(Component)]
struct OrderChooser;

/// The field of a world's new name.
#[derive(Component, Default)]
struct NewName {
    /// Enter or the button: to send once the keys of the frame are in the text.
    ended: bool,
}

/// The world being given another name.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Renaming {
    id: String,
    name: String,
    /// In the field, for one built again.
    typed: String,
}

/// The screen's own state. `played` is written at once by the observer (its commands apply
/// later), so a second Play in the same frame asks nothing.
#[derive(Resource, Default)]
struct SoloScreen {
    /// The world whose deletion awaits a confirmation (id, name).
    confirm: Option<(String, String)>,
    /// The world whose missing content awaits a decision (id, name, what is missing).
    remove: Option<(String, String, MissingSummary)>,
    /// The world whose unreadable spawn chunks await a decision (id, name, how many).
    repair: Option<(String, String, DamagedSummary)>,
    /// The world whose new land awaits a decision (id, name, its token).
    new_land: Option<(String, String, NewLandSummary)>,
    /// The world whose new name is asked for.
    rename: Option<Renaming>,
    played: bool,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<WorldList>()
        .init_resource::<SoloScreen>()
        .init_resource::<WorldSearch>()
        .init_resource::<WorldView>()
        .init_resource::<InterfaceSettings>()
        .add_systems(OnEnter(MenuScreen::Main), forget_search)
        .add_systems(OnEnter(MenuScreen::Solo), (start, open_solo).chain())
        .add_systems(
            DrawAgain,
            (forget_heights, open_solo)
                .chain()
                .run_if(in_state(MenuScreen::Solo)),
        )
        .add_systems(OnExit(MenuScreen::Solo), previews::forget)
        .add_systems(
            Update,
            (
                send_new_name
                    .run_if(any_with_component::<NewName>)
                    .before(show_worlds)
                    .in_set(crate::schedule::ClientSet::Ui),
                show_worlds
                    .run_if(in_state(MenuScreen::Solo))
                    .run_if(list_or_screen_changed)
                    .after(search::tell)
                    .before(LongLists::Plan)
                    .in_set(crate::schedule::ClientSet::Ui),
                build_rows
                    .run_if(in_state(MenuScreen::Solo))
                    .in_set(LongLists::Build),
                open_actions
                    .run_if(any_with_component::<Opening>)
                    // Once the list is as it is in this frame.
                    .after(LongLists::Place)
                    .in_set(crate::schedule::ClientSet::Ui),
            ),
        )
        .add_observer(on_activate)
        .add_observer(on_typed)
        .add_observer(on_ordered)
        .add_observer(end_name_on_enter)
        .add_observer(see_the_new_world);
}

fn forget_search(mut search: ResMut<'_, WorldSearch>) {
    search.0.clear();
}

fn see_the_new_world(request: On<'_, '_, SoloRequest>, mut search: ResMut<'_, WorldSearch>) {
    if matches!(request.event(), SoloRequest::Create { .. }) {
        search.0.clear();
    }
}

fn on_typed(
    typed: On<'_, '_, ValueChange<String>>,
    fields: Query<'_, '_, (), With<SearchField>>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    mut search: ResMut<'_, WorldSearch>,
) {
    if fields.contains(typed.source) && screen.is_some_and(|on| *on.get() == MenuScreen::Solo) {
        search.0.clone_from(&typed.value);
    }
}

/// Whether the store takes `typed` for a name: something to see, nothing hidden. The field holds no more characters than it
/// takes.
fn is_a_name(typed: &str) -> bool {
    let name = typed.trim();
    !name.is_empty() && !name.chars().any(game_protocol::is_hidden)
}

fn end_name_on_enter(
    input: On<'_, '_, FocusedInput<KeyboardInput>>,
    mut fields: Query<'_, '_, &mut NewName>,
) {
    let key = &input.input;
    if matches!(key.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
        && key.state == ButtonState::Pressed
        && !key.repeat
        && let Ok(mut field) = fields.get_mut(input.event_target())
    {
        field.ended = true;
    }
}

/// Follows the name typed, once the keys of the frame are in it: its button waits for one that can be, and it is sent when
/// it is ended.
fn send_new_name(
    mut fields: Query<'_, '_, (&mut NewName, &EditableText)>,
    buttons: Query<'_, '_, (Entity, &SoloAction, Has<InteractionDisabled>)>,
    mut state: ResMut<'_, SoloScreen>,
    list: Res<'_, WorldList>,
    mut commands: Commands<'_, '_>,
) {
    for (mut field, text) in &mut fields {
        if !text.pending_edits.is_empty() {
            continue;
        }
        let typed = text.value().to_string();
        let can_be = is_a_name(&typed) && !list.busy && !state.played;
        // What is typed is there already: nothing is to be built again for it.
        if let Some(renaming) = &mut state.bypass_change_detection().rename {
            renaming.typed.clone_from(&typed);
        }
        for (button, action, disabled) in &buttons {
            if *action != SoloAction::ConfirmRename || disabled != can_be {
                continue;
            }
            if can_be {
                commands.entity(button).remove::<InteractionDisabled>();
            } else {
                commands.entity(button).insert(InteractionDisabled);
            }
        }
        if std::mem::take(&mut field.ended)
            && can_be
            && let Some(Renaming { id, name, .. }) = state.rename.take()
        {
            let new = typed.trim();
            if new != name {
                let name = new.to_owned();
                commands.trigger(SoloRequest::Rename { id, name });
            }
        }
    }
}

fn on_ordered(
    chosen: On<'_, '_, ValueChange<usize>>,
    choosers: Query<'_, '_, (), With<OrderChooser>>,
    mut commands: Commands<'_, '_>,
) {
    if choosers.contains(chosen.source)
        && let Some(&order) = WorldOrder::ALL.get(chosen.value)
    {
        let value = FieldValue::Text(order.name().to_owned());
        commands.queue(move |world: &mut World| {
            remember(world, "world_order", value, |now| now.world_order = order);
        });
    }
}

/// Keeps `value` for the next time, in the file of the settings; where that cannot be, for this one, by `set`, and
/// the player is told.
fn remember(
    world: &mut World,
    field: &'static str,
    value: FieldValue,
    set: impl FnOnce(&mut InterfaceSettings),
) {
    let key = SettingKey::new("interface", field);
    if let Err(error) = change_setting(world, key, Some(value), Save::Now) {
        debug!("the order of the worlds is not remembered: {error}");
        set(&mut world.resource_mut::<InterfaceSettings>());
        world.trigger(Tell(PlayerMessage::OrderNotKept));
    } else if (world.get_resource::<SettingsStore>())
        .is_some_and(|store| store.read_only().is_some())
    {
        world.trigger(Tell(PlayerMessage::OrderNotKept));
    }
}

/// Nothing is asked yet, and the worlds are listed again.
fn start(
    mut commands: Commands<'_, '_>,
    mut state: ResMut<'_, SoloScreen>,
    mut view: ResMut<'_, WorldView>,
) {
    *state = SoloScreen::default();
    view.before = None;
    commands.trigger(SoloRequest::Refresh);
}

/// The rows are drawn from other files: they may have other heights.
fn forget_heights(known: Option<ResMut<'_, KnownHeights>>) {
    if let Some(mut known) = known {
        known.forget(WORLDS);
    }
}

fn open_solo(
    mut commands: Commands<'_, '_>,
    state: Res<'_, SoloScreen>,
    list: Res<'_, WorldList>,
    refused: Res<'_, RefusedPreviews>,
    (search, settings): (Res<'_, WorldSearch>, Res<'_, InterfaceSettings>),
    mut view: ResMut<'_, WorldView>,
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
    view.read(&list.worlds, &texts, order_of(&settings));
    view.look_for(&search.0);
    let found = view.found();
    view.show(found);
    let shown = Shown {
        list: &list,
        refused: &refused,
        state: &state,
        typed: &search.0,
        order: order_of(&settings),
        built: &view.built,
        keys: &view.keys,
    };
    draw(&mut commands, Draws::Menu, &shown, parts);
}

/// "5 min ago", from the file times: relative, so no time zone is needed.
pub fn last_played_text(last_played: Option<SystemTime>, now: SystemTime, texts: &Texts) -> String {
    let Some(at) = last_played else {
        return String::new();
    };
    let ago = now.duration_since(at).unwrap_or(Duration::ZERO).as_secs();
    let (key, count) = match ago {
        0..60 => return texts.get("mossholm.solo.played_now"),
        60..3_600 => ("mossholm.solo.played_minutes", ago / 60),
        3_600..86_400 => ("mossholm.solo.played_hours", ago / 3_600),
        86_400..2_592_000 => ("mossholm.solo.played_days", ago / 86_400),
        _ => ("mossholm.solo.played_months", ago / 2_592_000),
    };
    texts.say(key, &[&count])
}

fn status_text(status: &WorldStatus, texts: &Texts) -> Option<String> {
    Some(match status {
        WorldStatus::Ready => return None,
        WorldStatus::Locked => texts.get("mossholm.solo.locked"),
        WorldStatus::Unreadable(reason) => {
            texts.say("mossholm.solo.unreadable", &[&reason.word(texts)])
        }
        WorldStatus::PartlyDeleted => texts.get("mossholm.solo.partly_deleted"),
        WorldStatus::MissingContent(missing) => texts.say(
            "mossholm.solo.missing",
            &[&missing.blocks.len(), &missing.packs_text()],
        ),
        WorldStatus::RemovalInterrupted => texts.get("mossholm.solo.removal_interrupted"),
        WorldStatus::DamagedSpawn(damaged) => {
            texts.say("mossholm.solo.damaged", &[&damaged.chunks])
        }
        WorldStatus::NewLand(_) => texts.get("mossholm.solo.new_land"),
    })
}

fn list_or_screen_changed(
    list: Res<'_, WorldList>,
    refused: Res<'_, RefusedPreviews>,
    screen: Res<'_, SoloScreen>,
    search: Res<'_, WorldSearch>,
    settings: Res<'_, InterfaceSettings>,
    texts: Res<'_, Texts>,
) -> bool {
    list.is_changed()
        || refused.is_changed()
        || screen.is_changed()
        || search.is_changed()
        || settings.is_changed()
        || texts.is_changed()
}

fn order_of(settings: &InterfaceSettings) -> Order {
    (settings.world_order, settings.world_order_reversed)
}

/// What becomes of the place in the list as it is filled again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    /// The list is what it was: it stays where it is scrolled.
    Same,
    /// A search begins: the place is noted, to come back to.
    Leave,
    /// Other words: the first found is in sight.
    Top,
    /// The search ends: back to the world with the focus, or to where it began.
    Back,
    /// Another order: the world with the focus, or the first in sight, stays where it is.
    Keep,
}

fn keep_place(world: &mut World, column: Entity, place: Place) {
    let anchor = match place {
        Place::Same => return,
        Place::Leave | Place::Top => None,
        Place::Back => {
            let before = world.resource_mut::<WorldView>().before.take();
            scroll::focused_row(world, column).or(before)
        }
        Place::Keep => scroll::place_of(world, column),
    };
    if place == Place::Leave {
        let before = scroll::place_of(world, column);
        world.resource_mut::<WorldView>().before = before;
    }
    let to = anchor.as_ref().map_or(0.0, |anchor| anchor.scrolled);
    if let Some(mut scroll) = world.get_mut::<ScrollPosition>(column) {
        scroll.0.y = to;
    }
    if let Some(anchor) = anchor
        && let Ok(mut column) = world.get_entity_mut(column)
    {
        column.insert(anchor);
    }
}

/// Builds what changes of the screen again when the list, what is asked or what is found changed. A letter that
/// leaves the same worlds found builds nothing.
fn show_worlds(
    mut columns: Query<'_, '_, (Entity, &mut ScrollPosition), With<MenuScroll>>,
    list: Res<'_, WorldList>,
    refused: Res<'_, RefusedPreviews>,
    state: Res<'_, SoloScreen>,
    (search, settings): (Res<'_, WorldSearch>, Res<'_, InterfaceSettings>),
    mut view: ResMut<'_, WorldView>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((column, mut scroll)) = columns.single_mut() else {
        return;
    };
    let order = order_of(&settings);
    let sorted = view.is_sorted_by(order);
    if texts.is_changed() {
        commands.queue(|world: &mut World| {
            if let Some(mut known) = world.get_resource_mut::<KnownHeights>() {
                known.forget(WORLDS);
            }
        });
    }
    if list.is_changed() || texts.is_changed() {
        view.read(&list.worlds, &texts, order);
    } else if !sorted {
        view.sort(&list.worlds, order);
    }
    let other_words = view.look_for(&search.0);
    let found = view.found();
    let said = [
        ("found", found_text(&list, &found, &texts)),
        ("direction", direction_text(order, &texts)),
    ];
    commands.queue(move |world: &mut World| {
        let mut values = world.query::<(&MenuValue, &mut Text)>();
        for (value, mut text) in values.iter_mut(world) {
            let words = said.iter().find(|(name, _)| *name == value.0);
            if let Some((_, words)) = words.filter(|(_, words)| *words != text.0) {
                text.0.clone_from(words);
            }
        }
    });
    let anew = list.is_changed()
        || refused.is_changed()
        || state.is_changed()
        || texts.is_changed()
        || found != view.built;
    if !anew {
        return;
    }
    let place = match (view.built.searching, found.searching) {
        (false, true) => Place::Leave,
        (true, false) => Place::Back,
        _ if other_words => Place::Top,
        _ if !sorted => Place::Keep,
        _ => Place::Same,
    };
    commands.queue(move |world: &mut World| keep_place(world, column, place));
    view.show(found);
    // An error is told above the worlds: never out of sight.
    if list.is_changed() && list.error.is_some() {
        scroll.0 = Vec2::ZERO;
    }
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let shown = Shown {
        list: &list,
        refused: &refused,
        state: &state,
        typed: &search.0,
        order,
        built: &view.built,
        keys: &view.keys,
    };
    draw(&mut commands, Draws::Column(column), &shown, parts);
    commands.queue(|world: &mut World| {
        let mut list = world.resource_mut::<WorldList>();
        if let Some(id) = list.bypass_change_detection().made.take() {
            crate::ui::long::reach(world, &id);
        }
    });
}

/// Builds the rows that come near what is in sight, in a list too long to be built whole.
fn build_rows(
    lists: Query<'_, '_, (Entity, &LongList, &RowLook)>,
    list: Res<'_, WorldList>,
    refused: Res<'_, RefusedPreviews>,
    state: Res<'_, SoloScreen>,
    (search, settings): (Res<'_, WorldSearch>, Res<'_, InterfaceSettings>),
    view: Res<'_, WorldView>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, long, look) in &lists {
        if !long.asks() {
            continue;
        }
        let parts = Parts {
            menus: &menus,
            theme: &theme,
            texts: &texts,
            server: server.as_deref(),
        };
        let shown = Shown {
            list: &list,
            refused: &refused,
            state: &state,
            typed: &search.0,
            order: order_of(&settings),
            built: &view.built,
            keys: &view.keys,
        };
        let rows = Draws::Rows(entity, long, look);
        draw(&mut commands, rows, &shown, parts);
    }
}

/// Opens what may be done with a world.
fn open_actions(
    asked: Query<'_, '_, (Entity, &ItemActions), With<Opening>>,
    parents: Query<'_, '_, &ChildOf>,
    list: Res<'_, WorldList>,
    refused: Res<'_, RefusedPreviews>,
    state: Res<'_, SoloScreen>,
    (search, settings): (Res<'_, WorldSearch>, Res<'_, InterfaceSettings>),
    view: Res<'_, WorldView>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    mut commands: Commands<'_, '_>,
) {
    for (of, actions) in &asked {
        commands.entity(of).remove::<Opening>();
        let Some(root) = parents.iter_ancestors(of).last() else {
            continue;
        };
        let parts = Parts {
            menus: &menus,
            theme: &theme,
            texts: &texts,
            server: server.as_deref(),
        };
        let shown = Shown {
            list: &list,
            refused: &refused,
            state: &state,
            typed: &search.0,
            order: order_of(&settings),
            built: &view.built,
            keys: &view.keys,
        };
        let actions = Draws::Actions(root, of, actions);
        draw(&mut commands, actions, &shown, parts);
    }
}

/// "3 of 100", while something is looked for.
fn found_text(list: &WorldList, found: &Built, texts: &Texts) -> String {
    if !found.searching {
        return String::new();
    }
    let (some, all) = (found.worlds.len(), list.worlds.len());
    texts.say("mossholm.solo.found", &[&some, &all])
}

fn direction_text(order: Order, texts: &Texts) -> String {
    texts.get(match order {
        (WorldOrder::Played, false) => "mossholm.solo.latest_first",
        (WorldOrder::Played, true) => "mossholm.solo.oldest_first",
        (WorldOrder::Name, false) => "mossholm.solo.a_to_z",
        (WorldOrder::Name, true) => "mossholm.solo.z_to_a",
        (WorldOrder::Trouble, false) => "mossholm.solo.trouble_first",
        (WorldOrder::Trouble, true) => "mossholm.solo.trouble_last",
    })
}

/// What the screen is built from.
struct Shown<'a> {
    list: &'a WorldList,
    refused: &'a RefusedPreviews,
    state: &'a SoloScreen,
    /// In the search.
    typed: &'a str,
    order: Order,
    built: &'a Built,
    keys: &'a Arc<[RowKey]>,
}

/// The list of the worlds, in its look.
const WORLDS: &str = "worlds";

/// What is built.
enum Draws<'a> {
    Menu,
    /// What changes of it, in its scrolled column.
    Column(Entity),
    /// The rows a long list asks for.
    Rows(Entity, &'a LongList, &'a RowLook),
    /// What may be done with a world, over the menu of this root.
    Actions(Entity, Entity, &'a ItemActions),
}

/// Builds the screen from its look, or a part of it.
fn draw(commands: &mut Commands<'_, '_>, what: Draws<'_>, shown: &Shown<'_>, parts: Parts<'_>) {
    let &Shown {
        list,
        refused,
        state,
        typed,
        order,
        built,
        keys,
    } = shown;
    let texts = parts.texts;
    let now = SystemTime::now();
    let idle = !list.busy && !state.played;
    let asked = question(state, texts);
    let listed = asked.is_none() && list.loaded;
    let holds = |condition: &str| match condition {
        "error" => list.error.is_some(),
        // A first reading that failed shows its error, not a load that never ends.
        "loading" => asked.is_none() && !list.loaded && list.error.is_none(),
        "list" => listed,
        "copying" => list.copying,
        "empty" => listed && list.worlds.is_empty(),
        "searching" => listed && built.searching,
        "no-match" => listed && built.worlds.is_empty() && !list.worlds.is_empty(),
        other => asked.as_ref().is_some_and(|(name, _)| *name == other),
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, item: Option<&Item>| {
        let world = || {
            let item = item?;
            list.worlds.get(item.at).filter(|world| world.id == item.id)
        };
        if action == "clear-search" {
            search::clears(button, ONLY, typed);
            return true;
        }
        let (does, enabled) = match action {
            "new-world" => (SoloAction::NewWorld, true),
            "reverse-order" => {
                button.insert(Arranges);
                (SoloAction::Reverse, true)
            }
            "back" => {
                button.insert(EscapePresses::Screen);
                (SoloAction::Back, true)
            }
            "confirm-delete" => (SoloAction::ConfirmDelete, idle),
            "cancel-delete" => (SoloAction::CancelDelete, true),
            "confirm-rename" => {
                let typed = state.rename.as_ref().map(|renaming| &renaming.typed);
                let can_be = typed.is_some_and(|typed| is_a_name(typed));
                (SoloAction::ConfirmRename, idle && can_be)
            }
            "cancel-rename" => (SoloAction::CancelRename, true),
            "confirm-remove-missing" => (SoloAction::ConfirmRemoveMissing, idle),
            "cancel-remove-missing" => (SoloAction::CancelRemoveMissing, true),
            "confirm-repair" => (SoloAction::ConfirmRepair, idle),
            "cancel-repair" => (SoloAction::CancelRepair, true),
            "confirm-new-land" => (SoloAction::ConfirmNewLand, idle),
            "cancel-new-land" => (SoloAction::CancelNewLand, true),
            "play" => {
                let Some(world) = world() else {
                    return false;
                };
                play(world, idle)
            }
            "delete" => {
                let Some(world) = world() else {
                    return false;
                };
                let delete = SoloAction::Delete(world.id.clone(), world.name.clone());
                (delete, idle && world.status != WorldStatus::Locked)
            }
            "rename" | "copy" | "show-folder" => {
                let Some(world) = world() else {
                    return false;
                };
                let id = world.id.clone();
                match action {
                    "rename" => (
                        SoloAction::Rename(id, world.name.clone()),
                        idle && may_be_renamed(&world.status),
                    ),
                    "copy" => (SoloAction::Copy(id), idle && may_be_copied(&world.status)),
                    // Whatever its state: that is where it is mended.
                    _ => (SoloAction::ShowFolder(id), true),
                }
            }
            _ => return false,
        };
        if action.starts_with("cancel-") {
            button.insert(EscapePresses::Question);
            // The keyboard begins in the field of a name.
            if action != "cancel-rename" {
                button.insert(SafeAnswer);
            }
        }
        if !enabled {
            button.insert(InteractionDisabled);
        }
        button.insert(does);
        true
    };
    let value = |name: &str| match name {
        "error" => list.error.clone(),
        "found" => Some(found_text(list, built, texts)),
        "direction" => Some(direction_text(order, texts)),
        _ => None,
    };
    let widget = |entity: &mut EntityCommands<'_>, of: &str, _: Option<&Item>| match of {
        "search" => Some(search_field(entity, typed)),
        "new-name" => {
            let renaming = state.rename.as_ref()?;
            entity.insert((NewName::default(), SafeAnswer, SelectAllOnFocus));
            Some(Widget::TextField {
                initial: renaming.typed.clone(),
                max: NAME_CHARS,
            })
        }
        "sort" => {
            entity.insert(OrderChooser);
            let key = SettingKey::new("interface", "world_order").text_key();
            let word = |order: &WorldOrder| texts.get(&format!("{key}.choice.{}", order.name()));
            Some(Widget::Cycler {
                choices: WorldOrder::ALL.iter().map(word).collect(),
                selected: (WorldOrder::ALL.iter().position(|one| *one == order.0)).unwrap_or(0),
            })
        }
        _ => None,
    };
    let item = |at: usize| -> Option<Item> {
        let world = list.worlds.get(at)?;
        let preview = (world.preview_key()).filter(|key| !refused.contains(key));
        Some(Item {
            id: world.id.clone(),
            values: values(world, now, texts),
            holds: conditions(world, preview.is_some()),
            preview,
            at,
            ..Item::default()
        })
    };
    let world = |row: usize| item(*built.worlds.get(row)?);
    let items = |name: &str| -> Vec<Item> {
        match name {
            "question" => asked
                .iter()
                .flat_map(|(_, lines)| lines)
                .map(|line| Item {
                    id: String::new(),
                    values: vec![("line", line.clone())],
                    ..Item::default()
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let facts = Facts {
        holds: &holds,
        act: &act,
        value: &value,
        items: &items,
        long: Some(LongItems {
            of: WORLDS,
            keys,
            item: &world,
        }),
        widget: &widget,
        notice: None,
        status: None,
        focus: false,
        backdrop: parts.theme.backdrop,
    };
    match what {
        Draws::Column(column) => looks::refill(commands, column, "solo", parts, facts),
        Draws::Rows(list, long, look) => {
            looks::long_rows(commands, (list, long, look), "solo", parts, facts);
        }
        Draws::Actions(root, of, actions) => {
            // Its row may be of a list read again since.
            if let Some(item) = item(actions.at).filter(|item| item.id == actions.id) {
                let of = (root, of, actions);
                looks::actions::open(commands, of, &item, "solo", parts, facts);
            }
        }
        Draws::Menu => {
            let despawn = (DespawnOnExit(MenuScreen::Solo), Step("solo"), DrawnAgain);
            looks::spawn(commands, "solo", despawn, parts, facts);
        }
    }
}

/// What is asked before the list is back: the look's condition for it, and its lines.
fn question(state: &SoloScreen, texts: &Texts) -> Option<(&'static str, Vec<String>)> {
    if let Some((_, name)) = &state.confirm {
        let line = texts.say("mossholm.solo.delete_question", &[name]);
        return Some(("ask-delete", vec![line]));
    }
    if let Some(Renaming { name, .. }) = &state.rename {
        let line = texts.say("mossholm.solo.rename_question", &[name]);
        return Some(("ask-rename", vec![line]));
    }
    if let Some((_, name, missing)) = &state.remove {
        return Some((
            "ask-remove-missing",
            missing_panel_text(name, missing, texts),
        ));
    }
    if let Some((_, name, damaged)) = &state.repair {
        return Some(("ask-repair", damaged_panel_text(name, damaged, texts)));
    }
    let (_, name, _) = state.new_land.as_ref()?;
    Some(("ask-new-land", new_land_panel_text(name, texts)))
}

/// The values of a world's row: one without anything to say is left out, so that no line is built
/// for it.
fn values(world: &WorldEntry, now: SystemTime, texts: &Texts) -> Vec<(&'static str, String)> {
    let said = |of: bool, key: &str| of.then(|| texts.get(key));
    let parts = [
        (
            "last-played",
            Some(last_played_text(world.last_played, now, texts)),
        ),
        (
            "mode",
            (world.mode.as_ref()).map(|mode| texts.name("mode", mode)),
        ),
        ("packs", Some(world.packs.join(", "))),
        (
            "cheats-allowed",
            said(world.allow_cheats, "mossholm.solo.cheats_allowed"),
        ),
        (
            "cheats-used",
            said(world.cheats_used, "mossholm.solo.cheats_used"),
        ),
        ("status", status_text(&world.status, texts)),
    ];
    let parts = (parts.into_iter())
        .filter_map(|(name, words)| Some((name, words.filter(|words| !words.is_empty())?)));
    [
        ("name", world.name.clone()),
        ("details", details(world, now, texts)),
    ]
    .into_iter()
    .chain(parts)
    .collect()
}

/// What holds of a world, for the `visible_if` of its row: from its typed status, never its words.
fn conditions(world: &WorldEntry, has_preview: bool) -> Vec<&'static str> {
    let mut holds = match Standing::of(&world.status) {
        Standing::Ready => vec!["ready", "can-play"],
        Standing::Asks => vec!["asks", "can-play"],
        Standing::Blocked => vec!["blocked"],
    };
    // What another game holds is not to be taken from it; all else may go.
    if world.status != WorldStatus::Locked {
        holds.push("can-delete");
    }
    if has_preview {
        holds.push("has-preview");
    }
    if world.allow_cheats {
        holds.push("cheats-allowed");
    }
    if world.cheats_used {
        holds.push("cheats-used");
    }
    holds
}

/// Whether a world of this status can be given another name: its `world.ron` is there, and nobody holds it.
fn may_be_renamed(status: &WorldStatus) -> bool {
    !matches!(
        status,
        WorldStatus::Locked | WorldStatus::PartlyDeleted | WorldStatus::Unreadable(_)
    )
}

/// Whether a world of this status can be copied (the store refuses the others). One that asks something first can: that is
/// when a copy is most useful.
fn may_be_copied(status: &WorldStatus) -> bool {
    may_be_renamed(status) && *status != WorldStatus::RemovalInterrupted
}

/// All that is known of a world in one line.
fn details(world: &WorldEntry, now: SystemTime, texts: &Texts) -> String {
    [
        Some(last_played_text(world.last_played, now, texts)),
        (world.mode.as_ref()).map(|mode| texts.name("mode", mode)),
        Some(world.packs.join(", ")),
        cheats_text(world, texts),
        status_text(&world.status, texts),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" - ")
}

/// What the Play button of `world` does, and whether it can be pressed.
fn play(world: &WorldEntry, idle: bool) -> (SoloAction, bool) {
    let (id, name) = (world.id.clone(), world.name.clone());
    match &world.status {
        WorldStatus::Ready | WorldStatus::RemovalInterrupted => (SoloAction::Play(id), idle),
        WorldStatus::MissingContent(missing) => {
            (SoloAction::PlayMissing(id, name, missing.clone()), idle)
        }
        WorldStatus::DamagedSpawn(damaged) => {
            (SoloAction::PlayDamaged(id, name, damaged.clone()), idle)
        }
        WorldStatus::NewLand(land) => (SoloAction::PlayNewLand(id, name, land.clone()), idle),
        WorldStatus::Locked | WorldStatus::Unreadable(_) | WorldStatus::PartlyDeleted => {
            (SoloAction::Play(id), false)
        }
    }
}

/// The panel's lines: what is missing, what removing it does, how to keep it.
pub fn missing_panel_text(name: &str, missing: &MissingSummary, texts: &Texts) -> Vec<String> {
    let shown: Vec<&str> = missing
        .blocks
        .iter()
        .take(NAMED_BLOCKS)
        .map(String::as_str)
        .collect();
    let mut blocks = shown.join(", ");
    let more = missing.blocks.len().saturating_sub(NAMED_BLOCKS);
    if more > 0 {
        blocks = texts.say("mossholm.menu.and_more", &[&blocks, &more]);
    }
    vec![
        texts.say(
            "mossholm.solo.missing_panel",
            &[&name, &missing.packs_text()],
        ),
        blocks,
        texts.get("mossholm.solo.missing_panel.remove"),
        texts.get("mossholm.solo.missing_panel.keep"),
    ]
}

/// The panel's lines for a world whose spawn chunks cannot be read: what a repair does, and
/// what else can be done.
fn damaged_panel_text(name: &str, damaged: &DamagedSummary, texts: &Texts) -> Vec<String> {
    vec![
        texts.say("mossholm.solo.damaged_panel", &[&damaged.chunks, &name]),
        texts.get("mossholm.solo.damaged_panel.repair"),
        texts.get("mossholm.solo.damaged_panel.instead"),
    ]
}

/// The panel's lines for a world whose land another version of the generator made: what is kept, what
/// changes, and that nothing obliges.
fn new_land_panel_text(name: &str, texts: &Texts) -> Vec<String> {
    vec![
        texts.say("mossholm.solo.new_land_panel", &[&name]),
        texts.get("mossholm.solo.new_land_panel.kept"),
        texts.get("mossholm.solo.new_land_panel.backup"),
    ]
}

fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (&SoloAction, Has<InteractionDisabled>)>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    mut state: ResMut<'_, SoloScreen>,
    mut next: ResMut<'_, NextState<MenuScreen>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((action, disabled)) = actions.get(activate.entity) else {
        return;
    };
    if disabled || screen.is_none_or(|screen| *screen.get() != MenuScreen::Solo) {
        return;
    }
    match action.clone() {
        SoloAction::Play(id) => {
            if !state.played {
                state.played = true;
                commands.trigger(SoloRequest::Play(id));
            }
        }
        SoloAction::Delete(id, name) => state.confirm = Some((id, name)),
        SoloAction::ConfirmDelete => {
            if let Some((id, _)) = state.confirm.take() {
                commands.trigger(SoloRequest::Delete(id));
            }
        }
        SoloAction::CancelDelete => state.confirm = None,
        SoloAction::Rename(id, name) => {
            state.rename = Some(Renaming {
                id,
                typed: name.clone(),
                name,
            });
        }
        SoloAction::ConfirmRename => commands.queue(|world: &mut World| {
            let mut fields = world.query::<&mut NewName>();
            for mut field in fields.iter_mut(world) {
                field.ended = true;
            }
        }),
        SoloAction::CancelRename => state.rename = None,
        SoloAction::Copy(id) => commands.trigger(SoloRequest::Copy(id)),
        SoloAction::ShowFolder(id) => commands.trigger(SoloRequest::ShowFolder(id)),
        SoloAction::PlayMissing(id, name, missing) => state.remove = Some((id, name, missing)),
        SoloAction::ConfirmRemoveMissing => {
            if !state.played
                && let Some((id, _, missing)) = state.remove.take()
            {
                state.played = true;
                commands.trigger(SoloRequest::PlayRemovingMissing {
                    id,
                    token: missing.token,
                });
            }
        }
        SoloAction::CancelRemoveMissing => state.remove = None,
        SoloAction::PlayDamaged(id, name, damaged) => state.repair = Some((id, name, damaged)),
        SoloAction::ConfirmRepair => {
            if !state.played
                && let Some((id, _, damaged)) = state.repair.take()
            {
                state.played = true;
                commands.trigger(SoloRequest::PlayRegeneratingSpawn {
                    id,
                    token: damaged.token,
                });
            }
        }
        SoloAction::CancelRepair => state.repair = None,
        SoloAction::PlayNewLand(id, name, land) => state.new_land = Some((id, name, land)),
        SoloAction::ConfirmNewLand => {
            if !state.played
                && let Some((id, _, land)) = state.new_land.take()
            {
                state.played = true;
                commands.trigger(SoloRequest::PlayWithNewLand {
                    id,
                    token: land.token,
                });
            }
        }
        SoloAction::CancelNewLand => state.new_land = None,
        SoloAction::Reverse => commands.queue(|world: &mut World| {
            let reversed = !world.resource::<InterfaceSettings>().world_order_reversed;
            let value = FieldValue::Bool(reversed);
            remember(world, "world_order_reversed", value, |now| {
                now.world_order_reversed = reversed;
            });
        }),
        SoloAction::NewWorld => next.set_if_different(MenuScreen::CreateWorld),
        SoloAction::Back => next.set_if_different(MenuScreen::Main),
    }
}

#[cfg(test)]
mod tests;
