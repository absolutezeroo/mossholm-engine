//! The break button of a player who strikes (ADR 0101), with a weapon or a bare hand. A press strikes if a body is
//! nearer than the block aimed at, or if none is aimed at; else it mines, until it is let go. The body of a player
//! counts only where players may harm one another ([`PlayersHarmPlayers`]). What is no weapon
//! strikes the air once, and mines the block it comes to. The button held down
//! goes on striking at the pace of the item's file, and a press that comes too early waits for its turn, one at
//! most: the same pace, and the same chain of blows, as the server keeps.
//!
//! The server is told when, never whom (`ClientIntent::Strike`), and how late this client draws the others. The arm
//! goes at once, and touches when the blow lands; what comes of it is the server's word alone.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::items::{Holding, Strikes};
use game_net::IntentChannel;
use game_protocol::{ClientIntent, MoveInput};
use game_sim::{
    Blow, Bodies, BodyState, HandsChange, Items, MoveAbilities, PlayModes, PlayerMode, SimPos,
    Tick, VoxelWorld, blow_ticks, next_blow, struck,
};
use game_voxel::{Aabb, BlockRegistry, ItemTypeId, SubBlockPos};
use lightyear::prelude::LocalTimelineShift;
use std::num::NonZeroU8;

use super::LocalPlayer;
use super::editing::Senders;
use super::hotbar::Hotbar;
use super::mining::UnderWay;
use crate::creatures::Creatures;
use crate::net::players::smoothing::{DrawnClock, OtherPlayer};
use crate::player::camera::OrbitCamera;
use crate::units::to_blocks_f32;

/// The slot in the hand, and what it holds.
type Held = (usize, Option<ItemTypeId>);

/// A blow begun, in ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Begun {
    since: Tick,
    /// In the chain of what it is struck with.
    number: usize,
    held: Held,
    lands: u32,
    every: u32,
}

impl Begun {
    fn age(&self, now: Tick) -> u32 {
        now.0.wrapping_sub(self.since.0)
    }
}

/// The break button, in one frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Button {
    pub held: bool,
    pub pressed: bool,
}

/// What a press of the break button is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Press {
    /// Strikes, and goes on until the button is let go.
    Strikes,
    /// One blow into the air; held, the button mines whatever it comes to.
    Swings,
    Mines,
}

/// The blows of this client's player.
#[derive(Resource, Default, Debug)]
pub struct Striking {
    /// The button is held by a press that struck: it mines nothing until it is let go.
    strikes: bool,
    /// A press that waits for the last blow to be over.
    waits: bool,
    last: Option<Begun>,
    /// The blows begun so far, wrapping: the last one's number.
    begun: u32,
    /// What its player's statuses change of its hands, as the server counts them.
    hands: HandsChange,
}

impl Striking {
    /// The button is as `button` says at `now`, with `hand`, what is in it if it strikes. `finds`: what a press
    /// is for, with a blow so wide, asked at a press alone. Gives whether a blow begins.
    fn step(
        &mut self,
        button: Button,
        hand: Option<(Held, &Strikes)>,
        now: Tick,
        finds: impl FnOnce(u16) -> Press,
    ) -> bool {
        if !button.held {
            self.strikes = false;
        }
        let Some((held, strikes)) = hand else {
            // Put away: what it was pressed for is no longer there. The button is to be let go all the same.
            self.waits = false;
            self.strikes &= !button.pressed;
            return false;
        };
        let last = self.last.filter(|last| last.held == held);
        let last = last.map(|last| (last.since, last.number, last.every));
        let number = next_blow(strikes, last, now);
        let Some(blow) = strikes.blows.get(number) else {
            return false;
        };
        let over = (self.last).is_none_or(|last| last.age(now) >= last.every);
        if button.pressed {
            let press = finds(blow.arc);
            self.strikes = press == Press::Strikes;
            // Into the air it is now or never: the button may be mining by the time its turn comes.
            self.waits = self.strikes || (press == Press::Swings && over);
        }
        if !over || !(self.waits || self.strikes) {
            return false;
        }
        self.waits = false;
        self.last = Some(Begun {
            since: now,
            number,
            held,
            lands: self.hands.striking(blow_ticks(blow.lands_ms)),
            every: self.hands.striking(blow_ticks(blow.every_ms)),
        });
        self.begun = self.begun.wrapping_add(1);
        true
    }

    /// The controls are off, or the rules are others: the button is to be pressed again. The pace stays.
    pub(super) fn let_go(&mut self) {
        self.strikes = false;
        self.waits = false;
    }

    /// The blow that has not landed yet at `now`.
    pub fn under_way(&self, now: Tick) -> Option<UnderWay> {
        let last = self.last?;
        let spent = last.age(now);
        (spent < last.lands).then_some(UnderWay {
            start: self.begun,
            spent,
            needed: last.lands,
        })
    }

    /// Which blow of its chain the last one is, 1 for the first.
    pub fn number(&self) -> u8 {
        let number = self.last.map_or(0, |last| last.number);
        u8::try_from(number + 1).unwrap_or(u8::MAX)
    }

    /// The blows landed so far, whoever they met: a change is one more.
    pub fn landed(&self, now: Tick) -> u32 {
        let on_its_way = u32::from(self.under_way(now).is_some());
        self.begun.wrapping_sub(on_its_way)
    }
}

/// Whether players may harm one another in this world, as the server says: not until it does.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct PlayersHarmPlayers(pub bool);

/// The players that a blow of this client's may strike, as they are drawn.
#[derive(SystemParam)]
pub(crate) struct Others<'w, 's> {
    harm: Option<Res<'w, PlayersHarmPlayers>>,
    modes: PlayModes<'w>,
    players: Query<
        'w,
        's,
        (
            &'static OtherPlayer,
            Option<&'static PlayerMode>,
            Option<&'static MoveAbilities>,
        ),
        Without<LocalPlayer>,
    >,
}

impl Others<'_, '_> {
    /// Their boxes, but for the dead and for those whose mode spares them, whom a blow goes through.
    fn boxes_drawn(&self, bodies: &Bodies) -> impl Iterator<Item = Aabb> {
        let harm = self.harm.as_ref().is_some_and(|harm| harm.0);
        (self.players.iter())
            .filter(move |_| harm)
            .filter(move |(_, mode, abilities)| {
                let dead = abilities.is_some_and(|abilities| abilities.inert);
                !dead && self.modes.rules(*mode).harmed
            })
            .filter_map(move |(other, ..)| other.box_drawn(bodies))
    }
}

/// What a press of the break button is judged from, beside what [`super::edit_from_mouse`] reads.
#[derive(SystemParam)]
pub(crate) struct Fighting<'w, 's> {
    striking: Option<ResMut<'w, Striking>>,
    creatures: Option<Res<'w, Creatures>>,
    clock: Option<Res<'w, DrawnClock>>,
    bodies: Option<Res<'w, Bodies>>,
    players: Query<'w, 's, (&'static SimPos, Option<&'static BodyState>), With<LocalPlayer>>,
    others: Others<'w, 's>,
}

/// What the player sees and holds as it presses.
pub(super) struct Before<'a> {
    pub world: &'a VoxelWorld,
    pub blocks: &'a BlockRegistry,
    pub camera: Option<&'a OrbitCamera>,
    /// How far the block aimed at is, in blocks.
    pub block: Option<f32>,
    pub hotbar: &'a Hotbar,
    pub slot: usize,
    pub items: Option<&'a Items>,
    /// The rules of its mode let it.
    pub may: bool,
    /// What its statuses change of its hands.
    pub hands: HandsChange,
}

impl Fighting<'_, '_> {
    /// Goes on with the button. Whether it is held by a press that struck: then it mines nothing.
    pub(super) fn press(
        &mut self,
        button: Button,
        before: &Before<'_>,
        now: Tick,
        senders: &mut Senders<'_, '_>,
    ) -> bool {
        let Some(striking) = self.striking.as_deref_mut() else {
            return false;
        };
        striking.hands = before.hands;
        let (hand, own) = before.weapon().unzip();
        let (creatures, bodies) = (self.creatures.as_deref(), self.bodies.as_deref());
        let (from, others) = (self.players.single().ok(), &self.others);
        let begins = striking.step(button, hand, now, |arc| {
            if before.block.is_none() && own == Some(true) {
                return Press::Strikes;
            }
            let found = (|| {
                let ((_, strikes), bodies) = (hand?, bodies?);
                let ((feet, body), camera) = (from?, before.camera?);
                let eyes = SubBlockPos {
                    y: feet.0.y.saturating_add(bodies.of(body).eyes),
                    ..feet.0
                };
                let look = MoveInput {
                    yaw: camera.move_yaw(),
                    pitch: camera.move_pitch(),
                    ..MoveInput::default()
                };
                let blow = Blow::looking(eyes, look, strikes.reach, arc);
                let creatures = (creatures.into_iter())
                    .flat_map(|creatures| creatures.boxes_drawn(bodies))
                    .map(|(_, body)| body);
                // Whoever it is: the server finds them again.
                let there = creatures
                    .chain(others.boxes_drawn(bodies))
                    .map(|body| ((), body));
                let met = struck(before.world, before.blocks, &blow, there, NonZeroU8::MAX);
                Some((met.iter()).any(|met| {
                    before
                        .block
                        .is_none_or(|block| to_blocks_f32(met.far) < block)
                }))
            })();
            match (found, before.block) {
                (Some(true), _) => Press::Strikes,
                (_, Some(_)) => Press::Mines,
                (_, None) => Press::Swings,
            }
        });
        if begins && let Ok(mut sender) = senders.single_mut() {
            let (players_behind, creatures_behind) =
                (self.clock.as_deref()).map_or((0, 0), |clock| clock.behind(now));
            sender.send::<IntentChannel>(ClientIntent::Strike {
                tick: now.0,
                players_behind,
                creatures_behind,
            });
        }
        striking.strikes
    }
}

impl Before<'_> {
    /// What is in the hand and how it strikes, as the server judges it, and whether that is what the item
    /// itself says; `None`: it strikes nobody.
    fn weapon(&self) -> Option<((Held, &Strikes), bool)> {
        let items = self.items.filter(|_| self.may)?;
        let (held, free) = (self.hotbar.get(self.slot), self.hotbar.free_items);
        let holding = (held.item.and_then(|item| items.get(item))).map(|item| Holding {
            item,
            worn_out: held.worn_out && !free,
            count: (!free).then_some(held.count),
        });
        let (strikes, own) = items.strikes(holding)?;
        Some((((self.slot, held.item), strikes), own))
    }
}

pub(super) fn plugin(app: &mut App) {
    crate::session::reset_on_leave::<Striking>(app);
    crate::session::reset_on_leave::<PlayersHarmPlayers>(app);
    app.init_resource::<Striking>()
        .init_resource::<PlayersHarmPlayers>()
        .add_observer(shift);
}

/// The client's clock jumped: what it counts moves with it.
fn shift(shift: On<'_, '_, LocalTimelineShift>, mut striking: ResMut<'_, Striking>) {
    if let Some(last) = striking.last.as_mut() {
        last.since = Tick(last.since.0.wrapping_add_signed(shift.delta));
    }
}

#[cfg(test)]
mod tests;
