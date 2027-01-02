//! Death (ADR 0086): a player whose gauge that kills is empty is [`Dead`]. Its gauges stop, its body
//! does nothing by itself (`MoveAbilities::inert`, predicted), and what it asks of the world is refused
//! (`edit`, `inventory`, `emotes` read the component). Its client is told once, and asks to come back
//! when its player wants to: it is then put at the spawn point, as a new player is.
//!
//! Nothing of it is saved but the empty gauge: a player who leaves dead dies again as it enters.

use bevy::prelude::*;
use game_net::{Act, PlayerAction};
use game_protocol::{BoundedList, BoundedText, DeathLine, MAX_DEATH_LINES};
use game_sim::{Bodies, BodyState, MoveAbilities, PrevSimPos, SimPos, SimVel, TICK_HZ, Tick};
use game_voxel::{Aabb, SubBlockPos};

use super::{GaugeRules, PlayerGauges};
use crate::realm::{InRealm, Realms};
use crate::screens::ScreenSession;
use crate::session::{Placing, Teleported};
use crate::world::{SpawnPoint, WorldClock};

/// The key of what is said of a death.
pub(crate) type DeathWords = BoundedText<{ game_protocol::MAX_DEATH_WORDS_BYTES }>;

/// What harmed who died lately, the last first.
pub(super) type DeathLines = BoundedList<DeathLine, MAX_DEATH_LINES>;

/// How long before a death what harmed its player is said of it (`death_lines_s` of `server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct DeathRecap {
    /// In ticks; 0: nothing of it is.
    pub ticks: u64,
}

/// Default and range of `death_lines_s`.
pub(crate) const DEFAULT_DEATH_LINES_S: u32 = 30;
pub(crate) const DEATH_LINES_S_RANGE: std::ops::RangeInclusive<u32> = 0..=600;

impl DeathRecap {
    pub(crate) fn of_seconds(seconds: u32) -> Self {
        Self {
            ticks: u64::from(seconds) * u64::from(TICK_HZ),
        }
    }
}

impl Default for DeathRecap {
    fn default() -> Self {
        Self::of_seconds(DEFAULT_DEATH_LINES_S)
    }
}

/// On a player that died, until it comes back.
#[derive(Component, Debug, Default)]
pub(crate) struct Dead {
    /// What is said of it; without it, the client's own words.
    pub(super) words: Option<DeathWords>,
    /// What led to it; empty for one who entered dead, and where its player may not see what killed it.
    pub(super) lines: DeathLines,
    pub(super) told: bool,
    asked_back: bool,
}

impl Dead {
    pub(super) fn by(words: Option<&str>, lines: DeathLines) -> Self {
        Self {
            // The loader bounds a key: none is cut.
            words: words.map(BoundedText::truncated),
            lines,
            ..Self::default()
        }
    }

    /// Its client asked to come back: constant work, however many times it asks.
    pub fn ask_back(&mut self) {
        self.asked_back = true;
    }
}

/// The boxes of the living among `players`, each given as where it is, its body and whether it is dead: what no block
/// is put in, nor moved into. Nobody sees the dead, who are in the way of nothing.
pub(crate) fn boxes_of_living<'a>(
    bodies: &Bodies,
    players: impl Iterator<Item = (&'a SimPos, Option<&'a BodyState>, bool)>,
) -> Vec<Aabb> {
    players
        .filter(|(.., dead)| !dead)
        .map(|(at, body, _)| bodies.of(body).aabb(at.0))
        .collect()
}

/// What a player was at ends with it: the screen it had open, and what the others saw it do.
pub(super) fn leave_all(
    died: On<'_, '_, Add<Dead>>,
    mut players: Query<'_, '_, (Option<&mut ScreenSession>, Option<&mut PlayerAction>)>,
) {
    let Ok((session, action)) = players.get_mut(died.entity) else {
        return;
    };
    if let Some(mut session) = session {
        // A container still being read would open on the dead.
        session.set_opening(None);
        if session.current().is_some() {
            session.dismiss();
        }
    }
    if let Some(mut action) = action
        && action.act != Act::Nothing
    {
        action.act = Act::Nothing;
    }
}

/// A dead player, and what coming back changes of it.
type ComingBack = (
    Entity,
    &'static Dead,
    &'static mut PlayerGauges,
    &'static mut SimPos,
    &'static mut PrevSimPos,
    &'static mut SimVel,
    Option<&'static mut MoveAbilities>,
    &'static InRealm,
);

/// Puts each dead player that asked for it at the spawn point of its realm, alive, with what its gauges say one
/// comes back with.
pub(crate) fn come_back(
    rules: Option<Res<'_, GaugeRules>>,
    spawns: Realms<'_, '_, Option<&'static SpawnPoint>>,
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
    mut players: Query<'_, '_, ComingBack>,
    mut commands: Commands<'_, '_>,
) {
    let Some(rules) = rules else {
        return;
    };
    for (entity, dead, mut gauges, mut pos, mut prev, mut vel, abilities, shown) in &mut players {
        if !dead.asked_back {
            continue;
        }
        let Some(spawn) = spawns.get(shown.0).flatten() else {
            continue;
        };
        gauges.come_back(&rules, clock.ticks());
        pos.0 = spawn.0;
        prev.0 = spawn.0;
        vel.0 = SubBlockPos::new(0, 0, 0);
        if let Some(mut abilities) = abilities {
            abilities.inert = false;
        }
        debug!(?entity, "a dead player comes back");
        // Where it is put is what is saved of it, should it leave before it is placed.
        commands
            .entity(entity)
            .remove::<Dead>()
            .insert((Placing::at_spawn(*tick), Teleported));
    }
}
