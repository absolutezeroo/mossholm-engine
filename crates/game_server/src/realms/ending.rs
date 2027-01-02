//! Realms made on demand, and their end (ADR 0109). One lasts for a while once nobody is in it, or ends as soon as it is empty when a
//! script asks for it ([`WorldRealms::end`]): whoever is in it is then sent back where they came from (`crate::passage`), and nobody
//! else comes.
//!
//! The world's database says when each ends and takes it out, a few rows in each request (`game_persistence::Request::EndRealms`): here
//! it is told of those that are left, in the order they were and before any is opened, and asked for the next step, at most one in a
//! tick and one a minute while none ends. What it costs follows the realms that end, never those there are (INV-30). A realm that is open
//! has no end there, so that none goes under somebody's feet.

use std::collections::VecDeque;

use bevy::prelude::*;
use game_content::realms::{OnEnd, RealmEnd};
use game_persistence::{
    Brought, DbError, EndingStep, LeftRealms, NamedRealm, RealmEnds, RealmId, Reply, Request,
    RequestId, SendError,
};
use game_protocol::PlayerId;
use game_sim::{TICK_HZ, Tick};

use super::{MadeFor, RealmLimits, RealmName, RealmRefused, RealmState, Stage, WorldRealms};
use crate::protected::AllAreas;
use crate::world::{ChunkSaves, WorldClock, WorldDatabase, ticks_since};

/// How long until the writer is asked again whether a realm ends, when none did or it could not say.
const LOOKS_EVERY: u32 = 60 * TICK_HZ;
const DAY_TICKS: u64 = 24 * 60 * 60 * TICK_HZ as u64;
/// What [`RealmLimits::made_per_hour`] counts over.
const HOUR: u32 = 60 * 60 * TICK_HZ;

/// A realm made on demand is no more: nothing of it is left in the world.
#[derive(Event, Clone, Debug)]
pub(crate) struct RealmEnded(pub NamedRealm);

/// One that was made on demand.
#[derive(Debug)]
struct Making {
    at: Tick,
    pack: String,
    /// The player who had it made, by a block.
    by: Option<PlayerId>,
}

/// What the writer is told of the realms that end, and asked.
#[derive(Debug, Default)]
pub(super) struct Endings {
    /// Whether it was told of those the last run left open.
    begun: bool,
    /// Those it was not told of yet: nobody is in them any more, and whether they end at once.
    left: VecDeque<(LeftRealms, bool)>,
    asked: Option<RequestId>,
    /// The ticks before it is asked again.
    pub(super) wait: u32,
    /// One began to end since it was asked: no need to wait.
    soon: bool,
    ended: Vec<NamedRealm>,
    /// Those made and those ended, since the start.
    count: [u64; 2],
    /// Those made of late.
    made: VecDeque<Making>,
}

/// As the database keeps it.
pub(super) fn kept_end(end: RealmEnd) -> RealmEnds {
    let ticks = |days: u16| u64::from(days) * DAY_TICKS;
    RealmEnds {
        lasts: u64::from(end.after_s) * u64::from(TICK_HZ),
        brought: match end.brought {
            OnEnd::Destroy => Brought::Destroyed,
            OnEnd::Hold { days } => Brought::Held { ticks: ticks(days) },
            OnEnd::WayBack { days } => Brought::GivenBack { ticks: ticks(days) },
        },
    }
}

fn pack_of(name: &str) -> &str {
    name.split_once(':').map_or(name, |(pack, _)| pack)
}

impl WorldRealms {
    /// [`Self::wants`], for a script of its pack that has the realm `of` opened, and made if there is none, and says who may enter it: `members` from now on, or as it was.
    pub(crate) fn open_for(
        &mut self,
        of: &RealmName,
        members: Option<Vec<PlayerId>>,
        limits: &RealmLimits,
        now: Tick,
    ) -> Result<RealmState, RealmRefused> {
        let state = self.wants((of, MadeFor::Pack), limits, now);
        // Kept while it is tried again: one that opened without its list would be anybody's.
        if let Some(known) = self.known.get_mut(of).filter(|known| !known.ending)
            && let Some(mut members) = members
        {
            members.sort_unstable();
            members.dedup();
            known.members = Some(members);
        }
        state
    }

    /// Whether `player` may come in the realm `number`, which is open.
    pub(crate) fn lets(&self, number: RealmId, player: PlayerId) -> bool {
        let mut known = self.known.values();
        let of = known.find_map(|known| match &known.stage {
            Stage::Open(open) if open.number == number => {
                Some(known.members.as_ref().unwrap_or(&open.members))
            }
            _ => None,
        });
        of.is_none_or(|members| members.is_empty() || members.contains(&player))
    }

    /// The realm `of`, made on demand, ends as soon as nobody is in it, whoever is there being sent back. `false` for one that is kept.
    pub(crate) fn end(&mut self, of: &RealmName) -> bool {
        let on_demand = (self.described.get(&of.name)).is_some_and(|of| of.ends.is_some());
        if !on_demand || of.key.is_empty() {
            return false;
        }
        if let Some(known) = self.known.get_mut(of)
            && !matches!(known.stage, Stage::Wanted | Stage::Refused { .. })
        {
            known.ending = true;
            return true;
        }
        // It is not open, and does not open to end.
        self.known.remove(of);
        self.endings.ends(of);
        true
    }

    /// Whether any does.
    pub(crate) fn any_ends(&self) -> bool {
        self.known.values().any(|known| known.ending)
    }

    /// Whether the realm `number`, which is open, ends as soon as nobody is in it.
    pub(crate) fn is_ending(&self, number: RealmId) -> bool {
        let is_it = |stage: &Stage| matches!(stage, Stage::Open(open) if open.number == number);
        (self.known.values()).any(|known| known.ending && is_it(&known.stage))
    }

    /// One more of the file `name` was made, at this tick.
    pub(super) fn is_made(&mut self, name: &str, makes: MadeFor) {
        self.endings.count[0] += 1;
        self.endings.made.push_back(Making {
            at: self.now,
            pack: pack_of(name).to_owned(),
            by: makes.player(),
        });
    }

    /// How many were made on demand, and how many ended, since the start.
    pub(crate) const fn made_and_ended(&self) -> [u64; 2] {
        self.endings.count
    }

    /// Takes `reply` if it is about a realm that ends.
    pub(super) fn on_ending(&mut self, reply: &Reply) -> bool {
        if self.endings.asked != Some(reply.id) {
            return false;
        }
        self.endings.asked = None;
        self.endings.wait = LOOKS_EVERY;
        match &reply.result {
            Ok(game_persistence::Outcome::RealmEnding(EndingStep { realm, ended, .. })) => {
                if let Some(realm) = realm {
                    self.endings.wait = 0;
                    self.endings.ended.extend(ended.then(|| realm.clone()));
                }
            }
            Ok(other) => error!(?other, "the world database answered no step of an end"),
            Err(DbError::JournalHalted) => {}
            Err(error) => error!(%error, "a realm does not end: it is tried again"),
        }
        true
    }
}

impl Endings {
    /// The realm `number` is open no more: its time is counted from now on, or it ends `at_once`.
    pub(super) fn is_left(&mut self, number: RealmId, at_once: bool) {
        self.left.push_back((LeftRealms::One(number), at_once));
    }

    /// The realm `of`, which is not open, ends now if there is one.
    pub(super) fn ends(&mut self, of: &RealmName) {
        let (name, key) = (of.name.clone(), of.key.clone());
        self.left.push_back((LeftRealms::Named { name, key }, true));
    }

    /// Tells the writer of the realms that were left since; `false` while it is behind, and until then none may be opened: one that is
    /// told to be left after it opened would end with somebody in it.
    pub(super) fn tell(&mut self, database: &mut WorldDatabase, now: u64) -> bool {
        if !self.begun {
            self.left.push_front((LeftRealms::Open, false));
            self.begun = true;
        }
        while let Some((which, at_once)) = self.left.pop_front() {
            let told = database.0.try_send(Request::LeaveRealms {
                which: which.clone(),
                now,
                at_once,
            });
            match told {
                // It begins to end there and then: the rest of it follows.
                Ok(_) if at_once => self.soon = true,
                Ok(_) => {}
                Err(SendError::Full(_)) => {
                    self.left.push_front((which, at_once));
                    return false;
                }
                // Nothing is saved any more: the next start counts from then.
                Err(SendError::Closed(_)) => {}
            }
        }
        true
    }

    /// Whether the realm `of` may be made at the tick `now` for who `makes` it: few enough were within the hour, for that player too.
    pub(super) fn lets_make(
        &mut self,
        of: &RealmName,
        makes: MadeFor,
        limits: &RealmLimits,
        now: Tick,
    ) -> bool {
        while (self.made.front()).is_some_and(|made| ticks_since(now, made.at) >= HOUR) {
            self.made.pop_front();
        }
        let of_pack = (self.made.iter()).filter(|made| made.pack == pack_of(&of.name));
        let by = makes.player();
        let of_player = (self.made.iter()).filter(|made| by.is_some() && made.by == by);
        self.made.len() < limits.made_per_hour
            && of_pack.count() < limits.made_per_hour_by_pack
            && (by.is_none() || of_player.count() < limits.made_per_hour_by_player)
    }
}

/// Asks the writer for the next step of a realm that ends, and tells of those that did.
pub(super) fn end_realms(
    realms: Option<ResMut<'_, WorldRealms>>,
    (database, clock): (
        Option<ResMut<'_, WorldDatabase>>,
        Option<Res<'_, WorldClock>>,
    ),
    saves: Res<'_, ChunkSaves>,
    mut areas: Option<ResMut<'_, AllAreas>>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(mut realms), Some(mut database), Some(clock)) = (realms, database, clock) else {
        return;
    };
    let endings = &mut realms.endings;
    for realm in std::mem::take(&mut endings.ended) {
        let number = realm.id.get();
        info!(
            realm = realm.name,
            key = realm.key,
            number,
            "a realm ended: nothing of it is left"
        );
        endings.count[1] += 1;
        if let Some(areas) = &mut areas {
            areas.forget(realm.id);
        }
        commands.trigger(RealmEnded(realm));
    }
    if endings.asked.is_some() || saves.halted() {
        return;
    }
    if endings.wait > 0 && !endings.soon {
        endings.wait -= 1;
        return;
    }
    let now = clock.ticks();
    if endings.tell(&mut database, now)
        && let Ok(id) = database.0.try_send(Request::EndRealms { now })
    {
        endings.asked = Some(id);
        endings.soon = false;
    }
}
