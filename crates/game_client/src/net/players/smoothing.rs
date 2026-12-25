//! The other players drawn a little in the past, moving between the states received
//! ([`OtherPlayersSettings::delay_ms`], ADR 0003 amendment of 2026-12-25).
//!
//! The server sends a player's state once per tick at best, and the network loses, delays and
//! bunches what it sends. Each player keeps the states received with the server's tick of each
//! ([`OtherPlayer`]), and one clock ([`DrawnClock`]), in server ticks, says which moment is
//! drawn: `delay_ms` behind the newest tick heard. Nothing is ever drawn past the last state
//! received: when the link stalls, the players stop where they were last seen.
//!
//! Presentation only: `SimPos`, `SimVel`, `MoveState` and `BodyState` stay what the server sent. The
//! prediction of this client's edits reads them (a block is never placed in a body), and so do
//! the collision boxes of the debug view. The model, its heading, its clips and its light follow
//! [`OtherPlayer::drawn`].
//!
//! Why not lightyear 0.31.0's own interpolation (feature `interpolation`):
//! - it writes the value drawn into the component itself, so `SimPos` would no longer be what
//!   the server sent;
//! - its marker is one more replicated component, registered before others: the ids on the wire
//!   change, for the server as well;
//! - it draws a teleport as a very fast walk.
//!
//! The delay must cover the longest time between two updates of a player: one sent less often
//! stops between them.

use std::collections::VecDeque;

use bevy::prelude::*;
use game_sim::{BodyState, MoveState, SimPos, SimVel, TICK_HZ};
use game_voxel::SubBlockPos;
use lightyear::prelude::{ConfirmHistory, Predicted, ReplicationCheckpointMap};

use crate::coords::sub_block_to_vec3;
use crate::player::control::LocalPlayer;
use crate::units::to_blocks;

/// How fast the clock joins the moment it should draw, in ticks: slow enough to even out the
/// frames that find no new state and those that find two.
const SETTLE_TICKS: f64 = 10.0;
/// Farther behind than this, in ticks, the clock skips ahead: at twice the speed it would take
/// longer than the cut itself to catch up.
const MAX_BEHIND_TICKS: f64 = 6.0;
/// States kept per player: two seconds, far more than the longest delay needs. A bound against
/// a server that sends states faster than ticks go by.
const MAX_HEARD: usize = 64;
/// A player drawn at one place for longer than this, in ticks, is drawn standing: its last
/// velocity would keep it walking on the spot for as long as the link stalls.
const REST_TICKS: f64 = 3.0;

/// How the other players are drawn (INV-22): `Default` is the code default, the
/// `other_players` section of the client's `client.ron` (`crate::settings`) overrides it.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct OtherPlayersSettings {
    /// How far in the past they are drawn, in ms; 0 draws each state as it arrives.
    pub delay_ms: u64,
    /// The longest move, in blocks, drawn as a move when the player's speed does not explain
    /// it; a longer one is a teleport, shown at once.
    pub jump_blocks: f32,
}

impl Default for OtherPlayersSettings {
    fn default() -> Self {
        Self {
            // Three ticks: two updates in a row may be lost without a stop.
            delay_ms: 100,
            jump_blocks: 1.5,
        }
    }
}

impl OtherPlayersSettings {
    fn delay_ticks(&self) -> f64 {
        self.delay_ms as f64 / 1000.0 * f64::from(TICK_HZ)
    }
}

/// The moment the other players are drawn at, in server ticks.
#[derive(Resource, Debug, Default)]
pub(super) struct DrawnClock {
    now: Option<f64>,
    /// The newest server tick heard of.
    newest: Option<u32>,
}

impl DrawnClock {
    /// Advances by a frame of `elapsed` ticks, `heard` being the newest tick known now, and
    /// gives the moment to draw; `None` before anything was heard. It goes at half to twice the
    /// normal speed to stay `delay` ticks behind the newest, never back, and never past it.
    fn advance(&mut self, elapsed: f64, heard: Option<u32>, delay: f64) -> Option<f64> {
        self.newest = self.newest.max(heard);
        let newest = f64::from(self.newest?);
        let target = newest - delay;
        let now = match self.now {
            Some(now) if delay > 0.0 && target - (now + elapsed) <= MAX_BEHIND_TICKS => {
                let ahead = now + elapsed;
                let pull = (target - ahead) * (1.0 - (-elapsed / SETTLE_TICKS).exp());
                (ahead + pull.clamp(-elapsed / 2.0, elapsed)).min(newest)
            }
            _ => target,
        };
        self.now = Some(now);
        Some(now)
    }
}

/// A player's state at one tick, as the server sent it or in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub pos: SimPos,
    pub vel: SimVel,
    pub movement: MoveState,
    /// Which body it has and how it holds it; `None` before the server said.
    pub held: Option<BodyState>,
}

/// A state received, and the server tick it is of.
#[derive(Clone, Copy, Debug)]
struct Heard {
    tick: u32,
    body: Body,
}

/// Another player: the states received, oldest first, and the one drawn.
#[derive(Component, Debug, Default)]
pub struct OtherPlayer {
    heard: VecDeque<Heard>,
    drawn: Option<Body>,
    /// For how long it has been drawn at the same place, in ticks.
    still: f64,
}

impl OtherPlayer {
    /// What is drawn this frame; `None` before the first.
    pub fn drawn(&self) -> Option<Body> {
        self.drawn
    }

    /// Its state is `body` at `tick`. An older one than the last is ignored.
    fn hear(&mut self, tick: u32, body: Body) {
        match self.heard.back_mut() {
            Some(last) if tick < last.tick => {}
            Some(last) if tick == last.tick => last.body = body,
            _ => {
                if self.heard.len() == MAX_HEARD {
                    self.heard.pop_front();
                }
                self.heard.push_back(Heard { tick, body });
            }
        }
    }

    /// Draws it at `now`, a frame of `elapsed` ticks after the last; `None` before a state was
    /// received. Before its first state it is drawn there: it does not come from elsewhere.
    fn draw(&mut self, now: f64, elapsed: f64, delay: f64, jump_blocks: f32) -> Option<Body> {
        while self
            .heard
            .get(1)
            .is_some_and(|next| f64::from(next.tick) <= now)
        {
            self.heard.pop_front();
        }
        let from = *self.heard.front()?;
        let mut body = self
            .heard
            .get(1)
            .and_then(|to| between(&from, to, now, delay, jump_blocks))
            .unwrap_or(from.body);
        if self.drawn.is_some_and(|drawn| drawn.pos == body.pos) {
            self.still += elapsed;
        } else {
            self.still = 0.0;
        }
        if self.still > REST_TICKS {
            body.vel = SimVel::default();
        }
        self.drawn = Some(body);
        self.drawn
    }
}

/// The state at `now`, on the way from `from` to `to`; `None` while it is still at `from`.
///
/// The server sends nothing of a player that does not move, so two states may be seconds apart:
/// the way takes the last `delay` ticks before `to` at most. A distance the player's speed does
/// not explain is a teleport or a respawn: it stays at `from`, then is at `to`.
fn between(from: &Heard, to: &Heard, now: f64, delay: f64, jump_blocks: f32) -> Option<Body> {
    let end = f64::from(to.tick);
    let start = f64::from(from.tick).max(end - delay);
    if now <= start {
        return None;
    }
    let origin = SubBlockPos::default();
    let speed = distance(origin, from.body.vel.0).max(distance(origin, to.body.vel.0));
    let explained = speed * (end - start) + f64::from(jump_blocks);
    if distance(from.body.pos.0, to.body.pos.0) > explained {
        return None;
    }
    let t = (now - start) / (end - start);
    Some(Body {
        pos: SimPos(mix(from.body.pos.0, to.body.pos.0, t)),
        vel: SimVel(mix(from.body.vel.0, to.body.vel.0, t)),
        // Flags and counters have no in-between.
        movement: from.body.movement,
        held: from.body.held,
    })
}

/// In blocks.
fn distance(a: SubBlockPos, b: SubBlockPos) -> f64 {
    let along = |a: i32, b: i32| to_blocks(b) - to_blocks(a);
    let (x, y, z) = (along(a.x, b.x), along(a.y, b.y), along(a.z, b.z));
    (x * x + y * y + z * z).sqrt()
}

/// From `a` (`t` = 0) to `b` (1). An `f64` holds every `i32`, and their differences, exactly.
fn mix(a: SubBlockPos, b: SubBlockPos, t: f64) -> SubBlockPos {
    let mix = |a: i32, b: i32| {
        let (a, b) = (f64::from(a), f64::from(b));
        (a + (b - a) * t).round() as i32
    };
    SubBlockPos::new(mix(a.x, b.x), mix(a.y, b.y), mix(a.z, b.z))
}

/// Takes in the states received since the last frame, then draws every other player at the
/// clock's moment. The server's ticks come from the replication itself: the tick of a player's
/// last change ([`ConfirmHistory`]), and the last one received whole, which goes on when nobody
/// moves. Real time, since the virtual one is cut after a long frame.
pub(super) fn draw_other_players(
    time: Res<'_, Time<Real>>,
    settings: Res<'_, OtherPlayersSettings>,
    checkpoints: Res<'_, ReplicationCheckpointMap>,
    mut clock: ResMut<'_, DrawnClock>,
    mut players: Query<
        '_,
        '_,
        (
            &SimPos,
            &SimVel,
            &MoveState,
            Option<&BodyState>,
            &ConfirmHistory,
            &mut OtherPlayer,
            &mut Transform,
        ),
        (Without<LocalPlayer>, Without<Predicted>),
    >,
) {
    let mut newest = checkpoints.last_confirmed_tick().map(|tick| tick.0);
    for (&pos, &vel, &movement, held, confirmed, mut player, _) in &mut players {
        // Only the last ticks are kept: that of a player long still is gone, and already heard.
        if let Some(tick) = checkpoints.get(confirmed.last_tick()) {
            let held = held.copied();
            player.hear(
                tick.0,
                Body {
                    pos,
                    vel,
                    movement,
                    held,
                },
            );
            newest = newest.max(Some(tick.0));
        }
    }
    let elapsed = time.delta_secs_f64() * f64::from(TICK_HZ);
    let delay = settings.delay_ticks();
    let Some(now) = clock.advance(elapsed, newest, delay) else {
        return;
    };
    for (.., mut player, mut transform) in &mut players {
        let Some(body) = player.draw(now, elapsed, delay, settings.jump_blocks) else {
            continue;
        };
        let place = sub_block_to_vec3(body.pos.0);
        if transform.translation != place {
            transform.translation = place;
        }
    }
}

#[cfg(test)]
mod tests;
