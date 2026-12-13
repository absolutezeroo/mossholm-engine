//! Player interest management (ADR 0032): which players each client receives.
//!
//! The server indexes players by interest cell (a chunk column) and decides, on cell
//! crossings only, which pairs of players see each other: visible within `R` cells, hidden
//! past `R + h`, unchanged in between. `grid` is the pure index (no Bevy); this module sets
//! lightyear's manual visibility bit from the changes it returns, every tick in `PostUpdate`
//! before `ReplicationSystems::Send`, so a pair is never sent for one tick it should not be.
//!
//! Guarded pairs (each by a test): a player is never hidden from its own link (lightyear
//! would despawn its predicted copy); a player that appears is hidden from every far link,
//! and every far player from its link, in the frame it appears (replicon's default is
//! visible); a link admitted into replication (it gained `ReplicationSender`, and with it a
//! fresh, all-visible `ClientVisibility`) gets every pair set again in that frame. Links
//! before `Ready` or refused have no `ReplicationSender`: they receive nothing, unchanged.
//!
//! Bounds (INV-02, INV-30): a crossing costs the cells of the new window edge and the mover's
//! pairs, never the server's population; at most `crossings_per_tick` crossings are handled
//! per tick, the others wait in a queue (one entry per player, its latest cell), keeping the
//! pairs they have. A join costs one pass over the indexed players (to hide the far ones),
//! bounded by `max_players`. The budget counts crossings, not pairs: a crossing into a crowd
//! changes up to one pair per player of it, so the worst tick is about budget × players pair
//! changes (two visibility writes each); the crowd layers of ADR 0032 (§7) come next.

pub mod grid;
pub mod queue;

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_sim::SimPos;
use lightyear::prelude::{ControlledBy, ReplicationSender, ReplicationSystems, VisibilityExt};

use crate::session::SessionPlayer;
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

/// The interest settings (`server.ron`, read through `ServerConfig::interest_limits`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerInterestLimits {
    pub radius: u32,
    pub hysteresis: u32,
    pub crossings_per_tick: u32,
}

impl Default for PlayerInterestLimits {
    fn default() -> Self {
        Self {
            radius: DEFAULT_RADIUS,
            hysteresis: DEFAULT_HYSTERESIS,
            crossings_per_tick: DEFAULT_CROSSINGS_PER_TICK,
        }
    }
}

/// The server's interest state: the grid of players, each player's link, and the crossings
/// waiting for a later tick. Player entities are in-memory keys only (never sent nor saved).
#[derive(Resource, Debug)]
pub struct PlayerInterest {
    grid: InterestGrid<Entity>,
    limits: Option<PlayerInterestLimits>,
    link_of: HashMap<Entity, Entity>,
    /// Crossings not handled yet, oldest first.
    crossings: CrossingQueue<Entity>,
    /// Running totals: pairs shown and hidden, crossings deferred past the per-tick budget.
    pub shown: u64,
    pub hidden: u64,
    pub deferred: u64,
}

impl Default for PlayerInterest {
    fn default() -> Self {
        Self {
            grid: InterestGrid::new(DEFAULT_RADIUS, DEFAULT_HYSTERESIS),
            limits: None,
            link_of: HashMap::new(),
            crossings: CrossingQueue::default(),
            shown: 0,
            hidden: 0,
            deferred: 0,
        }
    }
}

impl PlayerInterest {
    /// Whether players `a` and `b` currently see each other.
    pub fn sees(&self, a: Entity, b: Entity) -> bool {
        self.grid.is_visible(a, b)
    }

    /// Pairs of players that see each other now (each pair once).
    pub fn visible_pairs(&self) -> usize {
        self.grid.pair_count()
    }

    /// How many players `player` currently sees.
    pub fn visible_count(&self, player: Entity) -> usize {
        self.grid.visible_count(player)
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
fn cell_of(pos: &SimPos) -> Cell {
    Cell::of(pos.0.block().chunk())
}

/// Sets lightyear's visibility of `change`'s two players for each other's link.
fn apply(
    commands: &mut Commands<'_, '_>,
    link_of: &HashMap<Entity, Entity>,
    change: PairChange<Entity>,
) {
    let (Some(&link_a), Some(&link_b)) = (link_of.get(&change.a), link_of.get(&change.b)) else {
        return;
    };
    if change.visible {
        commands.gain_visibility(change.a, link_b);
        commands.gain_visibility(change.b, link_a);
    } else {
        commands.lose_visibility(change.a, link_b);
        commands.lose_visibility(change.b, link_a);
    }
}

fn update_player_interest(
    mut interest: ResMut<'_, PlayerInterest>,
    limits: Res<'_, PlayerInterestLimits>,
    players: Query<'_, '_, (Entity, &SimPos, &ControlledBy), With<SessionPlayer>>,
    mut removed: RemovedComponents<'_, '_, SessionPlayer>,
    admitted: Query<'_, '_, Entity, Added<ReplicationSender>>,
    mut commands: Commands<'_, '_>,
) {
    let interest = &mut *interest;
    let mut changes = Vec::new();
    // Settings changed (set at start-up): start again from an empty grid; every player is
    // placed again below as a join, which sets every pair.
    if interest.limits != Some(*limits) {
        interest.grid = InterestGrid::new(limits.radius, limits.hysteresis);
        interest.limits = Some(*limits);
        interest.crossings.clear();
    }
    // Players gone: forget them. Their entity is despawned (replicon tells every client) or
    // no longer a player; pairs of the others are not touched.
    for player in removed.read() {
        changes.clear();
        interest.grid.remove(player, &mut changes);
        interest.link_of.remove(&player);
        interest.crossings.forget(player);
    }
    // New players are placed now (a pair must not be sent for one tick); a player whose cell
    // changed is queued with its latest cell.
    let mut joined = Vec::new();
    for (player, pos, owner) in &players {
        let cell = cell_of(pos);
        interest.link_of.insert(player, owner.owner);
        match interest.grid.cell_of(player) {
            None => joined.push((player, cell)),
            Some(indexed) => interest.crossings.note(player, cell, indexed),
        }
    }
    for (player, cell) in joined {
        changes.clear();
        interest.grid.place(player, cell, &mut changes);
        for &change in &changes {
            apply(&mut commands, &interest.link_of, change);
        }
        interest.shown += changes.len() as u64;
        // Replicon shows every pair by default: hide each far one, both ways.
        let link = interest.link_of.get(&player).copied();
        let far: Vec<Entity> = interest
            .link_of
            .keys()
            .copied()
            .filter(|&other| {
                other != player
                    && interest.grid.cell_of(other).is_some()
                    && !interest.grid.is_visible(player, other)
            })
            .collect();
        for other in far {
            if let (Some(link), Some(&other_link)) = (link, interest.link_of.get(&other)) {
                commands.lose_visibility(player, other_link);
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
        for &change in &changes {
            if change.visible {
                interest.shown += 1;
            } else {
                interest.hidden += 1;
            }
            apply(&mut commands, &interest.link_of, change);
        }
    }
    interest.deferred += interest.crossings.waiting() as u64;
    // A link admitted into replication starts with every entity visible: set each pair of
    // its player again (never its own player).
    if !admitted.is_empty() {
        let player_of: HashMap<Entity, Entity> =
            interest.link_of.iter().map(|(&p, &l)| (l, p)).collect();
        let indexed: HashSet<Entity> = interest.link_of.keys().copied().collect();
        for link in &admitted {
            let Some(&player) = player_of.get(&link) else {
                continue;
            };
            for &other in &indexed {
                if other == player || interest.grid.cell_of(other).is_none() {
                    continue;
                }
                if interest.grid.is_visible(player, other) {
                    commands.gain_visibility(other, link);
                } else {
                    commands.lose_visibility(other, link);
                }
            }
        }
    }
}
