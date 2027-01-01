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
//! Where a player looks, what it holds, what it does, the emote it plays and the harm that strikes it
//! ([`PlayerGaze`], [`PlayerHand`], [`PlayerAction`], [`PlayerEmote`], [`PlayerHurt`], ADR 0074) are drawn at the same moment: each change is kept with its tick ([`Changes`]), the look turning from one to
//! the next.
//!
//! The delay must cover the longest time between two updates of a player: one sent less often
//! stops between them.

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;
use game_content::items::Holding;
use game_net::{Act, EmotePlayed, PlayerAction, PlayerEmote, PlayerGaze, PlayerHand, PlayerHurt};
use game_sim::{
    Bodies, BodyState, Items, MoveState, SimPos, SimVel, Statuses, TICK_HZ, Tick, blow_ticks,
    hands_of, next_blow, pace_tick,
};
use game_voxel::{Aabb, ItemTypeId, SubBlockPos};
use lightyear::prelude::{ConfirmHistory, Predicted, ReplicationCheckpointMap};

use crate::coords::sub_block_to_vec3;
use crate::local_player::LocalPlayer;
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
pub(crate) struct DrawnClock {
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

    /// How many ticks before `now`, this client's own, the other players are drawn as they then were, and the
    /// creatures: these go on by themselves from the newest word of the server, so they are as late as it is. What
    /// a blow is judged by (ADR 0101), the server bounding it.
    pub(crate) fn behind(&self, now: Tick) -> (u8, u8) {
        let ago = |tick: f64| (f64::from(now.0) - tick).round().clamp(0.0, 255.0) as u8;
        (
            self.now.map_or(0, ago),
            self.newest.map_or(0, |newest| ago(newest.into())),
        )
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

/// The values something took, oldest first, each with the server tick it is of.
#[derive(Debug)]
struct Changes<T>(VecDeque<(u32, T)>);

impl<T> Default for Changes<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T: Clone + PartialEq> Changes<T> {
    /// It is `value` at `tick`. The same as the last one, or older, is no change.
    fn hear(&mut self, tick: u32, value: T) {
        match self.0.back_mut() {
            Some((last, held)) if tick < *last || *held == value => {}
            Some((last, held)) if tick == *last => *held = value,
            _ => {
                if self.0.len() == MAX_HEARD {
                    self.0.pop_front();
                }
                self.0.push_back((tick, value));
            }
        }
    }

    /// [`Self::hear`], for what costs something to copy.
    fn hear_of(&mut self, tick: u32, value: &T) {
        if self.0.back().is_none_or(|(_, held)| held != value) {
            self.hear(tick, value.clone());
        }
    }

    /// The value at `now` (the first one before its tick) and the next, each with its tick.
    fn at(&mut self, now: f64) -> Option<((u32, T), Option<(u32, T)>)> {
        while (self.0.get(1)).is_some_and(|(tick, _)| f64::from(*tick) <= now) {
            self.0.pop_front();
        }
        Some((self.0.front()?.clone(), self.0.get(1).cloned()))
    }
}

/// Where a player is drawn looking, in radians: the yaw as `Quat::from_rotation_y`'s, the pitch
/// positive up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnGaze {
    pub yaw: f32,
    pub pitch: f32,
}

impl DrawnGaze {
    fn of(look: PlayerGaze) -> Self {
        Self {
            yaw: f32::from(look.yaw) / 256.0 * TAU,
            pitch: f32::from(look.pitch.max(-127)) / 127.0 * FRAC_PI_2,
        }
    }

    /// From `self` (`t` = 0) to `to` (1), the shorter way round.
    fn mix(self, to: Self, t: f32) -> Self {
        let turn = (to.yaw - self.yaw + PI).rem_euclid(TAU) - PI;
        Self {
            yaw: self.yaw + turn * t,
            pitch: self.pitch + (to.pitch - self.pitch) * t,
        }
    }
}

/// A block a player is drawn mining, or an item it is drawn consuming, in ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnAct {
    /// Changes at each start.
    pub start: u32,
    /// Since then.
    pub elapsed: f64,
    /// What it takes.
    pub needed: u16,
}

/// A blow a player is drawn striking.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DrawnBlow {
    since: u32,
    /// In the chain of what it strikes with.
    number: usize,
    /// In its hand; `None`: nothing.
    item: Option<ItemTypeId>,
    /// In ticks.
    lands: u32,
    every: u32,
    landed: bool,
}

/// Another player: the states received, oldest first, and the one drawn.
#[derive(Component, Debug, Default)]
pub struct OtherPlayer {
    heard: VecDeque<Heard>,
    drawn: Option<Body>,
    /// For how long it has been drawn at the same place, in ticks.
    still: f64,
    gazes: Changes<PlayerGaze>,
    gaze: Option<DrawnGaze>,
    actions: Changes<PlayerAction>,
    /// The action drawn, and the moment.
    action: Option<(PlayerAction, f64)>,
    /// The tick of that action.
    since: u32,
    /// The last blow it was drawn beginning.
    blow: Option<DrawnBlow>,
    landed: bool,
    broke: bool,
    used: bool,
    consumed: bool,
    struck: bool,
    hands: Changes<PlayerHand>,
    /// Read as a blow begins, for how fast it goes.
    statuses: Changes<Statuses>,
    hand: PlayerHand,
    emotes: Changes<PlayerEmote>,
    /// The emote drawn, and the ticks since it started.
    emote: Option<(EmotePlayed, f64)>,
    hurts: Changes<PlayerHurt>,
    hurt: Option<PlayerHurt>,
}

impl OtherPlayer {
    /// One that is drawn as `body`.
    #[cfg(test)]
    pub(crate) fn drawn_as(body: Body) -> Self {
        Self {
            drawn: Some(body),
            ..Self::default()
        }
    }

    /// What is drawn this frame; `None` before the first.
    pub fn drawn(&self) -> Option<Body> {
        self.drawn
    }

    /// The box of its body where it is drawn this frame, for what the simulation asks of it.
    pub fn box_drawn(&self, bodies: &Bodies) -> Option<Aabb> {
        let Body { pos, held, .. } = self.drawn?;
        Some(bodies.of(held.as_ref()).aabb(pos.0))
    }

    /// Where it is drawn looking; `None` before the server said.
    pub fn gaze(&self) -> Option<DrawnGaze> {
        self.gaze
    }

    /// What it is drawn mining. Past its time by [`Act::MINING_KEPT_TICKS`] it is nothing: whoever
    /// plays it never said it stopped.
    pub fn mining(&self) -> Option<DrawnAct> {
        let (action, now) = self.action?;
        match action.act {
            Act::Mining { since, needed } => Self::since(now, since, needed),
            Act::Consuming { .. } | Act::Drawing { .. } | Act::Nothing => None,
        }
    }

    /// As [`Self::mining`], what it is seen consuming, or drawing for as long as it likes: of the item it holds.
    pub fn consuming(&self) -> Option<DrawnAct> {
        let (action, now) = self.action?;
        match action.act {
            Act::Consuming { since, needed } => Self::since(now, since, needed),
            Act::Drawing { since, needed } => Some(DrawnAct {
                start: since,
                elapsed: (now - f64::from(since)).max(0.0),
                needed,
            }),
            Act::Mining { .. } | Act::Nothing => None,
        }
    }

    fn since(now: f64, since: u32, needed: u16) -> Option<DrawnAct> {
        let elapsed = now - f64::from(since);
        let most = f64::from(needed) + f64::from(Act::MINING_KEPT_TICKS);
        (elapsed <= most).then_some(DrawnAct {
            start: since,
            elapsed: elapsed.max(0.0),
            needed,
        })
    }

    /// The blow it is drawn striking, until it lands.
    pub fn striking(&self) -> Option<DrawnAct> {
        let (blow, (_, now)) = (self.blow.filter(|blow| !blow.landed)?, self.action?);
        Some(DrawnAct {
            start: blow.since,
            elapsed: (now - f64::from(blow.since)).max(0.0),
            needed: u16::try_from(blow.lands).unwrap_or(u16::MAX),
        })
    }

    /// Which blow of its chain the last one drawn is, 1 for the first.
    pub fn blow_number(&self) -> u8 {
        let number = self.blow.map_or(0, |blow| blow.number);
        u8::try_from(number + 1).unwrap_or(u8::MAX)
    }

    /// Whether a blow of its lands at this frame, whoever it meets.
    pub fn landed(&self) -> bool {
        self.landed
    }

    /// Whether a block it broke goes at this frame.
    pub fn broke(&self) -> bool {
        self.broke
    }

    /// Whether it places or uses a block at this frame.
    pub fn used(&self) -> bool {
        self.used
    }

    /// Whether it is done with an item it consumed at this frame.
    pub fn consumed(&self) -> bool {
        self.consumed
    }

    /// The item it is drawn holding.
    pub fn item(&self) -> Option<ItemTypeId> {
        self.hand.item
    }

    /// Whether it is drawn improved (ADR 0107).
    pub fn improved(&self) -> bool {
        self.hand.improved
    }

    /// The emote it is drawn playing, and the ticks since it started.
    pub fn emote(&self) -> Option<(&EmotePlayed, f64)> {
        self.emote
            .as_ref()
            .map(|(played, elapsed)| (played, *elapsed))
    }

    /// The last harm that struck it, as it is drawn; `None` before the server said.
    pub fn hurt(&self) -> Option<&PlayerHurt> {
        self.hurt.as_ref()
    }

    /// Its look, its hand, its emote, what struck it and its action at `now`. A block gone before the first action drawn is not seen
    /// going.
    fn act(&mut self, now: f64, delay: f64) {
        self.gaze = self.gazes.at(now).map(|((start, from), to)| {
            let from = DrawnGaze::of(from);
            to.map_or(from, |(end, to)| {
                let start = way_start(start, end, delay);
                // Before `end`, or `to` would be the one held; without a delay it is held at once.
                let t = (now - start) / (f64::from(end) - start).max(f64::EPSILON);
                from.mix(DrawnGaze::of(to), t.clamp(0.0, 1.0) as f32)
            })
        });
        let action = self.actions.at(now).map(|((since, action), _)| {
            self.since = since;
            action
        });
        let before = self.action.map(|(action, _)| action).zip(action);
        self.broke = before.is_some_and(|(before, action)| before.broken != action.broken);
        self.used = before.is_some_and(|(before, action)| before.used != action.used);
        self.consumed = before.is_some_and(|(before, action)| before.consumed != action.consumed);
        self.hand = (self.hands.at(now)).map_or_else(PlayerHand::default, |((_, hand), _)| hand);
        self.emote = (self.emotes.at(now))
            .and_then(|((_, emote), _)| emote.played)
            .map(|played| {
                let elapsed = (now - f64::from(played.since)).max(0.0);
                (played, elapsed)
            });
        self.hurt = self.hurts.at(now).map(|((_, hurt), _)| hurt);
        self.struck = before.is_some_and(|(before, action)| before.struck != action.struck);
        self.action = action.map(|action| (action, now));
    }

    /// Its blows, after [`Self::act`]: one that begins has the time and the place in its chain that the item in its
    /// hand says, as the server counts them, and as long as the statuses it had then make them.
    fn strike(&mut self, items: Option<&Items>) {
        if self.struck {
            self.blow = (|| {
                let (items, item) = (items?, self.hand.item);
                // Whether it has a use left is not told: as if it had.
                let holding = item.and_then(|item| items.get(item)).map(|item| Holding {
                    item,
                    worn_out: false,
                    count: None,
                });
                let (strikes, _) = items.strikes(holding)?;
                let last = self.blow.filter(|last| last.item == item);
                let last = last.map(|last| (Tick(last.since), last.number, last.every));
                let number = next_blow(strikes, last, Tick(self.since));
                let blow = strikes.blows.get(number)?;
                let statuses = self.statuses.at(self.since.into());
                let statuses = statuses.map(|((_, statuses), _)| statuses);
                let hands = hands_of(statuses.as_ref(), pace_tick(Tick(self.since)));
                Some(DrawnBlow {
                    since: self.since,
                    number,
                    item,
                    lands: hands.striking(blow_ticks(blow.lands_ms)),
                    every: hands.striking(blow_ticks(blow.every_ms)),
                    landed: false,
                })
            })();
        }
        self.landed = false;
        if let (Some(blow), Some((_, now))) = (&mut self.blow, self.action)
            && !blow.landed
            && now - f64::from(blow.since) >= f64::from(blow.lands)
        {
            (blow.landed, self.landed) = (true, true);
        }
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

/// When the way to a state of tick `to` starts, coming from one of tick `from`: nothing is sent of
/// what does not change, so the two may be seconds apart, and the way takes the last `delay` ticks
/// at most.
fn way_start(from: u32, to: u32, delay: f64) -> f64 {
    f64::from(from).max(f64::from(to) - delay)
}

/// The state at `now`, on the way from `from` to `to`; `None` while it is still at `from`.
///
/// The way starts at [`way_start`]. A distance the player's speed does
/// not explain is a teleport or a respawn: it stays at `from`, then is at `to`.
fn between(from: &Heard, to: &Heard, now: f64, delay: f64, jump_blocks: f32) -> Option<Body> {
    let end = f64::from(to.tick);
    let start = way_start(from.tick, to.tick, delay);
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
pub(crate) fn draw_other_players(
    time: Res<'_, Time<Real>>,
    settings: Res<'_, OtherPlayersSettings>,
    checkpoints: Res<'_, ReplicationCheckpointMap>,
    items: Option<Res<'_, Items>>,
    mut clock: ResMut<'_, DrawnClock>,
    mut players: Query<
        '_,
        '_,
        (
            &SimPos,
            &SimVel,
            &MoveState,
            (
                Option<&BodyState>,
                Option<&PlayerGaze>,
                Option<&PlayerAction>,
                Option<&PlayerHand>,
                Option<&PlayerEmote>,
                Option<&PlayerHurt>,
            ),
            &ConfirmHistory,
            Option<&Statuses>,
            &mut OtherPlayer,
            &mut Transform,
        ),
        (Without<LocalPlayer>, Without<Predicted>),
    >,
) {
    let mut newest = checkpoints.last_confirmed_tick().map(|tick| tick.0);
    for (
        &pos,
        &vel,
        &movement,
        (held, look, action, hand, emote, hurt),
        confirmed,
        statuses,
        mut player,
        _,
    ) in &mut players
    {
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
            if let Some(&look) = look {
                player.gazes.hear(tick.0, look);
            }
            if let Some(&action) = action {
                player.actions.hear(tick.0, action);
            }
            if let Some(statuses) = statuses {
                player.statuses.hear_of(tick.0, statuses);
            }
            if let Some(&hand) = hand {
                player.hands.hear(tick.0, hand);
            }
            if let Some(emote) = emote {
                player.emotes.hear(tick.0, emote.clone());
            }
            if let Some(hurt) = hurt {
                player.hurts.hear(tick.0, hurt.clone());
            }
            newest = newest.max(Some(tick.0));
        }
    }
    let elapsed = time.delta_secs_f64() * f64::from(TICK_HZ);
    let delay = settings.delay_ticks();
    let Some(now) = clock.advance(elapsed, newest, delay) else {
        return;
    };
    for (.., mut player, mut transform) in &mut players {
        player.act(now, delay);
        player.strike(items.as_deref());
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
