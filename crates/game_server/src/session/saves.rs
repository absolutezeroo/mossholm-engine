//! Player saves (step S4c-7 of `reports/Player persistence S4c.md`; ADR 0006 amendment
//! "player persistence design", decision 7, INV-28 and INV-29): a player's state (feet, yaw of
//! its last input, flying mode) rides the tick's batch as a `PlayerSave` in its current
//! session, at three moments, and only when it differs from the last one handed to the writer
//! ([`LastSaved`]; integer snapshots compare exactly):
//! - on **leave** (`save_on_leave`, an observer of the player's despawn: lightyear despawns it
//!   when its link disconnects, and a `Remove` observer still reads its components);
//! - on an **interval** (`save_players_on_interval`, `PostUpdate` before the tick's commit):
//!   every `player_save_interval_ticks`, each player in its own phase
//!   (`(tick + PlayerId) % interval == 0`), so the saves of many players spread over the ticks.
//!   An update may run 0 or 2 simulation steps: a player is due when a tick of its phase lies
//!   between the tick of the previous pass and this one (`due`), never only when the tick
//!   read now is exactly in phase (a skipped tick would skip its save for a whole interval);
//! - at **shutdown** (`save_players_on_stop`, `FinalSave` before the commit): a guard for any
//!   player still present after the stopping frames despawned them.
//!
//! What it has of its gauges and its statuses (ADR 0086) is saved at the same moments, in the same transaction, when
//! it is not what the database was last given; its cooldowns too, for as long as some are left.
//!
//! A player still waiting for its placement is never saved (its saved row stays the truth). A
//! rejoin waits until every save of its player is confirmed (`advance_joins`), so it loads the
//! leave snapshot, never an older row. While the saves are halted nothing is recorded: the
//! player's later moves are lost with the run, never written out of order.

use std::ops::RangeInclusive;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::{GaugeSave, PlayerSave, PlayerSnapshot, StatusSave};
use game_sim::{GaugeNames, MoveState, PlayerInput, SimPos, Statuses, Tick};

use super::cooldowns::Cooldowns;
use super::join::{JoinLimits, SessionPlayer};
use super::placement::{Placing, Teleported};
use crate::gauges::{BodyRules, GaugeRules, Moment, PlayerGauges};
use crate::world::{ChunkSaves, WorldClock};

#[cfg(test)]
mod tests;

/// Default of `player_save_interval_ticks` in `server.ron`: 30 s. Rows are tiny; the interval
/// trades only the position lost in a crash, never consistency.
pub const DEFAULT_SAVE_INTERVAL_TICKS: u32 = 900;
/// Range of `player_save_interval_ticks` (1 s to 10 min).
pub const SAVE_INTERVAL_TICKS_RANGE: RangeInclusive<u32> = 30..=18_000;

/// On a player entity: the snapshot last handed to the writer (or the one it was loaded or
/// created with). A save equal to it is not recorded.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct LastSaved(pub PlayerSnapshot);

/// A player's state as its save carries it.
pub(crate) fn snapshot(pos: &SimPos, input: &PlayerInput, state: &MoveState) -> PlayerSnapshot {
    PlayerSnapshot {
        pos: pos.0,
        yaw: input.0.yaw,
        flying: state.flying(),
        noclip: state.noclipping(),
    }
}

/// Records `now` as `session`'s save if it differs from `last`. Returns whether it did.
fn save_if_changed(
    saves: &mut ChunkSaves,
    session: SessionPlayer,
    last: &mut LastSaved,
    now: PlayerSnapshot,
) -> bool {
    if last.0 == now {
        return false;
    }
    let save = PlayerSave {
        player: session.player,
        session: session.session,
        snapshot: now,
    };
    // Refused only while halted: nothing more can be saved this run.
    if !saves.record_player_save(save) {
        return false;
    }
    last.0 = now;
    true
}

/// What a save of players' gauges and statuses reads (ADR 0086); none in an app without content.
#[derive(SystemParam)]
pub(crate) struct GaugeSaves<'w> {
    rules: Option<Res<'w, GaugeRules>>,
    bodies: Option<Res<'w, BodyRules>>,
    names: Option<Res<'w, GaugeNames>>,
    clock: Option<Res<'w, WorldClock>>,
    tick: Option<Res<'w, Tick>>,
}

impl GaugeSaves<'_> {
    /// Records what is left of the `cooldowns` of the player of `session`.
    fn save_cooldowns(
        &self,
        saves: &mut ChunkSaves,
        session: SessionPlayer,
        cooldowns: Option<Mut<'_, Cooldowns>>,
    ) {
        if let Some((tick, mut cooldowns)) = self.tick.as_ref().zip(cooldowns) {
            Cooldowns::save(&mut cooldowns, saves, session, **tick);
        }
    }

    /// Records what the player of `session` has of its `gauges` and its `statuses`, each if the
    /// database was given something else.
    pub(crate) fn save(
        &self,
        saves: &mut ChunkSaves,
        SessionPlayer { player, session }: SessionPlayer,
        gauges: Option<Mut<'_, PlayerGauges>>,
        statuses: Option<&Statuses>,
    ) {
        let (Some(clock), Some(mut gauges)) = (&self.clock, gauges) else {
            return;
        };
        let rules = self.rules.as_deref().map(|rules| &**rules);
        if let Some((tick, held)) = self.tick.as_ref().zip(statuses)
            && let Some(statuses) = gauges.statuses_to_save(
                (rules, self.bodies.as_deref()),
                held,
                Moment::after(**tick, **clock),
            )
        {
            let save = StatusSave {
                player,
                session,
                statuses,
            };
            if !saves.record_statuses(save) {
                gauges.statuses_not_saved();
            }
        }
        if let Some((rules, names)) = self.rules.as_ref().zip(self.names.as_ref())
            && let Some(rows) = gauges.gauges_to_save(rules, names, clock.ticks())
        {
            let save = GaugeSave {
                player,
                session,
                gauges: rows,
            };
            if !saves.record_gauges(save) {
                gauges.not_saved();
            }
        }
    }
}

/// The player's leave save: its state when its client left (or the server stopped).
pub(crate) fn save_on_leave(
    trigger: On<'_, '_, Remove<SessionPlayer>>,
    mut players: Query<
        '_,
        '_,
        (
            &SessionPlayer,
            &SimPos,
            &PlayerInput,
            &MoveState,
            &mut LastSaved,
            Option<&mut PlayerGauges>,
            Option<&Statuses>,
            Option<&mut Cooldowns>,
        ),
        Or<(Without<Placing>, With<Teleported>)>,
    >,
    mut saves: ResMut<'_, ChunkSaves>,
    rules: GaugeSaves<'_>,
) {
    let Ok((session, pos, input, state, mut last, gauges, statuses, cooldowns)) =
        players.get_mut(trigger.entity)
    else {
        return;
    };
    if save_if_changed(&mut saves, *session, &mut last, snapshot(pos, input, state)) {
        debug!(player_id = session.player.get(), "player saved as it left");
    }
    rules.save(&mut saves, *session, gauges, statuses);
    rules.save_cooldowns(&mut saves, *session, cooldowns);
}

/// Whether a tick of the phase of player `id` (`(tick + id) % interval == 0`) lies in
/// `(previous, now]`: `(now + id) % interval` ticks have passed since the last tick of its
/// phase at or before `now`. Constant time, whatever the ticks skipped (wrapping tick
/// arithmetic: off by at most one interval once, when the counter wraps after years).
pub(crate) fn due(previous: Tick, now: Tick, id: u32, interval: u32) -> bool {
    let interval = interval.max(1);
    now.0.wrapping_add(id) % interval < now.0.wrapping_sub(previous.0)
}

/// Each player's interval save, in its own phase of `player_save_interval_ticks`.
pub(crate) fn save_players_on_interval(
    mut players: Query<
        '_,
        '_,
        (
            &SessionPlayer,
            &SimPos,
            &PlayerInput,
            &MoveState,
            &mut LastSaved,
            Option<&mut PlayerGauges>,
            Option<&Statuses>,
            Option<&mut Cooldowns>,
        ),
        Or<(Without<Placing>, With<Teleported>)>,
    >,
    tick: Res<'_, Tick>,
    limits: Res<'_, JoinLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
    rules: GaugeSaves<'_>,
    // The tick of the previous pass (the first pass looks at its own tick only).
    mut previous: Local<'_, Option<Tick>>,
) {
    let now = *tick;
    let since = previous.unwrap_or(Tick(now.0.wrapping_sub(1)));
    *previous = Some(now);
    for (session, pos, input, state, mut last, gauges, statuses, cooldowns) in &mut players {
        if !due(since, now, session.player.get(), limits.save_interval_ticks) {
            continue;
        }
        save_if_changed(&mut saves, *session, &mut last, snapshot(pos, input, state));
        rules.save(&mut saves, *session, gauges, statuses);
        rules.save_cooldowns(&mut saves, *session, cooldowns);
    }
}

/// The final save's guard: every player still present is saved (the stopping frames despawn
/// them, and their leave saves usually came first: then nothing changed and nothing is
/// recorded twice).
pub(crate) fn save_players_on_stop(
    mut players: Query<
        '_,
        '_,
        (
            &SessionPlayer,
            &SimPos,
            &PlayerInput,
            &MoveState,
            &mut LastSaved,
            Option<&mut PlayerGauges>,
            Option<&Statuses>,
            Option<&mut Cooldowns>,
        ),
        Or<(Without<Placing>, With<Teleported>)>,
    >,
    mut saves: ResMut<'_, ChunkSaves>,
    rules: GaugeSaves<'_>,
) {
    for (session, pos, input, state, mut last, gauges, statuses, cooldowns) in &mut players {
        save_if_changed(&mut saves, *session, &mut last, snapshot(pos, input, state));
        rules.save(&mut saves, *session, gauges, statuses);
        rules.save_cooldowns(&mut saves, *session, cooldowns);
    }
}
