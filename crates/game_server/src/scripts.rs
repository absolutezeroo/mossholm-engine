//! The mods' scripts of a server (ADR 0050, `docs/specs/scripting.md`): loaded at start-up from
//! the packs, told what happens between the players' edits and what follows from them, their
//! commands judged and made ([`run`]).
//!
//! Nothing here exists when no pack has a script.

mod log;
mod run;
#[cfg(test)]
mod tests;
mod world;

pub use game_content::scripts::PackScript;

use std::ops::RangeInclusive;
use std::sync::Mutex;

use bevy::log::{error, info, warn};
use bevy::prelude::*;
use game_script::{Event, Guest, Limits, PlayersJoinedEvent, PlayersLeftEvent, ScriptHost};

use crate::edit::{Deed, FrameEdits, apply_edit_requests, settle_edits};
use crate::schedule::ServerSet;
use crate::session::SessionPlayer;
use world::Looked;

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<ScriptSettings>();
}

impl Default for ScriptSettings {
    fn default() -> Self {
        Self {
            limits: Limits::DEFAULT,
            commands_per_tick: DEFAULT_COMMANDS_PER_TICK as usize,
            log_lines_per_tick: DEFAULT_LOG_LINES_PER_TICK as usize,
            warn_interval_ticks: DEFAULT_WARN_INTERVAL_TICKS,
        }
    }
}

/// Defaults and ranges of the `script_*` settings of `server.ron`.
pub(crate) const MEMORY_MIB_RANGE: RangeInclusive<u32> = 1..=256;
pub(crate) const LOAD_STEPS_RANGE: RangeInclusive<u64> = 1_000_000..=10_000_000_000;
pub(crate) const STEPS_RANGE: RangeInclusive<u64> = 10_000..=1_000_000_000;
pub(crate) const CALL_MS_RANGE: RangeInclusive<u64> = 50..=10_000;
pub(crate) const READS_RANGE: RangeInclusive<u32> = 0..=100_000;
pub(crate) const ANSWER_KIB_RANGE: RangeInclusive<u32> = 1..=1024;
pub(crate) const WAITING_RANGE: RangeInclusive<u32> = 1..=65_536;
pub(crate) const DEFAULT_COMMANDS_PER_TICK: u32 = 1024;
pub(crate) const COMMANDS_PER_TICK_RANGE: RangeInclusive<u32> = 1..=100_000;
pub(crate) const DEFAULT_WARN_INTERVAL_TICKS: u32 = 300;
pub(crate) const WARN_INTERVAL_TICKS_RANGE: RangeInclusive<u32> = 1..=108_000;
pub(crate) const DEFAULT_LOG_LINES_PER_TICK: u32 = 64;
pub(crate) const LOG_LINES_PER_TICK_RANGE: RangeInclusive<u32> = 0..=10_000;

/// What scripts may use and ask (`ServerConfig::script_settings`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScriptSettings {
    pub limits: Limits,
    /// Commands made in one tick, past which they are refused.
    pub commands_per_tick: usize,
    /// Lines the scripts put in the server's log in one tick, past which they are counted.
    pub log_lines_per_tick: usize,
    /// Ticks between two warnings about what the scripts could not do.
    pub warn_interval_ticks: u32,
}

/// The loaded scripts. A `Store` of wasmtime may be sent to another thread but not shared, as a
/// resource must be: the `Mutex` is only ever reached through `get_mut`, so never locked.
#[derive(Resource)]
struct Scripts(Mutex<ScriptHost<Looked>>);

/// What happened since the scripts last ran and is not in the frame's deeds any more.
#[derive(Resource, Default)]
struct Heard(Vec<Happened>);

/// Something scripts may hear, in the order it happened.
#[derive(Clone, Debug)]
enum Happened {
    Did(Deed),
    Came(Event),
}

impl Heard {
    /// Takes what players did so far: what is queued next came after it.
    fn take_deeds(&mut self, frame: &mut FrameEdits) {
        self.0
            .extend(frame.take_deeds().into_iter().map(Happened::Did));
    }
}

/// Loads `scripts` and has them run. One that does not load is left out, with why in the log: a
/// mod's fault never keeps the server from starting. Call it after
/// [`add_server_plugins`](crate::add_server_plugins).
pub fn insert_scripts(app: &mut App, scripts: &[PackScript]) {
    if scripts.is_empty() {
        return;
    }
    let settings = *app.world().resource::<ScriptSettings>();
    // Compiled here, before the first tick: it takes a second or two (INV-09).
    let host = Guest::compile().and_then(|guest| ScriptHost::new(&guest, settings.limits, &[]));
    let mut host = match host {
        Ok(host) => host,
        Err(error) => {
            error!(%error, "the script runtime does not start: no script runs");
            return;
        }
    };
    for script in scripts {
        match host.load(&script.name, &script.source) {
            Ok(lines) => {
                for line in lines.iter().take(settings.log_lines_per_tick) {
                    info!(script = %script.name, "{line}");
                }
                info!(script = %script.name, "script loaded");
            }
            Err(error) => warn!(%error, "script left out"),
        }
    }
    app.insert_resource(Scripts(Mutex::new(host)))
        .init_resource::<Heard>()
        .add_observer(came)
        .add_observer(went)
        .add_systems(
            Update,
            run::run_scripts
                .after(apply_edit_requests)
                // The items the frame's placements spent leave the inventories first.
                .after(crate::inventory::take_placed)
                .before(settle_edits)
                .in_set(ServerSet::Intents)
                // A world being saved stops changing.
                .run_if(crate::shutdown::running),
        );
}

fn came(
    trigger: On<'_, '_, Add<SessionPlayer>>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<ResMut<'_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    if let Ok(session) = players.get(trigger.entity) {
        let player = session.player.get();
        let joined = Event::PlayersJoined(PlayersJoinedEvent { player });
        if let Some(mut frame) = frame {
            heard.take_deeds(&mut frame);
        }
        heard.0.push(Happened::Came(joined));
    }
}

fn went(
    trigger: On<'_, '_, Remove<SessionPlayer>>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<ResMut<'_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    if let Ok(session) = players.get(trigger.entity) {
        let player = session.player.get();
        let left = Event::PlayersLeft(PlayersLeftEvent { player });
        if let Some(mut frame) = frame {
            heard.take_deeds(&mut frame);
        }
        heard.0.push(Happened::Came(left));
    }
}
