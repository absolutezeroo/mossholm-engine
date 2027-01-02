//! Player interest management (ADR 0032): which players each client receives.
//!
//! Two layers. `grid` (pure) indexes players by interest cell (a chunk column) and keeps the
//! **candidate** pairs, on cell crossings only: within `R` cells, dropped past `R + h`,
//! unchanged in between (symmetric). `cap` (pure, step IM-10) chooses what each client
//! **receives** among its candidates: at most `max_visible`, the nearest first, with a swap
//! margin (directed: a client may receive a player that does not receive it). This module
//! sets lightyear's manual visibility bit from what the cap reports, every tick in
//! `PostUpdate` before `ReplicationSystems::Send`, so a pair is never sent for one tick it
//! should not be.
//!
//! The realms share the grid, its cap and its bounds (ADR 0109): a cell names its realm, and two cells of
//! two realms are farther apart than any radius. A player that goes to another is placed in the same
//! frame, outside the budget of crossings: what it left would be sent to it for a tick otherwise.
//!
//! Guarded pairs (each by a test): a player is never hidden from its own link (lightyear
//! would despawn its predicted copy); a player that appears is hidden from every link not
//! receiving it, and every player its link does not receive from that link, in the frame it
//! appears (replicon's default is visible); a link admitted into replication (it gained
//! `ReplicationSender`, and with it a fresh, all-visible `ClientVisibility`) gets every pair
//! set again in that frame. Links before `Ready` or refused have no `ReplicationSender`: they
//! receive nothing, unchanged.
//!
//! Bounds (INV-02, INV-30): a crossing costs the cells of the new window edge and the mover's
//! pairs, never the server's population; at most `crossings_per_tick` crossings are handled
//! per tick, the others wait in a queue (one entry per player, its latest cell), keeping the
//! pairs they have. A join costs one pass over the indexed players (to hide the others),
//! bounded by `max_players`. The crossing budget counts crossings, not pairs: a crossing into
//! a crowd changes up to one candidate pair per player of it. Choosing the nearest
//! (`cap::VisibleCap::recompute`, a sort of the observer's candidates) runs for at most
//! `cap_recomputes_per_tick` observers per tick: first those whose candidates changed while
//! full or that lost a target, then every player in turn (players drift nearer and farther
//! without changing their candidates). An observer that receives all its candidates takes its
//! turn for nothing but two lookups: without a crowd past `max_visible`, nothing is sorted.

pub mod cap;
pub mod grid;
pub mod queue;

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_sim::SimPos;
use lightyear::prelude::{ControlledBy, ReplicationSender, ReplicationSystems, VisibilityExt};

use crate::realm::InRealm;
use crate::session::SessionPlayer;
use cap::{SeenChange, VisibleCap};
use grid::{Cell, InterestGrid, PairChange};
use queue::CrossingQueue;

/// Default radius in chunk columns: 128 blocks (Paper's player tracking range).
pub const DEFAULT_RADIUS: u32 = 4;
/// Radius range of `entity_interest_radius`; the drawn terrain also bounds it.
pub const RADIUS_RANGE: RangeInclusive<u32> = 1..=6;
pub const DEFAULT_HYSTERESIS: u32 = 1;
pub const HYSTERESIS_RANGE: RangeInclusive<u32> = 1..=4;
pub const DEFAULT_CROSSINGS_PER_TICK: u32 = 256;
pub const CROSSINGS_PER_TICK_RANGE: RangeInclusive<u32> = 1..=4096;
/// Default visible cap: players a client receives at most (ADR 0032, IM-10).
pub const DEFAULT_MAX_VISIBLE: u32 = 64;
pub const MAX_VISIBLE_RANGE: RangeInclusive<u32> = 1..=1024;
/// Default swap margin in blocks: a received player is replaced only by one nearer by more.
pub const DEFAULT_SWAP_MARGIN: u32 = 8;
pub const SWAP_MARGIN_RANGE: RangeInclusive<u32> = 0..=64;
pub const DEFAULT_CAP_RECOMPUTES_PER_TICK: u32 = 32;
pub const CAP_RECOMPUTES_PER_TICK_RANGE: RangeInclusive<u32> = 1..=4096;

/// The interest settings (`server.ron`, read through `ServerConfig::interest_limits`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerInterestLimits {
    pub radius: u32,
    pub hysteresis: u32,
    pub crossings_per_tick: u32,
    pub max_visible: u32,
    pub swap_margin: u32,
    pub cap_recomputes_per_tick: u32,
}

impl Default for PlayerInterestLimits {
    fn default() -> Self {
        Self {
            radius: DEFAULT_RADIUS,
            hysteresis: DEFAULT_HYSTERESIS,
            crossings_per_tick: DEFAULT_CROSSINGS_PER_TICK,
            max_visible: DEFAULT_MAX_VISIBLE,
            swap_margin: DEFAULT_SWAP_MARGIN,
            cap_recomputes_per_tick: DEFAULT_CAP_RECOMPUTES_PER_TICK,
        }
    }
}

/// The server's interest state: the grid of candidates, the cap, each player's link and feet,
/// and the work waiting for a later tick. One for all the realms: players of two are never near
/// (`Cell::distance`). Player entities are in-memory keys only (never sent nor saved).
#[derive(Resource, Debug)]
pub struct PlayerInterest {
    grid: InterestGrid<Entity>,
    cap: VisibleCap<Entity>,
    limits: Option<PlayerInterestLimits>,
    link_of: HashMap<Entity, Entity>,
    /// Each player's feet column, in blocks (x, z), for the cap's distances.
    feet: HashMap<Entity, (i32, i32)>,
    /// Crossings not handled yet, oldest first.
    crossings: CrossingQueue<Entity>,
    /// Observers to recompute first (their candidates changed while full, or they lost a
    /// target), once each; then `rotation` gives every player its turn.
    urgent: VecDeque<Entity>,
    urgent_set: HashSet<Entity>,
    rotation: VecDeque<Entity>,
    /// Running totals: targets shown and hidden, crossings deferred past the per-tick budget.
    pub shown: u64,
    pub hidden: u64,
    pub deferred: u64,
    /// Running total of the choices of an observer's nearest targets (a sort each).
    pub recomputes: u64,
}

impl Default for PlayerInterest {
    fn default() -> Self {
        let limits = PlayerInterestLimits::default();
        Self {
            grid: InterestGrid::new(limits.radius, limits.hysteresis),
            cap: VisibleCap::new(max_visible(&limits), limits.swap_margin),
            limits: None,
            link_of: HashMap::new(),
            feet: HashMap::new(),
            crossings: CrossingQueue::default(),
            urgent: VecDeque::new(),
            urgent_set: HashSet::new(),
            rotation: VecDeque::new(),
            shown: 0,
            hidden: 0,
            deferred: 0,
            recomputes: 0,
        }
    }
}

impl PlayerInterest {
    /// Whether `observer`'s client receives `target`.
    pub fn sees(&self, observer: Entity, target: Entity) -> bool {
        self.cap.sees(observer, target)
    }

    /// The players `observer`'s client receives, in no order.
    pub(crate) fn seen_by(&self, observer: Entity) -> impl Iterator<Item = Entity> + '_ {
        self.cap.seen_by(observer)
    }

    /// Each of `players` sees the others, as if they had come near one another.
    #[cfg(test)]
    pub(crate) fn meet(&mut self, players: &[Entity]) {
        for (at, &a) in players.iter().enumerate() {
            for &b in &players[at + 1..] {
                let (mut seen, mut full) = (Vec::new(), Vec::new());
                self.cap.candidate_gained(a, b, &mut seen, &mut full);
            }
        }
    }

    /// Candidate pairs (within the radius, each pair once).
    pub fn visible_pairs(&self) -> usize {
        self.grid.pair_count()
    }

    /// Players received over all clients (`received / players` is the average per client).
    pub fn received(&self) -> usize {
        self.cap.received()
    }

    /// How many players `player`'s client receives.
    pub fn visible_count(&self, player: Entity) -> usize {
        self.cap.count(player)
    }

    /// Players whose crossing waits for a later tick.
    pub fn queued(&self) -> usize {
        self.crossings.waiting()
    }

    /// Entries in the crossing queue: at most one per waiting player plus one per player
    /// gone since it was queued.
    pub fn queue_len(&self) -> usize {
        self.crossings.len()
    }

    fn mark_urgent(&mut self, observer: Entity) {
        if self.urgent_set.insert(observer) {
            self.urgent.push_back(observer);
        }
    }

    /// Feeds the grid's candidate changes to the cap and applies what the clients receive.
    fn follow(&mut self, changes: &[PairChange<Entity>], commands: &mut Commands<'_, '_>) {
        let mut seen = Vec::new();
        let mut waiting = Vec::new();
        for change in changes {
            if change.visible {
                self.cap
                    .candidate_gained(change.a, change.b, &mut seen, &mut waiting);
            } else {
                self.cap
                    .candidate_lost(change.a, change.b, &mut seen, &mut waiting);
            }
        }
        for observer in waiting {
            self.mark_urgent(observer);
        }
        self.apply(&seen, commands);
    }

    /// Recomputes `observer`'s nearest targets among its candidates, unless it receives them
    /// all (what it receives is always among them): there is nothing to choose then.
    fn recompute(&mut self, observer: Entity, commands: &mut Commands<'_, '_>) {
        if self.cap.count(observer) == self.grid.visible_count(observer) {
            return;
        }
        let Some(&(x, z)) = self.feet.get(&observer) else {
            return;
        };
        let candidates: Vec<(Entity, u32)> = self
            .grid
            .visible_to(observer)
            .into_iter()
            .filter_map(|target| {
                let &(tx, tz) = self.feet.get(&target)?;
                Some((target, x.abs_diff(tx).max(z.abs_diff(tz))))
            })
            .collect();
        self.recomputes = self.recomputes.saturating_add(1);
        let mut seen = Vec::new();
        self.cap.recompute(observer, &candidates, &mut seen);
        self.apply(&seen, commands);
    }

    /// Sets lightyear's visibility of each target for its observer's link.
    fn apply(&mut self, seen: &[SeenChange<Entity>], commands: &mut Commands<'_, '_>) {
        for change in seen {
            let Some(&link) = self.link_of.get(&change.observer) else {
                continue;
            };
            if change.visible {
                self.shown += 1;
                commands.gain_visibility(change.target, link);
            } else {
                self.hidden += 1;
                commands.lose_visibility(change.target, link);
            }
        }
    }
}

fn max_visible(limits: &PlayerInterestLimits) -> usize {
    usize::try_from(limits.max_visible).unwrap_or(usize::MAX)
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<PlayerInterestLimits>()
        .init_resource::<PlayerInterest>()
        .add_systems(
            PostUpdate,
            update_player_interest.before(ReplicationSystems::Send),
        );
}

/// The interest cell of a player's feet.
fn cell_of(pos: &SimPos, realm: InRealm) -> Cell {
    Cell::of(realm.0, pos.0.block().chunk())
}

fn update_player_interest(
    mut interest: ResMut<'_, PlayerInterest>,
    limits: Res<'_, PlayerInterestLimits>,
    players: Query<'_, '_, (Entity, &SimPos, &ControlledBy, &InRealm), With<SessionPlayer>>,
    mut removed: RemovedComponents<'_, '_, SessionPlayer>,
    admitted: Query<'_, '_, Entity, Added<ReplicationSender>>,
    mut commands: Commands<'_, '_>,
) {
    let interest = &mut *interest;
    let mut changes = Vec::new();
    // Settings changed (set at start-up): start again from empty; every player is placed
    // again below as a join, which sets every pair.
    if interest.limits != Some(*limits) {
        interest.grid = InterestGrid::new(limits.radius, limits.hysteresis);
        interest.cap = VisibleCap::new(max_visible(&limits), limits.swap_margin);
        interest.limits = Some(*limits);
        interest.crossings.clear();
        interest.urgent.clear();
        interest.urgent_set.clear();
        interest.rotation.clear();
    }
    // Players gone: forget them. Their entity is despawned (replicon tells every client) or
    // no longer a player; the clients that received them have room for another.
    for player in removed.read() {
        changes.clear();
        interest.grid.remove(player, &mut changes);
        let mut freed = Vec::new();
        interest.cap.remove(player, &mut freed);
        for observer in freed {
            interest.mark_urgent(observer);
        }
        interest.link_of.remove(&player);
        interest.feet.remove(&player);
        interest.crossings.forget(player);
    }
    // New players are placed now (a pair must not be sent for one tick); a player whose cell
    // changed is queued with its latest cell.
    let (mut joined, mut passed) = (Vec::new(), Vec::new());
    for (player, pos, owner, &realm) in &players {
        let cell = cell_of(pos, realm);
        let block = pos.0.block();
        interest.link_of.insert(player, owner.owner);
        interest.feet.insert(player, (block.x, block.z));
        match interest.grid.cell_of(player) {
            None => joined.push((player, cell)),
            Some(indexed) if indexed.realm != cell.realm => passed.push((player, cell)),
            Some(indexed) => interest.crossings.note(player, cell, indexed),
        }
    }
    // To another realm: now too, for none of those it was among may be sent where it is there.
    for (player, cell) in passed {
        changes.clear();
        interest.crossings.forget(player);
        interest.grid.place(player, cell, &mut changes);
        interest.follow(&changes, &mut commands);
        interest.recompute(player, &mut commands);
    }
    for (player, cell) in joined {
        changes.clear();
        interest.grid.place(player, cell, &mut changes);
        interest.follow(&changes, &mut commands);
        // Its own choice at once (the candidates it took first-come are not the nearest).
        interest.recompute(player, &mut commands);
        interest.rotation.push_back(player);
        // Replicon shows every pair by default: hide each pair the cap does not show, both
        // ways (the pairs it shows were just written).
        let Some(&link) = interest.link_of.get(&player) else {
            continue;
        };
        let others: Vec<(Entity, Entity)> = interest
            .link_of
            .iter()
            .filter(|&(&other, _)| other != player && interest.grid.cell_of(other).is_some())
            .map(|(&other, &other_link)| (other, other_link))
            .collect();
        for (other, other_link) in others {
            if !interest.cap.sees(other, player) {
                commands.lose_visibility(player, other_link);
            }
            if !interest.cap.sees(player, other) {
                commands.lose_visibility(other, link);
            }
        }
    }
    // Crossings, within the budget; the rest keep their pairs until their turn.
    let budget = usize::try_from(limits.crossings_per_tick).unwrap_or(usize::MAX);
    let mut handled = 0;
    while handled < budget {
        let grid = &interest.grid;
        let Some((player, cell)) = interest.crossings.next(|p| grid.cell_of(p)) else {
            break;
        };
        handled += 1;
        changes.clear();
        interest.grid.place(player, cell, &mut changes);
        interest.follow(&changes, &mut commands);
    }
    interest.deferred += interest.crossings.waiting() as u64;
    // Nearest-first choices: urgent observers first, then every player in turn.
    let mut budget = usize::try_from(limits.cap_recomputes_per_tick).unwrap_or(usize::MAX);
    while budget > 0 {
        let Some(observer) = interest.urgent.pop_front() else {
            break;
        };
        interest.urgent_set.remove(&observer);
        if interest.grid.cell_of(observer).is_some() {
            interest.recompute(observer, &mut commands);
            budget -= 1;
        }
    }
    let mut turns = interest.rotation.len();
    while budget > 0 && turns > 0 {
        turns -= 1;
        let Some(observer) = interest.rotation.pop_front() else {
            break;
        };
        // A player gone leaves the rotation here.
        if interest.grid.cell_of(observer).is_none() {
            continue;
        }
        interest.rotation.push_back(observer);
        interest.recompute(observer, &mut commands);
        budget -= 1;
    }
    // A link admitted into replication starts with every entity visible: set each pair of
    // its player again (never its own player).
    if !admitted.is_empty() {
        let player_of: HashMap<Entity, Entity> =
            interest.link_of.iter().map(|(&p, &l)| (l, p)).collect();
        let indexed: Vec<Entity> = interest.link_of.keys().copied().collect();
        for link in &admitted {
            let Some(&player) = player_of.get(&link) else {
                continue;
            };
            for &other in &indexed {
                if other == player || interest.grid.cell_of(other).is_none() {
                    continue;
                }
                if interest.cap.sees(player, other) {
                    commands.gain_visibility(other, link);
                } else {
                    commands.lose_visibility(other, link);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
