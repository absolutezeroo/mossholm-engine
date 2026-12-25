//! The world list (`MenuScreen::Solo`, step M0-6): the worlds of the binary's worlds folder
//! ([`WorldList`], filled by the binary that offers Solo), each with Play and Delete (after a
//! confirmation), and Back. A world holding blocks no loaded pack defines (ADR 0037) is
//! listed as such, and its Play opens a panel that names them and says what removing them
//! does; only "Back up and remove" plays it (no "play anyway"). A world whose last start could
//! not read chunks around its spawn point is treated the same way ("Back up and repair"). Every
//! action is a [`SoloRequest`]: the client never touches world files (it may not depend on the
//! server crate that owns them, ADR 0018); the `game` binary answers off the main thread and
//! refills the list.

use std::time::{Duration, SystemTime};

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::MenuScreen;
use super::escape::EscapePresses;
use super::title::{screen_root, text};
use crate::ui::button::{button, compact_button};
use crate::ui::focus::UiRow;
use crate::ui::scroll::spawn_list;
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
    /// Whether it allows cheats (chosen when it was created, ADR 0031).
    pub allow_cheats: bool,
    /// Whether a cheat was ever used in it (step D5-5a2).
    pub cheats_used: bool,
}

/// Whether a listed world can be played or deleted now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldStatus {
    Ready,
    /// Open in another game or server: neither played nor deleted.
    Locked,
    /// This build cannot read it (the reason): deleted only.
    Unreadable(String),
    /// A deletion stopped half way: deleted only.
    PartlyDeleted,
    /// Blocks no loaded pack defines (ADR 0037): Play asks before they are removed.
    MissingContent(MissingSummary),
    /// A removal of missing content was interrupted: Play resumes it without asking again.
    RemovalInterrupted,
    /// Saved chunks around its spawn point its last start could not read: Play asks before they
    /// are generated again.
    DamagedSpawn(DamagedSummary),
}

/// A world's unreadable spawn chunks as the list and the panel show them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DamagedSummary {
    pub chunks: usize,
    /// The consent token the server asks for (`SoloRequest::PlayRegeneratingSpawn`).
    pub token: String,
}

impl DamagedSummary {
    /// `1 chunk`, `3 chunks`.
    fn chunks_text(&self) -> String {
        format!(
            "{} chunk{}",
            self.chunks,
            if self.chunks == 1 { "" } else { "s" }
        )
    }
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
    /// Create a world named `name` (the binary checks it), with `seed` or a random one, that
    /// allows cheats or not (for good, ADR 0031), of the game pack `game` (the binary's own
    /// without) and with `packs` added to it (ADR 0072), then read the folder again.
    Create {
        name: String,
        seed: Option<u64>,
        allow_cheats: bool,
        game: Option<String>,
        packs: Vec<String>,
    },
}

/// A row's mention of a world that allows cheats.
pub const CHEATS_ALLOWED: &str = "Cheats allowed";
/// A row's mention of a world where a cheat was used.
pub const CHEATS_USED: &str = "Cheats used";

/// What a row says of a world's cheats: used, else allowed, else nothing.
fn cheats_text(world: &WorldEntry) -> Option<String> {
    if world.cheats_used {
        Some(CHEATS_USED.to_owned())
    } else {
        world.allow_cheats.then(|| CHEATS_ALLOWED.to_owned())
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
    played: bool,
}

/// The container of the rows, rebuilt when the list or the screen changes.
#[derive(Component)]
struct WorldRows;

pub fn plugin(app: &mut App) {
    app.init_resource::<WorldList>()
        .init_resource::<SoloScreen>()
        .add_systems(OnEnter(MenuScreen::Solo), open_solo)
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
    theme: Res<'_, UiTheme>,
) {
    *state = SoloScreen::default();
    commands.trigger(SoloRequest::Refresh);
    let theme = theme.clone();
    commands
        .spawn(screen_root(&theme, MenuScreen::Solo))
        .with_children(|screen| {
            screen.spawn(text("Solo", theme.title_font_size * 0.6, theme.text));
            let rows = Node {
                row_gap: px(theme.gap * 0.5),
                min_width: px(theme.button_width * 2.2),
                ..default()
            };
            spawn_list(screen, WorldRows, rows, &theme);
            screen.spawn((
                button("new-world", "New world", &theme),
                SoloAction::NewWorld,
            ));
            screen.spawn((
                button("back", "Back", &theme),
                SoloAction::Back,
                EscapePresses::Screen,
            ));
        });
}

/// "5 min ago", from the file times: relative, so no time zone is needed.
pub fn last_played_text(last_played: Option<SystemTime>, now: SystemTime) -> String {
    let Some(at) = last_played else {
        return String::new();
    };
    let ago = now.duration_since(at).unwrap_or(Duration::ZERO).as_secs();
    match ago {
        0..60 => "played just now".to_owned(),
        60..3_600 => format!("played {} min ago", ago / 60),
        3_600..86_400 => format!("played {} h ago", ago / 3_600),
        86_400..2_592_000 => format!("played {} days ago", ago / 86_400),
        _ => format!("played {} months ago", ago / 2_592_000),
    }
}

fn status_text(status: &WorldStatus) -> Option<String> {
    match status {
        WorldStatus::Ready => None,
        WorldStatus::Locked => Some("open in another game".to_owned()),
        WorldStatus::Unreadable(reason) => Some(format!("cannot be read: {reason}")),
        WorldStatus::PartlyDeleted => Some("partly deleted: delete it again".to_owned()),
        WorldStatus::MissingContent(missing) => Some(format!(
            "missing content: {} blocks from {}",
            missing.blocks.len(),
            missing.packs_text()
        )),
        WorldStatus::RemovalInterrupted => {
            Some("removal of missing content interrupted: resumes on Play".to_owned())
        }
        WorldStatus::DamagedSpawn(damaged) => Some(format!(
            "damaged: {} around the spawn point cannot be read",
            damaged.chunks_text()
        )),
    }
}

fn list_or_screen_changed(list: Res<'_, WorldList>, screen: Res<'_, SoloScreen>) -> bool {
    list.is_changed() || screen.is_changed()
}

/// Rebuilds the rows (and the confirmation, the loading and error lines) from the list.
fn show_worlds(
    mut rows: Query<'_, '_, (Entity, &mut ScrollPosition), With<WorldRows>>,
    list: Res<'_, WorldList>,
    state: Res<'_, SoloScreen>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((rows, mut scroll)) = rows.single_mut() else {
        return;
    };
    // An error is told above the worlds: never out of sight.
    if list.is_changed() && list.error.is_some() {
        scroll.0 = Vec2::ZERO;
    }
    let theme = theme.clone();
    let now = SystemTime::now();
    let idle = !list.busy && !state.played;
    commands.entity(rows).despawn_children();
    commands.entity(rows).with_children(|rows| {
        if let Some(error) = &list.error {
            rows.spawn(text(
                error.clone(),
                theme.notice_font_size,
                theme.notice_text,
            ));
        }
        if let Some((_, name)) = &state.confirm {
            rows.spawn(text(
                format!("Delete \"{name}\"? This cannot be undone."),
                theme.notice_font_size,
                theme.notice_text,
            ));
            rows.spawn(row(&theme)).with_children(|row| {
                spawn_enabled(
                    row,
                    (
                        compact_button("confirm-delete", "Delete", &theme),
                        SoloAction::ConfirmDelete,
                    ),
                    idle,
                );
                row.spawn((
                    compact_button("cancel-delete", "Cancel", &theme),
                    SoloAction::CancelDelete,
                    EscapePresses::Question,
                ));
            });
            return;
        }
        if let Some((_, name, missing)) = &state.remove {
            let confirm = (
                compact_button("confirm-remove-missing", "Back up and remove", &theme),
                SoloAction::ConfirmRemoveMissing,
            );
            let cancel = (
                compact_button("cancel-remove-missing", "Cancel", &theme),
                SoloAction::CancelRemoveMissing,
                EscapePresses::Question,
            );
            let lines = missing_panel_text(name, missing);
            spawn_panel(rows, lines, confirm, cancel, idle, &theme);
            return;
        }
        if let Some((_, name, damaged)) = &state.repair {
            let confirm = (
                compact_button("confirm-repair", "Back up and repair", &theme),
                SoloAction::ConfirmRepair,
            );
            let cancel = (
                compact_button("cancel-repair", "Cancel", &theme),
                SoloAction::CancelRepair,
                EscapePresses::Question,
            );
            let lines = damaged_panel_text(name, damaged);
            spawn_panel(rows, lines, confirm, cancel, idle, &theme);
            return;
        }
        if !list.loaded {
            // A first reading that failed shows its error (above), not a load that never ends.
            if list.error.is_none() {
                rows.spawn(text(
                    "Loading worlds...",
                    theme.notice_font_size,
                    theme.text,
                ));
            }
            return;
        }
        if list.worlds.is_empty() {
            rows.spawn(text("No world yet.", theme.notice_font_size, theme.text));
        }
        for world in &list.worlds {
            let details = [
                Some(last_played_text(world.last_played, now)),
                Some(world.packs.join(", ")),
                cheats_text(world),
                status_text(&world.status),
            ]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" - ");
            rows.spawn(row(&theme)).with_children(|row| {
                row.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    ..default()
                })
                .with_children(|label| {
                    label.spawn(text(world.name.clone(), theme.button_font_size, theme.text));
                    label.spawn(text(details, theme.notice_font_size * 0.8, theme.text));
                });
                let (playable, play) = match &world.status {
                    WorldStatus::Ready | WorldStatus::RemovalInterrupted => {
                        (idle, SoloAction::Play(world.id.clone()))
                    }
                    WorldStatus::MissingContent(missing) => (
                        idle,
                        SoloAction::PlayMissing(
                            world.id.clone(),
                            world.name.clone(),
                            missing.clone(),
                        ),
                    ),
                    WorldStatus::DamagedSpawn(damaged) => (
                        idle,
                        SoloAction::PlayDamaged(
                            world.id.clone(),
                            world.name.clone(),
                            damaged.clone(),
                        ),
                    ),
                    _ => (false, SoloAction::Play(world.id.clone())),
                };
                let deletable = idle && world.status != WorldStatus::Locked;
                spawn_enabled(
                    row,
                    (
                        compact_button(format!("play:{}", world.id), "Play", &theme),
                        play,
                    ),
                    playable,
                );
                spawn_enabled(
                    row,
                    (
                        compact_button(format!("delete:{}", world.id), "Delete", &theme),
                        SoloAction::Delete(world.id.clone(), world.name.clone()),
                    ),
                    deletable,
                );
            });
        }
    });
}

/// The panel's lines: what is missing, what removing it does, how to keep it.
pub fn missing_panel_text(name: &str, missing: &MissingSummary) -> Vec<String> {
    let shown: Vec<&str> = missing
        .blocks
        .iter()
        .take(NAMED_BLOCKS)
        .map(String::as_str)
        .collect();
    let more = missing.blocks.len().saturating_sub(NAMED_BLOCKS);
    let mut blocks = shown.join(", ");
    if more > 0 {
        blocks.push_str(&format!(" and {more} more"));
    }
    vec![
        format!(
            "\"{name}\" holds blocks from packs that are not loaded: {}.",
            missing.packs_text()
        ),
        blocks,
        "Removing them turns them into air, and what stood on them falls. A backup of the \
         world is saved first, in its backups folder."
            .to_owned(),
        "To keep them, cancel and put these packs back in the content folder. If they are there, \
         add their names to the packs line of the world.ron in the world's folder."
            .to_owned(),
    ]
}

/// The panel's lines for a world whose spawn chunks cannot be read: what a repair does, and
/// what else can be done.
fn damaged_panel_text(name: &str, damaged: &DamagedSummary) -> Vec<String> {
    vec![
        format!(
            "\"{name}\" cannot open: {} around its spawn point cannot be read.",
            damaged.chunks_text()
        ),
        "Repairing makes that part of the world new again: what was built there is lost, the \
         rest is kept. A backup of the world is saved first, in its backups folder."
            .to_owned(),
        "Nothing is lost if another way works. If you changed a pack since you last played this \
         world, cancel and put its earlier version back. If you have a backup from before, \
         cancel and put its world.sqlite in the world's folder, after moving the old one and any \
         world.sqlite-wal and world.sqlite-shm beside it elsewhere."
            .to_owned(),
    ]
}

/// A decision taken before a world is played: what it means, then its two buttons (`confirm`
/// waits while the list is busy).
fn spawn_panel(
    rows: &mut ChildSpawnerCommands<'_>,
    lines: Vec<String>,
    confirm: impl Bundle,
    cancel: impl Bundle,
    idle: bool,
    theme: &UiTheme,
) {
    for line in lines {
        rows.spawn(text(line, theme.notice_font_size, theme.notice_text));
    }
    rows.spawn(row(theme)).with_children(|row| {
        spawn_enabled(row, confirm, idle);
        row.spawn(cancel);
    });
}

/// A line of the list: the keyboard on one of its buttons shows it whole.
fn row(theme: &UiTheme) -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(theme.gap),
            ..default()
        },
        UiRow,
    )
}

/// Spawns `bundle` under `parent`, disabled unless `enabled`.
fn spawn_enabled(parent: &mut ChildSpawnerCommands<'_>, bundle: impl Bundle, enabled: bool) {
    let mut button = parent.spawn(bundle);
    if !enabled {
        button.insert(InteractionDisabled);
    }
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
        SoloAction::NewWorld => next.set_if_different(MenuScreen::CreateWorld),
        SoloAction::Back => next.set_if_different(MenuScreen::Main),
    }
}

#[cfg(test)]
mod tests;
