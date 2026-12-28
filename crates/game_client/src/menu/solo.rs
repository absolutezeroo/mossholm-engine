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

use std::time::{Duration, SystemTime};

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use game_content::pack::OnDeath;

use super::MenuScreen;
use super::escape::EscapePresses;
use crate::looks::{self, Facts, Item, MenuScroll, Menus, Parts};
use crate::previews::{self, PreviewKey, PreviewStamp, RefusedPreviews};
use crate::texts::{Said, Texts};
use crate::ui::recall::{SafeAnswer, Step};
use crate::ui::theme::UiTheme;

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
    /// Why the last request failed.
    pub error: Option<String>,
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
    NewWorld,
    Back,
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
    played: bool,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<WorldList>()
        .init_resource::<SoloScreen>()
        .add_systems(OnEnter(MenuScreen::Solo), open_solo)
        .add_systems(OnExit(MenuScreen::Solo), previews::forget)
        .add_systems(
            Update,
            show_worlds
                .run_if(in_state(MenuScreen::Solo))
                .run_if(list_or_screen_changed)
                .in_set(crate::schedule::ClientSet::Ui),
        )
        .add_observer(on_activate);
}

fn open_solo(
    mut commands: Commands<'_, '_>,
    mut state: ResMut<'_, SoloScreen>,
    list: Res<'_, WorldList>,
    refused: Res<'_, RefusedPreviews>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    *state = SoloScreen::default();
    commands.trigger(SoloRequest::Refresh);
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    draw(&mut commands, None, (&list, &refused), &state, parts);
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
) -> bool {
    list.is_changed() || refused.is_changed() || screen.is_changed()
}

/// Builds what changes of the screen again when the list or what is asked changed.
fn show_worlds(
    mut columns: Query<'_, '_, (Entity, &mut ScrollPosition), With<MenuScroll>>,
    list: Res<'_, WorldList>,
    refused: Res<'_, RefusedPreviews>,
    state: Res<'_, SoloScreen>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((column, mut scroll)) = columns.single_mut() else {
        return;
    };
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
    draw(
        &mut commands,
        Some(column),
        (&list, &refused),
        &state,
        parts,
    );
}

/// Builds the screen from its look, or only what changes of it in `column`.
fn draw(
    commands: &mut Commands<'_, '_>,
    column: Option<Entity>,
    (list, refused): (&WorldList, &RefusedPreviews),
    state: &SoloScreen,
    parts: Parts<'_>,
) {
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
        "empty" => listed && list.worlds.is_empty(),
        other => asked.as_ref().is_some_and(|(name, _)| *name == other),
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, item: Option<&Item>| {
        let world = || {
            let id = &item?.id;
            list.worlds.iter().find(|world| world.id == *id)
        };
        let (does, enabled) = match action {
            "new-world" => (SoloAction::NewWorld, true),
            "back" => {
                button.insert(EscapePresses::Screen);
                (SoloAction::Back, true)
            }
            "confirm-delete" => (SoloAction::ConfirmDelete, idle),
            "cancel-delete" => (SoloAction::CancelDelete, true),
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
            _ => return false,
        };
        if action.starts_with("cancel-") {
            button.insert((EscapePresses::Question, SafeAnswer));
        }
        if !enabled {
            button.insert(InteractionDisabled);
        }
        button.insert(does);
        true
    };
    let value = |name: &str| list.error.clone().filter(|_| name == "error");
    let items = |name: &str| -> Vec<Item> {
        match name {
            "worlds" => list
                .worlds
                .iter()
                .map(|world| {
                    let preview = (world.preview_key()).filter(|key| !refused.contains(key));
                    Item {
                        id: world.id.clone(),
                        values: values(world, now, texts),
                        holds: conditions(world, preview.is_some()),
                        preview,
                        ..Item::default()
                    }
                })
                .collect(),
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
        widget: &|_, _, _| None,
        notice: None,
        status: None,
        focus: false,
        backdrop: parts.theme.backdrop,
    };
    match column {
        Some(column) => looks::refill(commands, column, "solo", parts, facts),
        None => {
            let despawn = (DespawnOnExit(MenuScreen::Solo), Step("solo"));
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
/// The match names every status, so that a new one does not compile until it is judged here.
fn conditions(world: &WorldEntry, has_preview: bool) -> Vec<&'static str> {
    let mut holds = match &world.status {
        WorldStatus::Ready | WorldStatus::RemovalInterrupted => {
            vec!["ready", "can-play", "can-delete"]
        }
        WorldStatus::MissingContent(_) | WorldStatus::DamagedSpawn(_) | WorldStatus::NewLand(_) => {
            vec!["asks", "can-play", "can-delete"]
        }
        WorldStatus::Unreadable(_) | WorldStatus::PartlyDeleted => vec!["blocked", "can-delete"],
        WorldStatus::Locked => vec!["blocked"],
    };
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
        SoloAction::NewWorld => next.set_if_different(MenuScreen::CreateWorld),
        SoloAction::Back => next.set_if_different(MenuScreen::Main),
    }
}

#[cfg(test)]
mod tests;
