//! What flies (ADR 0106): thrown by players as they let go of an item ([`shoot`]) or by creatures ([`thrown`]), or launched by a script. A flight is an
//! entry of [`Flights`], moved each tick by the function its watchers draw it with ([`way`]), until it meets
//! something; what it does then is a pack's ([`rules`]), and whom it strikes is asked of the mods' scripts ([`asked`]). Clients are told of its two ends alone ([`tell`]).
//!
//! The stack that may be picked up again is the item system's (`inventory::Aloft`): moved as it leaves and as it lands,
//! each time in the batch of the tick (INV-23). A flight kept in memory alone, lost with the server, loses no stack.
//!
//! The cost follows the flights (INV-30): with none, nothing is looked at.

mod asked;
mod rules;
mod shoot;
mod tell;
#[cfg(test)]
mod tests;
mod thrown;
mod way;

use crate::realm::{MainState as _, keeps_open};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_persistence::RealmId;
use game_protocol::{CreatureId, FlightEnd, FlightId, Flying, LyingId, PlayerId};
use game_sim::FlightBody;
use game_voxel::{BlockPos, ChunkPos, Face, ItemTypeId, SubBlockPos};

use crate::creatures::harmed::{Attacker, Dies};
use crate::drawing::DrawsAndLetsGo;
use crate::gauges::GaugeStep;
use crate::inventory::Aloft;
use crate::item_use::Uses;
use crate::lying::LyingTurn;
use crate::schedule::{ServerSet, Step};
use crate::striking::{Met, Strikes};

pub(crate) use asked::{FlightJudge, LetsStrike, Meeting, MeetsBody};
pub(crate) use rules::FlightRules;
pub(crate) use shoot::ItemReleased;

/// Default and range of `projectiles_per_player`.
pub(crate) const DEFAULT_PROJECTILES_PER_PLAYER: u32 = 32;
pub(crate) const PROJECTILES_PER_PLAYER_RANGE: RangeInclusive<u32> = 0..=1024;
/// Default and range of `projectiles_moved_per_tick`.
pub(crate) const DEFAULT_PROJECTILES_MOVED_PER_TICK: u32 = 1024;
pub(crate) const PROJECTILES_MOVED_PER_TICK_RANGE: RangeInclusive<u32> = 16..=16_384;

/// The limits of what flies (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlightLimits {
    /// How many of one player fly at once at most: one more is not thrown.
    pub per_player: usize,
    /// How many are moved in one tick at most, and may fly at once in all the realms: one more is not thrown.
    pub moved_per_tick: usize,
}

impl Default for FlightLimits {
    fn default() -> Self {
        Self::of(
            DEFAULT_PROJECTILES_PER_PLAYER,
            DEFAULT_PROJECTILES_MOVED_PER_TICK,
        )
    }
}

impl FlightLimits {
    pub(crate) fn of(per_player: u32, moved_per_tick: u32) -> Self {
        Self {
            per_player: per_player as usize,
            moved_per_tick: moved_per_tick as usize,
        }
    }

    /// Those of a realm with so many of its `own` in the air, out of `all`: what the others leave it.
    pub(crate) fn of_one(self, own: &Flights, all: usize) -> Self {
        let elsewhere = all.saturating_sub(own.flying.len());
        Self {
            moved_per_tick: self.moved_per_tick.saturating_sub(elsewhere),
            ..self
        }
    }
}

/// One that is to fly.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Launch {
    /// The number of its projectile.
    pub projectile: u16,
    /// What it is, or is drawn as.
    pub item: Option<ItemTypeId>,
    pub body: FlightBody,
    /// Who answers for what it does; `None`: no player.
    pub by: Option<Attacker>,
    /// The creature that threw it, if one did: then no player answers for it.
    pub thrower: Option<CreatureId>,
    /// What it takes from who it strikes, in percent of what its file says.
    pub strength: u32,
    /// Whether something improves what it is, for how it is drawn.
    pub improved: bool,
    /// The stack that it is, if that one may lie somewhere again.
    pub aloft: Option<Aloft>,
}

/// One that flies.
#[derive(Clone, Debug)]
struct Flies {
    launch: Launch,
    body: FlightBody,
    /// In ticks.
    age: u32,
    /// Those it went through.
    through: BTreeSet<Met>,
    /// Those a script has it go through as if they were not there.
    let_by: BTreeSet<Met>,
    /// The links told of it.
    told: BTreeSet<Entity>,
    /// It left, or came into another chunk, since the links were last looked at.
    moved_chunk: bool,
    /// No link was looked at yet.
    new: bool,
}

/// One that ended since the links were told.
#[derive(Clone, Debug)]
struct Over {
    id: FlightId,
    flies: Flies,
    at: SubBlockPos,
    how: FlightEnd,
}

/// Why nothing more flies.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub(crate) enum NotLaunched {
    #[error("as much flies as may")]
    TooMany,
    #[error("its player has as many in the air as they may")]
    TooManyOfPlayer,
}

/// What flies.
#[derive(Component, Default, Debug)]
pub(crate) struct Flights {
    flying: BTreeMap<FlightId, Flies>,
    /// The number the last one was given.
    named: u32,
    over: Vec<Over>,
    /// Counts the times the links were looked at.
    looked: u32,
}

impl Flights {
    /// How many fly.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.flying.len()
    }

    /// Whether one more may fly, thrown by `player` if someone throws it.
    pub(crate) fn has_room(
        &self,
        player: Option<PlayerId>,
        limits: &FlightLimits,
    ) -> Result<(), NotLaunched> {
        if self.flying.len() >= limits.moved_per_tick || self.named == u32::MAX {
            return Err(NotLaunched::TooMany);
        }
        let Some(player) = player else {
            return Ok(());
        };
        let its = |flies: &&Flies| flies.launch.by.is_some_and(|by| by.player == player);
        if self.flying.values().filter(its).count() >= limits.per_player {
            return Err(NotLaunched::TooManyOfPlayer);
        }
        Ok(())
    }

    /// How many are in the air.
    pub(crate) fn count(&self) -> usize {
        self.flying.len()
    }

    /// Whether a creature may throw one more: all of them have half of what may fly, so that players always have some.
    fn has_room_for_creatures(&self, limits: &FlightLimits) -> bool {
        let theirs = (self.flying.values()).filter(|flies| flies.launch.thrower.is_some());
        self.has_room(None, limits).is_ok() && theirs.count() < limits.moved_per_tick / 2
    }

    /// `launch` flies from now on. Whether there was room for it is asked before (`has_room`).
    pub(crate) fn launch(&mut self, launch: Launch) -> FlightId {
        self.named = self.named.saturating_add(1);
        let id = FlightId(self.named);
        let flies = Flies {
            launch,
            body: launch.body,
            age: 0,
            through: BTreeSet::new(),
            let_by: BTreeSet::new(),
            told: BTreeSet::new(),
            moved_chunk: true,
            new: true,
        };
        self.flying.insert(id, flies);
        id
    }
}

impl Flies {
    fn chunk(&self) -> ChunkPos {
        self.body.at.block().chunk()
    }

    /// As a client is told of it, at `body`.
    fn seen(&self, id: FlightId, body: FlightBody) -> Flying {
        Flying {
            id,
            projectile: self.launch.projectile,
            item: self.launch.item,
            at: body.at,
            vel: body.vel,
            bounced: body.bounced,
            improved: self.launch.improved,
        }
    }
}

/// What a flight met, or that its time is over: for the scripts, once what it does is done.
#[derive(Event, Clone, Debug)]
pub(crate) struct FlightMetSomething {
    pub realm: RealmId,
    /// The number of its projectile.
    pub projectile: u16,
    pub item: Option<ItemTypeId>,
    pub by: Option<PlayerId>,
    pub at: SubBlockPos,
    pub what: Hits,
    /// It flies no further.
    pub ends: bool,
    /// What it is among the stacks that lie, where it ends.
    pub lies: Option<LyingId>,
}

/// What a flight met.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hits {
    Block(BlockPos, Face),
    Player(Entity),
    Creature(CreatureId),
    /// Its time was over, or it came to the edge of what is loaded.
    Nothing,
}

/// The step in which things are thrown and fly.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct FliesStep;

pub(crate) fn plugin(app: &mut App) {
    // Each ends by itself: what it is may be a stack, which is to lie somewhere.
    keeps_open::<Flights>(app.world_mut(), |flights| !flights.flying.is_empty());
    app.init_resource::<FlightLimits>()
        .init_resource::<FlightRules>()
        .init_main::<Flights>()
        .add_observer(tell::leave_land)
        .add_systems(
            FixedPostUpdate,
            // Every tick, those simulated together in a late frame included. What flew before what is thrown now, which
            // so leaves the eyes of its player as the tick left them.
            (way::fly, shoot::shoot, thrown::throw)
                .chain()
                .in_set(FliesStep)
                .after(DrawsAndLetsGo)
                .after(Strikes)
                .after(Uses)
                .after(crate::emotes::play_emotes)
                .before(Dies)
                .before(GaugeStep::Told)
                .before(LyingTurn)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // One after the other with the senders of this channel.
            tell::tell_flights
                .in_set(ServerSet::Send)
                .after(crate::lying::tell_lying)
                .after(crate::creatures::tell_creatures)
                .before(Step::SendChunks)
                .run_if(crate::schedule::running),
        );
}
