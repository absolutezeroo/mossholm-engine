//! What waits for each player (ADR 0109): the items they left in a realm that ended, which its file did not have destroyed.
//!
//! The writer puts them aside as the realm ends (`game_persistence`, `EndingStep::waits`), and everything that says which there are goes
//! through its queue, in order: each player's are read once as they come in the game ([`Request::Waiting`]), and what is put aside
//! later is added as the writer tells of it. So none is ever there twice, and nobody takes one before they were read.
//!
//! [`Waiting`] has them, by slot. They are taken with `/held`, by a script, or come back by themselves where the realm's file said so
//! ([`give_back`]); those nobody took in time go ([`expire`]), for a player who is away when they come back.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use bevy::prelude::*;
use game_persistence::{Outcome, Reply, Request, RequestId, WaitingStack};
use game_protocol::PlayerId;
use game_sim::{TICK_HZ, Tick};

use crate::gauges::Dead;
use crate::inventory::{HeldStack, Inventory, ItemSystem};
use crate::joining::{KeptMode, OwnSlots};
use crate::schedule::{ServerSet, running};
use crate::session::SessionPlayer;
use crate::world::{WorldClock, WorldDatabase};

/// How often what comes back by itself is given, and what nobody took in time goes.
const EVERY: u32 = TICK_HZ;
/// The most stacks given or gone for one player at once.
const AT_ONCE: usize = 64;
/// The most stacks listed of those that wait for one player: what scripts read, each time one asks.
const LISTED: usize = 256;

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<WaitingReads>()
        .add_observer(read_for_who_comes)
        .add_systems(
            Update,
            (ask, arrive, expire, give_back, tell_taken)
                .chain()
                .in_set(ServerSet::Join)
                .after(crate::session::place_players)
                .run_if(running),
        );
}

/// On a player: what waits for them.
#[derive(Component, Default, Debug)]
pub(crate) struct Waiting {
    /// They were read: until then nothing is known of them, and none is taken.
    known: bool,
    stacks: Inventory,
    about: BTreeMap<u16, About>,
    /// What comes back by itself is tried from this slot on, each turn further.
    next: u16,
    /// What [`Self::listed`] made, until one comes or goes.
    listed: Option<Arc<[Listed]>>,
    /// What went to its slots and is not told yet: by realm and item, how many.
    taken: BTreeMap<(Arc<str>, String), u32>,
}

/// A stack that waits, as it is listed.
#[derive(Debug)]
pub(crate) struct Listed {
    pub slot: u16,
    pub item: String,
    pub count: u16,
    pub wear: u16,
    pub about: About,
}

/// Where a stack was left, and what becomes of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct About {
    /// The realm, `pack:name`.
    pub realm: Arc<str>,
    /// Until when, by the world's clock.
    pub until: u64,
    /// It comes back by itself.
    given: bool,
}

impl About {
    /// Whether it comes back by itself, once there is room.
    pub(crate) const fn returns(&self) -> bool {
        self.given
    }
}

/// Something more waits for `player`, left in `realm`.
#[derive(Event, Clone, Debug)]
pub(crate) struct WaitingAdded {
    pub player: Entity,
    pub realm: Arc<str>,
}

/// What `player` left in `realm` is in its slots, whoever gave it: the item and how many there were.
#[derive(Event, Clone, Debug)]
pub(crate) struct WaitingTaken {
    pub player: Entity,
    pub realm: Arc<str>,
    pub item: String,
    pub count: u32,
}

/// What `player` left in `realm` waited as long as it may: the item and how many there were.
#[derive(Event, Clone, Debug)]
pub(crate) struct WaitingExpired {
    pub player: Entity,
    pub realm: Arc<str>,
    pub item: String,
    pub count: u16,
}

impl Waiting {
    /// Each stack with its slot, in the order they were left; none before they were read.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u16, &HeldStack, &About)> {
        (self.about.iter())
            .filter(|_| self.known)
            .filter_map(|(&slot, about)| Some((slot, self.stacks.get(slot)?, about)))
    }

    /// The first [`LISTED`] of them: made once, however often they are asked for.
    pub(crate) fn listed(&mut self) -> Arc<[Listed]> {
        if let Some(listed) = &self.listed {
            return Arc::clone(listed);
        }
        let first = self.iter().take(LISTED);
        let listed: Arc<[Listed]> = first
            .map(|(slot, stack, about)| Listed {
                slot,
                item: stack.name.clone(),
                count: stack.quantity.get(),
                wear: stack.wear,
                about: about.clone(),
            })
            .collect();
        self.listed = Some(Arc::clone(&listed));
        listed
    }

    fn add(&mut self, waiting: WaitingStack) -> Arc<str> {
        self.listed = None;
        let WaitingStack {
            stack,
            realm,
            until,
            given,
        } = waiting;
        let realm: Arc<str> = realm.into();
        let about = About {
            realm: Arc::clone(&realm),
            until,
            given,
        };
        self.about.insert(stack.slot, about);
        self.stacks.with_stored(stack);
        realm
    }

    /// The stack in `slot` goes to `player`, as much of it as they have room for: how many items, and why none.
    pub(crate) fn take(
        &mut self,
        (player, slot): (Entity, u16),
        items: &mut ItemSystem<'_, '_>,
    ) -> Result<u16, &'static str> {
        let about = self.about.get(&slot).filter(|_| self.known);
        let realm = Arc::clone(&about.ok_or("nothing waits there")?.realm);
        let item = (self.stacks.get(slot)).map(|stack| stack.name.clone());
        let taken = items.take_waiting(player, &mut self.stacks, slot);
        self.listed = None;
        if let (Ok(count @ 1..), Some(item)) = (taken, item) {
            *self.taken.entry((realm, item)).or_default() += u32::from(count);
        }
        if self.stacks.get(slot).is_none() {
            self.about.remove(&slot);
        }
        taken
    }
}

/// What the writer is asked of them and what it told, in its order.
#[derive(Resource, Default, Debug)]
pub(crate) struct WaitingReads {
    wanted: BTreeSet<PlayerId>,
    /// The last request for each player: a player who left and came back has another, which the answer to the first is not.
    asked: BTreeMap<PlayerId, RequestId>,
    told: VecDeque<Told>,
}

#[derive(Debug)]
enum Told {
    /// All there are.
    All(PlayerId, Vec<WaitingStack>),
    /// Put aside since.
    More(PlayerId, WaitingStack),
}

impl WaitingReads {
    /// Takes `reply` if it answers one of its requests; and notes what a realm that ends left, whose answer is for others too.
    pub(crate) fn on_reply(&mut self, reply: &Reply) -> bool {
        if let Ok(Outcome::RealmEnding(step)) = &reply.result {
            let more = step.waits.iter().cloned();
            (self.told).extend(more.map(|(player, stack)| Told::More(player, stack)));
            return false;
        }
        let mut asked = self.asked.iter();
        let Some((&player, _)) = asked.find(|(_, asked)| **asked == reply.id) else {
            // Of one who came again since: nobody waits for it.
            return matches!(reply.result, Ok(Outcome::Waiting { .. }));
        };
        self.asked.remove(&player);
        match &reply.result {
            Ok(Outcome::Waiting { player, stacks }) => {
                self.told.push_back(Told::All(*player, stacks.clone()));
            }
            Ok(_) => {}
            Err(error) => {
                let player_id = player.get();
                warn!(player_id, %error, "what waits for a player cannot be read: it stays where it is");
            }
        }
        true
    }
}

fn read_for_who_comes(
    came: On<'_, '_, Add<SessionPlayer>>,
    players: Query<'_, '_, &SessionPlayer>,
    mut reads: ResMut<'_, WaitingReads>,
    mut commands: Commands<'_, '_>,
) {
    if let Ok(whose) = players.get(came.entity) {
        reads.wanted.insert(whose.player);
        commands.entity(came.entity).insert(Waiting::default());
    }
}

/// Asks for those of each player who came in. While the writer is behind, at a later tick.
fn ask(mut reads: ResMut<'_, WaitingReads>, database: Option<ResMut<'_, WorldDatabase>>) {
    let Some(mut database) = database.filter(|_| !reads.wanted.is_empty()) else {
        return;
    };
    while let Some(player) = reads.wanted.first().copied() {
        let Ok(id) = database.0.try_send(Request::Waiting(player)) else {
            return;
        };
        reads.wanted.pop_first();
        reads.asked.insert(player, id);
    }
}

/// What the writer told goes to the players it is of. One who is not there reads it as they come.
fn arrive(
    mut reads: ResMut<'_, WaitingReads>,
    mut players: Query<'_, '_, (Entity, &SessionPlayer, &mut Waiting)>,
    mut commands: Commands<'_, '_>,
) {
    if reads.told.is_empty() {
        return;
    }
    let of: BTreeMap<PlayerId, Entity> = (players.iter())
        .map(|(entity, whose, _)| (whose.player, entity))
        .collect();
    let mut added: BTreeSet<(Entity, Arc<str>)> = BTreeSet::new();
    for told in std::mem::take(&mut reads.told) {
        let (Told::All(player, _) | Told::More(player, _)) = &told;
        let found = of
            .get(player)
            .and_then(|&entity| players.get_mut(entity).ok());
        let Some((entity, _, mut waits)) = found else {
            continue;
        };
        match told {
            Told::All(_, stacks) => {
                *waits = Waiting {
                    known: true,
                    ..Waiting::default()
                };
                added.extend((stacks.into_iter()).map(|stack| (entity, waits.add(stack))));
            }
            // Before all were read: it is among them.
            Told::More(..) if !waits.known => {}
            Told::More(_, stack) => {
                added.insert((entity, waits.add(stack)));
            }
        }
    }
    for (player, realm) in added {
        commands.trigger(WaitingAdded { player, realm });
    }
}

/// What nobody took in time goes, a few stacks at a time.
fn expire(
    mut players: Query<'_, '_, (Entity, &SessionPlayer, &mut Waiting)>,
    (tick, clock): (Res<'_, Tick>, Option<Res<'_, WorldClock>>),
    mut items: ItemSystem<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    let Some(clock) = clock.filter(|_| tick.0.is_multiple_of(EVERY)) else {
        return;
    };
    for (player, whose, mut waits) in &mut players {
        let late: Vec<u16> = (waits.iter())
            .filter(|(_, _, about)| about.until <= clock.ticks())
            .map(|(slot, ..)| slot)
            .take(AT_ONCE)
            .collect();
        for slot in late {
            waits.listed = None;
            let Waiting { stacks, about, .. } = &mut *waits;
            let gone = (stacks.get(slot)).map(|gone| (gone.name.clone(), gone.quantity.get()));
            if !items.drop_waiting(whose.player, stacks, slot) {
                return;
            }
            if let (Some((item, count)), Some(About { realm, .. })) = (gone, about.remove(&slot)) {
                let player_id = whose.player.get();
                info!(player_id, item, count, %realm, "nobody took what waited: it is gone");
                commands.trigger(WaitingExpired {
                    player,
                    realm,
                    item,
                    count,
                });
            }
        }
    }
}

/// What comes back by itself does, as far as there is room, to who holds the slots of their own: not where a realm lends others.
fn give_back(
    mut players: Query<'_, '_, (Entity, &mut Waiting, &KeptMode), Without<Dead>>,
    own: OwnSlots<'_>,
    tick: Res<'_, Tick>,
    mut items: ItemSystem<'_, '_>,
) {
    if !tick.0.is_multiple_of(EVERY) {
        return;
    }
    for (player, mut waits, kept) in &mut players {
        if waits.about.is_empty() || !own.has(kept) {
            continue;
        }
        let given = |waits: &Waiting, from: u16| -> Vec<u16> {
            (waits.iter())
                .filter(|(slot, _, about)| about.given && *slot >= from)
                .map(|(slot, ..)| slot)
                .take(AT_ONCE)
                .collect()
        };
        let turn = given(&waits, waits.next);
        waits.next = turn.last().map_or(0, |last| last.saturating_add(1));
        for slot in turn {
            // Without room for it, or while nothing is saved, it waits for another turn.
            let _ = waits.take((player, slot), &mut items);
        }
    }
}

/// Tells what was taken since, by whichever way.
fn tell_taken(mut players: Query<'_, '_, (Entity, &mut Waiting)>, mut commands: Commands<'_, '_>) {
    for (player, mut waits) in &mut players {
        if waits.taken.is_empty() {
            continue;
        }
        for ((realm, item), count) in std::mem::take(&mut waits.taken) {
            commands.trigger(WaitingTaken {
                player,
                realm,
                item,
                count,
            });
        }
    }
}

#[cfg(test)]
mod tests;
