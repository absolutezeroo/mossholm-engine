//! What creatures do to players (ADR 0097): who strikes hands each blow over ([`StruckPlayers`]), and it is dealt here
//! as any harm, then pushes the player away. Their client learns of the push as it learns any correction.

use bevy::prelude::*;
use game_protocol::PlayerId;
use game_sim::{MoveState, PlayerState, SimPos, SimVel, Statuses, Tick, push_away};
use game_voxel::SubBlockPos;

use super::{BodyRules, Dead, GaugeRules, Lasting, Moment, PlayerGauges, Source};
use crate::session::{Placing, SessionPlayer};
use crate::world::WorldClock;

/// A blow that strikes a player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct StruckPlayer {
    pub player: PlayerId,
    /// The kind of harm, by its number.
    pub harm: u16,
    /// In thousandths.
    pub amount: i32,
    /// Where the feet of who struck it are, and the way it looks.
    pub from: (SubBlockPos, u16),
    /// How fast it is pushed away, in thousandths of a block a second.
    pub push: u16,
}

/// The players that creatures struck, until it is done to them.
#[derive(Resource, Default, Debug)]
pub(crate) struct StruckPlayers(pub Vec<StruckPlayer>);

/// What a blow does to a player it struck.
type Body = (
    &'static SessionPlayer,
    (&'static mut PlayerGauges, &'static mut Statuses),
    &'static SimPos,
    (&'static mut SimVel, &'static mut MoveState),
);

/// Harms each player that a creature struck: one who left, is dead or is being placed gets none of it.
pub(super) fn struck_by_creatures(
    mut struck: ResMut<'_, StruckPlayers>,
    rules: Option<Res<'_, GaugeRules>>,
    content: Res<'_, BodyRules>,
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
    mut players: Query<'_, '_, Body, (Without<Placing>, Without<Dead>)>,
) {
    // Read first: a write would mark it changed at every tick.
    if struck.0.is_empty() {
        return;
    }
    let blows = std::mem::take(&mut struck.0);
    let Some(rules) = rules else {
        return;
    };
    for (session, (mut gauges, mut statuses), feet, (mut vel, mut movement)) in &mut players {
        for blow in blows.iter().filter(|blow| blow.player == session.player) {
            let mut lasting = Lasting {
                bodies: &content,
                rules: &rules,
                gauges: gauges.bypass_change_detection(),
                statuses: &mut statuses,
                at: Moment::after(*tick, *clock),
            };
            let took = lasting.deal(blow.harm, blow.amount, Source::Creature);
            // One that dies of it falls where it is.
            if took && !gauges.emptied(&rules, clock.ticks()) {
                let push = gauges.fights().feels(blow.push);
                push_player(feet.0, (&mut vel, &mut movement), blow.from, push);
            }
        }
    }
}

/// Pushes the player whose feet are at `feet` away `from` who struck it, by `speed` thousandths of a block a second.
pub(crate) fn push_player(
    feet: SubBlockPos,
    (vel, movement): (&mut Mut<'_, SimVel>, &mut Mut<'_, MoveState>),
    from: (SubBlockPos, u16),
    speed: u16,
) {
    let mut body = PlayerState {
        pos: feet,
        vel: vel.0,
        movement: **movement,
        ..PlayerState::default()
    };
    push_away(&mut body, from, speed);
    vel.set_if_neq(SimVel(body.vel));
    movement.set_if_neq(body.movement);
}
