//! The client's session lifecycle (ADR 0028): leaving a session, on request or when
//! the connection is lost, and the reset that makes the next session start from exactly the
//! state of a fresh app.
//!
//! Leaving: [`LeaveSession`] triggers lightyear's `Disconnect` on the client entity while it is
//! still linked and moves to [`AppState::Leaving`]; a lost connection moves there too
//! (`net::connection`). Leaving `Session` runs the [`SessionReset`] set: each plugin resets what
//! it owns there ([`reset_on_leave`] for a resource with a `Default`), session entities carry
//! `DespawnOnExit(AppState::Session)`. lightyear resets its own state on `Disconnected`
//! (replicated entities, message receivers, timelines). The client entity is despawned two
//! frames into `Leaving`, never in the frame of the `Disconnect`: its disconnect packets leave
//! in that frame's `PostUpdate`, and a rejoin before the server hears them is refused
//! (`ClientIdInUse`). A later session spawns a new client entity (a connect token expires, an
//! in-memory link cannot be reused).

pub mod land;

use std::collections::BTreeMap;

use bevy::ecs::component::Mutable;
use bevy::prelude::*;
use game_content::gauges::GaugeBounds;
use game_content::screens::{ScreenDefs, ValueKind};
use game_protocol::{DeathLine, GaugesNow, ScreenValue};
use game_sim::{Blocks, Flow, Items, Recipes, Skies, Tick, VoxelWorld};
use lightyear::prelude::client::{Client, Connected, Connecting, Disconnect};

use crate::app_state::AppState;
use crate::texts::{Said, Texts};

/// Why the last session ended or could not start, shown by the title screen:
/// a session's error never exits the game, it brings the player back to the title. On the first
/// title, what the start-up has to tell ([`tell_at_start`]).
#[derive(Resource, Clone, PartialEq, Eq, Debug)]
pub struct MenuNotice(pub String);

/// Shows `reason` on the title unless the session already has a reason: the first wins
/// (the cause, not the disconnection it led to). Applied with the commands.
pub fn notify(commands: &mut Commands<'_, '_>, reason: impl Into<Said>) {
    let reason = reason.into();
    commands.queue(move |world: &mut World| {
        if !world.contains_resource::<MenuNotice>() {
            let words = reason.word(&Texts::of(world));
            world.insert_resource(MenuNotice(words));
        }
    });
}

/// Shows `said`, one after the other, on the title the game opens on, under what the start-up
/// already has to tell.
pub(crate) fn tell_at_start(app: &mut App, said: &[Said]) {
    let texts = Texts::of(app.world());
    let words: Vec<String> = said.iter().map(|said| said.word(&texts)).collect();
    let told = app.world_mut().remove_resource::<MenuNotice>();
    let text = told
        .into_iter()
        .map(|notice| notice.0)
        .chain([words.join(" ")])
        .collect::<Vec<_>>()
        .join("\n\n");
    app.insert_resource(MenuNotice(text));
}

/// The player asked to leave ([`LeaveSession`]): the disconnection that follows is no loss and
/// leaves no notice. Removed when the session ends.
#[derive(Resource, Debug)]
pub struct LeaveRequested;

/// Leave the current session: disconnect, reset, back to the title.
#[derive(Event, Clone, Copy, Debug, Default)]
pub struct LeaveSession;

/// Work a session leaves behind that must end before the title: the client stays in
/// `AppState::Leaving` (the "Saving world" screen) while any entity carries it,
/// and whoever owns that work polls it and despawns the entity once done, never waiting on
/// the main thread (the integrated server saving and closing its world).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct LeavingWork;

/// This session plays a world in this process: the `game` binary's integrated server, which
/// inserts it when it starts one (`integrated::start`). Leaving then saves the world, so the
/// pause menu offers "Save and quit to title" rather than "Disconnect". Removed
/// when the session ends ([`SessionReset`]).
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct LocalWorld;

/// The server can no longer save this session's world (`WorldToClient::SavesStopped`): what the
/// player does is lost, and the game says so (`menu::notices`). Removed when the session ends
/// ([`SessionReset`]).
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct SavesStopped;

/// The lines of mods shown at once: more push the oldest out.
const MAX_MOD_NOTICES: usize = 4;

/// What the mods' scripts told this player (`WorldToClient::Notice`), or the server by itself of a realm that did not take
/// it (`WorldToClient::StaysInRealm`): each line and until when
/// it is shown, the oldest first.
#[derive(Resource, Default)]
pub struct ModNotices(Vec<(std::time::Duration, String)>);

impl ModNotices {
    /// Shows `text` for `seconds` from `now`, 1 at least: nothing of it breaks the line.
    pub(crate) fn add(&mut self, text: &str, seconds: u8, now: std::time::Duration) {
        let line: String = text.chars().filter(|c| !c.is_control()).collect();
        let until = now + std::time::Duration::from_secs(u64::from(seconds.max(1)));
        self.0.retain(|(until, _)| *until > now);
        self.0.push((until, line));
        let over = self.0.len().saturating_sub(MAX_MOD_NOTICES);
        self.0.drain(..over);
    }

    /// The lines still to be shown at `now`.
    pub(crate) fn shown(&self, now: std::time::Duration) -> impl Iterator<Item = &str> {
        (self.0.iter())
            .filter(move |(until, _)| *until > now)
            .map(|(_, line)| line.as_str())
    }
}

/// What the server says of this player's death (`WorldToClient::Died`), until the player is back.
#[derive(Resource, Default, Debug)]
pub struct Died {
    /// The key of what it died of.
    pub words: Option<String>,
    /// What led to it, the last first.
    pub lines: Vec<DeathLine>,
}

/// What the server last told of the player's gauges.
#[derive(Resource, Default, Clone, PartialEq, Eq, Debug)]
pub struct ToldGauges(pub Option<GaugesNow>);

impl ToldGauges {
    /// The value at `tick` of the gauge `number`, in thousandths, and between which it is: `bounds` are the
    /// registry's, whose highest a status may move. `None` when it was not told.
    pub(crate) fn value(
        &self,
        number: usize,
        tick: Tick,
        bounds: GaugeBounds,
    ) -> Option<(i32, GaugeBounds)> {
        let told = self.0.as_ref()?;
        let gauge =
            (told.gauges.as_slice().iter()).find(|gauge| usize::from(gauge.gauge) == number)?;
        // The numbers of ticks go round. A message ahead of this client's tick counts as now.
        let passed = tick.0.wrapping_sub(told.tick);
        let passed = if passed > u32::MAX / 2 { 0 } else { passed };
        let flow = Flow::moving(gauge.value, gauge.rate, 0);
        // Never under the lowest, whatever the server says.
        let max = gauge.max.max(bounds.min);
        let bounds = GaugeBounds { max, ..bounds };
        Some((flow.value(u64::from(passed), bounds), bounds))
    }
}

/// What the server's scripts say over the game: the values of each screen shown there, by their numbers.
#[derive(Resource, Default, Clone, PartialEq, Eq, Debug)]
pub struct ToldDisplays(BTreeMap<u16, BTreeMap<u8, ScreenValue>>);

impl ToldDisplays {
    /// Shows the screen of that number, with none of its values given yet, or no more. One that is not of `screens`, or
    /// that would be asked something, is nothing.
    pub(crate) fn show(&mut self, screens: &ScreenDefs, screen: u16, shown: bool) {
        self.0.remove(&screen);
        let is_display =
            (screens.get(screen)).is_some_and(|(_, definition)| definition.is_display());
        if shown && is_display {
            self.0.insert(screen, BTreeMap::new());
        }
    }

    /// Gives a value of a screen that is shown, when it is what the screen's file says it holds.
    pub(crate) fn set(
        &mut self,
        screens: &ScreenDefs,
        (screen, value): (u16, u8),
        now: ScreenValue,
    ) {
        let values = screens
            .get(screen)
            .map(|(_, definition)| &definition.values);
        let kind = values.and_then(|values| Some(values.get(usize::from(value))?.kind));
        let fits = match (kind, &now) {
            (Some(ValueKind::Number { min, max }), ScreenValue::Number(now)) => {
                (min..=max).contains(now)
            }
            (Some(ValueKind::Flag), ScreenValue::Flag(_)) => true,
            (Some(ValueKind::Text { max_length }), ScreenValue::Text(text)) => {
                text.as_str().chars().count() <= usize::from(max_length)
            }
            _ => false,
        };
        if fits && let Some(shown) = self.0.get_mut(&screen) {
            shown.insert(value, now);
        }
    }

    pub(crate) fn is_shown(&self, screen: u16) -> bool {
        self.0.contains_key(&screen)
    }

    /// What a value holds, once it was given.
    pub(crate) fn value(&self, screen: u16, value: u8) -> Option<&ScreenValue> {
        self.0.get(&screen)?.get(&value)
    }
}

/// The systems that reset the client's session state, run when leaving `AppState::Session`.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SessionReset;

/// Updates spent in `Leaving` before the client entity is despawned: one full frame after the
/// state changed, so the frame that triggered `Disconnect` sent its packets.
const LEAVING_FRAMES: u32 = 2;

pub fn plugin(app: &mut App) {
    land::plugin(app);
    app.add_observer(leave_on_request)
        .add_systems(
            Update,
            finish_leaving
                .run_if(in_state(AppState::Leaving))
                .in_set(crate::schedule::ClientSet::Session),
        )
        // The notice is the last session's: a new session starts without one.
        .add_systems(OnEnter(AppState::Session), forget_notice)
        .add_systems(
            OnExit(AppState::Session),
            (
                forget_leave_request,
                forget_local_world,
                forget_saves_stopped,
            )
                .in_set(SessionReset),
        );
    // The registry is the session's (installed by the handshake) and the world its server's.
    land::reset_with_land::<VoxelWorld>(app);
    app.add_systems(land::EnterLand, ends_where_it_is_told);
    app.add_systems(
        OnExit(AppState::Session),
        remove_registry.in_set(SessionReset),
    );
}

/// The land shown ends where the server said.
fn ends_where_it_is_told(shown: Res<'_, land::ShownRealm>, world: Option<ResMut<'_, VoxelWorld>>) {
    if let Some(mut world) = world {
        world.set_edge(shown.edge());
    }
}

/// Resets the resource `R` to its default when a session ends, if the app has it (a headless
/// app lacks the windowed plugins' resources). What is of the land shown and not of the session goes with
/// [`land::reset_with_land`].
pub fn reset_on_leave<R: Resource<Mutability = Mutable> + Default>(app: &mut App) {
    app.add_systems(OnExit(AppState::Session), reset::<R>.in_set(SessionReset));
}

fn reset<R: Resource<Mutability = Mutable> + Default>(resource: Option<ResMut<'_, R>>) {
    if let Some(mut resource) = resource {
        *resource = R::default();
    }
}

fn forget_leave_request(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<LeaveRequested>();
}

fn forget_local_world(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<LocalWorld>();
}

fn forget_saves_stopped(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<SavesStopped>();
}

fn forget_notice(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<MenuNotice>();
}

fn remove_registry(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<Blocks>();
    commands.remove_resource::<Items>();
    commands.remove_resource::<Skies>();
    commands.remove_resource::<Recipes>();
}

/// Disconnects every client entity still linked and leaves the session.
fn leave_on_request(
    _: On<'_, '_, LeaveSession>,
    clients: Query<'_, '_, Entity, (With<Client>, Or<(With<Connected>, With<Connecting>)>)>,
    state: Option<Res<'_, State<AppState>>>,
    mut next: ResMut<'_, NextState<AppState>>,
    mut commands: Commands<'_, '_>,
) {
    if state.is_none_or(|state| *state.get() != AppState::Session) {
        return;
    }
    // Before the disconnections: `log_disconnected` reads it when they land.
    commands.insert_resource(LeaveRequested);
    for client in &clients {
        commands.trigger(Disconnect { entity: client });
    }
    info!("leaving the session");
    next.set_if_different(AppState::Leaving);
}

/// Two frames into `Leaving`: despawns the old client entities (their disconnect packets went
/// out), then goes back to the title once no [`LeavingWork`] remains.
pub(crate) fn finish_leaving(
    clients: Query<'_, '_, Entity, With<Client>>,
    work: Query<'_, '_, (), With<LeavingWork>>,
    mut frames: Local<'_, u32>,
    mut next: ResMut<'_, NextState<AppState>>,
    mut commands: Commands<'_, '_>,
) {
    *frames = frames.saturating_add(1);
    if *frames < LEAVING_FRAMES {
        return;
    }
    if *frames == LEAVING_FRAMES {
        for client in &clients {
            commands.entity(client).despawn();
        }
    }
    if !work.is_empty() {
        return;
    }
    *frames = 0;
    next.set_if_different(AppState::Title);
}
