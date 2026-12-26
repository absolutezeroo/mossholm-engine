//! What players have of the packs' gauges (ADR 0086): each player's go by the world's clock while it is
//! in the world ([`PlayerGauges`]), their rates worked out again when what the player does changes
//! ([`step`]). Its client is told when a rate or a value changed ([`tell`]), never as time passes: it
//! computes the rest. Saved with the player (`session/saves.rs`), so a player who is away keeps what
//! it had.

use std::sync::Arc;

use bevy::prelude::*;
use game_net::{PaysForBlocks, WorldChannel};
use game_persistence::StoredGauge;
use game_protocol::{BoundedList, GaugeNow, GaugesNow, WorldToClient};
use game_sim::{
    Blocks, Bodies, BodyState, Doing, GaugeNames, Gauges, GaugesHeld, MoveState, PrevSimPos,
    SimPos, Tick, VoxelWorld, doing,
};
use lightyear::prelude::{ControlledBy, MessageSender};

use crate::mechanisms::FlowRules;
use crate::schedule::ServerSet;
use crate::session::Placing;
use crate::streaming::ChunkStream;
use crate::world::WorldClock;

#[cfg(test)]
mod tests;

/// The rules of the packs' gauges, on the numbers of [`GaugeNames`].
#[derive(Resource, Deref, Debug, Default)]
pub(crate) struct GaugeRules(pub Gauges);

/// What each fluid does to a body in it.
#[derive(Resource, Debug)]
pub(crate) struct BodyFluids(pub Arc<FlowRules>);

/// On a player: what it has of each gauge.
#[derive(Component, Debug, Default)]
pub(crate) struct PlayerGauges {
    held: GaugesHeld,
    /// Its client knows the values and the rates.
    told: bool,
    /// What the database was last given, by number.
    saved: Vec<i32>,
}

impl PlayerGauges {
    /// What a player whose rows are `stored` enters the world with at `now`; one without rows has what
    /// each gauge starts at.
    pub fn entering(rules: &Gauges, names: &GaugeNames, stored: &[StoredGauge], now: u64) -> Self {
        let held = rules.held(now, |number| {
            let (name, _) = names.get(number)?;
            let row = stored.iter().find(|row| row.gauge == name)?;
            Some(row.value)
        });
        Self {
            held,
            told: false,
            saved: Vec::new(),
        }
    }

    pub fn value(&self, rules: &Gauges, number: usize, now: u64) -> Option<i32> {
        rules.value(&self.held, number, now)
    }

    /// Sets a gauge: what it holds then, brought within its bounds.
    pub fn set(&mut self, rules: &Gauges, number: usize, value: i32, now: u64) -> Option<i32> {
        self.told = false;
        rules.set(&mut self.held, number, value, now)
    }

    /// What is to be saved at `now`, unless the database was given the same; it is then taken for
    /// given.
    pub fn to_save(
        &mut self,
        rules: &Gauges,
        names: &GaugeNames,
        now: u64,
    ) -> Option<Vec<StoredGauge>> {
        let values: Vec<i32> = (0..names.iter().len())
            .map_while(|number| rules.value(&self.held, number, now))
            .collect();
        if values == self.saved {
            return None;
        }
        let rows = names
            .iter()
            .zip(&values)
            .map(|((name, _), &value)| StoredGauge {
                gauge: name.to_owned(),
                value,
            })
            .collect();
        self.saved = values;
        Some(rows)
    }

    /// [`Self::to_save`] was refused: nothing was given.
    pub fn not_saved(&mut self) {
        self.saved.clear();
    }
}

pub(crate) fn plugin(app: &mut App) {
    // After the tick's movement, every tick, those simulated together in a late frame included.
    app.add_systems(FixedPostUpdate, step).add_systems(
        Update,
        tell.in_set(ServerSet::Send)
            // One after the other with the senders of this channel.
            .after(crate::skies::told::tell_weather)
            .before(crate::effects::tell::<game_protocol::ParticlesStarted>)
            .run_if(crate::shutdown::running),
    );
}

/// What each player in the world is doing, and how fast its gauges go for it. A player still being
/// placed waits, and so do its gauges.
#[expect(
    clippy::type_complexity,
    reason = "what a player does is told by all of these"
)]
fn step(
    (world, blocks, bodies): (
        Res<'_, VoxelWorld>,
        Option<Res<'_, Blocks>>,
        Res<'_, Bodies>,
    ),
    rules: Option<Res<'_, GaugeRules>>,
    fluids: Option<Res<'_, BodyFluids>>,
    clock: Res<'_, WorldClock>,
    mut players: Query<
        '_,
        '_,
        (
            &SimPos,
            &PrevSimPos,
            &MoveState,
            Option<&BodyState>,
            Has<PaysForBlocks>,
            &mut PlayerGauges,
        ),
        Without<Placing>,
    >,
) {
    let (Some(blocks), Some(rules)) = (blocks, rules) else {
        return;
    };
    if rules.is_empty() {
        return;
    }
    let breathable = |fluid| {
        fluids
            .as_ref()
            .and_then(|fluids| fluids.0.contact(fluid))
            .is_none_or(|contact| contact.breathable)
    };
    for (feet, before, movement, state, pays, mut gauges) in &mut players {
        let Some(doing) = doing(
            &world,
            &blocks,
            &bodies.of(state),
            (before.0, feet.0),
            movement,
            breathable,
        ) else {
            continue;
        };
        let doing = doing.with(Doing::BUILDS_FREELY, !pays);
        let gauges = gauges.bypass_change_detection();
        if rules.step(&mut gauges.held, doing, clock.ticks()) {
            gauges.told = false;
        }
    }
}

/// Tells each player whose gauges changed otherwise than by time.
fn tell(
    rules: Option<Res<'_, GaugeRules>>,
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
    mut players: Query<'_, '_, (&ControlledBy, &mut PlayerGauges)>,
    mut links: Query<'_, '_, (&ChunkStream, &mut MessageSender<WorldToClient>)>,
) {
    let Some(rules) = rules.filter(|rules| !rules.is_empty()) else {
        return;
    };
    for (owner, mut gauges) in &mut players {
        if gauges.told {
            continue;
        }
        let Ok((stream, mut sender)) = links.get_mut(owner.owner) else {
            continue;
        };
        if stream.cut_off() {
            continue;
        }
        if let Some(now) = now(&rules, &gauges.held, *clock, *tick) {
            sender.send::<WorldChannel>(WorldToClient::Gauges(now));
        }
        gauges.told = true;
    }
}

/// What a player is told of its gauges; `None` when it is told of none.
fn now(rules: &Gauges, held: &GaugesHeld, clock: WorldClock, tick: Tick) -> Option<GaugesNow> {
    let gauges: Vec<GaugeNow> = rules
        .told(held, clock.ticks())
        .filter_map(|(number, value, rate)| {
            Some(GaugeNow {
                gauge: u8::try_from(number).ok()?,
                value,
                rate,
            })
        })
        .collect();
    if gauges.is_empty() {
        return None;
    }
    Some(GaugesNow {
        tick: tick.0,
        gauges: BoundedList::new(gauges)?,
    })
}
