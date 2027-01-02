//! Blocks that lead to another realm (`leads_to`, ADR 0109): who is in one goes where it says, the same way as who is sent by a
//! command or a script, once it was there for as long as the block asks.
//!
//! A block acts on who comes into it, once: who was put in one, out of another realm, by joining or by a script, and who was sent or
//! refused already, has to leave it before it acts again; and so has who it came to, laid or put in use where somebody stood, or anybody
//! could send others away. So two blocks face to face throw nobody to and fro, and a realm that does not open is asked for once, not at
//! each tick. What it costs follows the players (INV-30).

use bevy::prelude::*;
use game_content::blocks::{LeadsFor, LeadsTo};
use game_protocol::PlayerId;
use game_sim::{
    Blocks, Bodies, BodyState, MoveState, PrevSimPos, SimPos, Tick, VoxelWorld, touched,
};
use game_voxel::Aabb;

use super::{Destination, Going, LastSent, goes};
use crate::gauges::{Dead, GaugeStep};
use crate::lying::LyingTurn;
use crate::mechanisms::{Lead, LeadRules};
use crate::realm::{InRealm, RealmBlocks, Realms};
use crate::realms::{MadeFor, RealmLimits, RealmName, WorldRealms};
use crate::schedule::running;
use crate::session::{Placing, SessionPlayer};
use crate::world::ticks_since;

#[cfg(test)]
mod tests;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<LeadRules>().init_resource::<LastSent>();
    app.register_required_components::<SessionPlayer, Led>();
    app.add_observer(was_put)
        // Where the tick's movement left it, and once it is known whether it died there.
        .add_systems(FixedPostUpdate, lead.after(GaugeStep::Told).after(LyingTurn).run_if(running));
}

/// On a player: what blocks that lead elsewhere may do to it.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Led {
    /// It did not walk into what it is in, or was sent by it: that one, the first it is found in if it is not known yet, does
    /// nothing until it is out of it.
    Put(Option<u16>),
    /// It is in none.
    Out,
    /// In one that leads there, a number of [`LeadRules`], since that tick.
    In { lead: u16, since: Tick },
}

impl Default for Led {
    fn default() -> Self {
        Self::Put(None)
    }
}

/// Who is put somewhere did not walk into what is there.
fn was_put(put: On<'_, '_, Insert<Placing>>, mut players: Query<'_, '_, &mut Led>) {
    if let Ok(mut led) = players.get_mut(put.entity) {
        *led = Led::Put(None);
    }
}

/// Where `lead` has `player` go from a realm, the main one or that called `here`; `None` when it is there already.
fn destination(
    lead: &Lead,
    player: PlayerId,
    (in_main, here): (bool, Option<&RealmName>),
) -> Option<Destination> {
    match &lead.to {
        LeadsTo::Main | LeadsTo::Back if in_main => None,
        LeadsTo::Main => Some(Destination::Main),
        LeadsTo::Back => Some(Destination::Back),
        // The same block does for both ways.
        LeadsTo::Realm(name) if here.is_some_and(|here| here.name == *name) => {
            Some(Destination::Back)
        }
        LeadsTo::Realm(name) => Some(Destination::Realm {
            name: RealmName {
                name: name.clone(),
                key: match lead.whose {
                    None => String::new(),
                    Some(LeadsFor::Player) => format!("player/{}", player.get()),
                    Some(LeadsFor::Everyone) => "everyone".to_owned(),
                },
            },
            // One made on demand is of the block's own pack: the content was refused otherwise.
            makes: lead.whose.map_or(MadeFor::Nobody, |whose| MadeFor::Player {
                player,
                alone: whose == LeadsFor::Player,
            }),
        }),
    }
}

/// Where the blocks that `body` touches lead: as `was` if one of them does, else as the first of them.
fn lead_at(
    rules: &LeadRules,
    (world, blocks): (&VoxelWorld, &Blocks),
    body: Aabb,
    was: Option<u16>,
) -> Option<u16> {
    let mut found = None;
    touched(world, blocks, body, |block| {
        if let Some(lead) = rules.of(block)
            && (found.is_none() || Some(lead) == was)
        {
            found = Some(lead);
        }
    });
    found
}

/// Has the players that came into a block that leads elsewhere go there.
fn lead(
    rules: Res<'_, LeadRules>,
    (blocks, bodies): (Option<Res<'_, Blocks>>, Option<Res<'_, Bodies>>),
    worlds: Realms<'_, '_, &'static RealmBlocks>,
    (named, limits): (Option<Res<'_, WorldRealms>>, Option<Res<'_, RealmLimits>>),
    (tick, mut sent): (Res<'_, Tick>, ResMut<'_, LastSent>),
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &SessionPlayer,
            &InRealm,
            (&PrevSimPos, &SimPos, &MoveState, Option<&BodyState>),
            Option<&Going>,
            &mut Led,
        ),
        (Without<Placing>, Without<Dead>),
    >,
    mut commands: Commands<'_, '_>,
) {
    let (Some(blocks), Some(bodies)) = (blocks, bodies) else {
        return;
    };
    if !rules.any() {
        return;
    }
    let limits = limits.as_deref().copied().unwrap_or_default();
    for (entity, whose, &InRealm(realm), (before, feet, movement, state), going, mut led) in
        &mut players
    {
        let Some(world) = worlds.get(realm) else {
            continue;
        };
        let was = match *led {
            Led::In { lead, .. } => Some(lead),
            Led::Put(lead) => lead,
            Led::Out => None,
        };
        let body = bodies.of(state);
        // Through blocks, it is in none.
        let found = (!movement.noclipping())
            .then(|| lead_at(&rules, (world, &blocks), body.aabb(feet.0), was))
            .flatten();
        // What is there now where it stood already came to it.
        let came = |lead| {
            let there = lead_at(&rules, (world, &blocks), body.aabb(before.0), Some(lead));
            there != Some(lead)
        };
        let now = match (*led, found) {
            (_, None) => Led::Out,
            (Led::Put(None), Some(lead)) => Led::Put(Some(lead)),
            (Led::Put(Some(put)), Some(lead)) if put == lead => Led::Put(Some(lead)),
            (Led::In { lead, since }, Some(found)) if lead == found => Led::In { lead, since },
            (Led::Out, Some(lead)) if !came(lead) => Led::Put(Some(lead)),
            (Led::Put(_) | Led::Out | Led::In { .. }, Some(lead)) => Led::In { lead, since: *tick },
        };
        led.set_if_neq(now);
        let Led::In { lead: of, since } = now else {
            continue;
        };
        let Some(lead) = (rules.get(of)).filter(|lead| ticks_since(*tick, since) >= lead.after)
        else {
            continue;
        };
        let here = named.as_ref().and_then(|named| named.name_of(realm));
        if let Some(to) = destination(lead, whose.player, (realm.is_main(), here))
            && sent.lets(whose.player, &limits, *tick)
        {
            *led = Led::Put(Some(of));
            goes(&mut commands, (entity, going), to, *tick);
        }
    }
}
