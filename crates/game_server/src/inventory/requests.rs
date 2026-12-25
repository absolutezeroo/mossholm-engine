//! The slot actions a player's client asked for (ADR 0025): queued by the intent reader and
//! applied the same tick, at a bounded rate.

use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_protocol::SlotAction;
use game_sim::Tick;

use super::actions::Rejected;
use super::sync::Told;
use super::system::ItemSystem;
use crate::rate::Bucket;

/// Default of `slot_action_burst` in `server.ron`.
pub const DEFAULT_SLOT_ACTION_BURST: u32 = 20;
/// Default of `slot_action_refill_ticks`: ten actions a second once the burst is spent.
pub const DEFAULT_SLOT_ACTION_REFILL_TICKS: u32 = 3;
/// Range of `slot_action_burst`.
pub const SLOT_ACTION_BURST_RANGE: RangeInclusive<u32> = 1..=1_000;
/// Range of `slot_action_refill_ticks`.
pub const SLOT_ACTION_REFILL_TICKS_RANGE: RangeInclusive<u32> = 1..=3_000;
/// Slot actions kept per player and frame, the rest dropped: far more than a person asks.
pub const MAX_SLOT_ACTIONS_PER_FRAME: usize = 8;

/// The rate of one player's slot actions (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SlotActionLimits {
    /// Actions in a burst (the bucket's size).
    pub burst: u32,
    /// Ticks per action given back.
    pub refill_ticks: u32,
}

impl Default for SlotActionLimits {
    fn default() -> Self {
        Self {
            burst: DEFAULT_SLOT_ACTION_BURST,
            refill_ticks: DEFAULT_SLOT_ACTION_REFILL_TICKS,
        }
    }
}

/// On a player: the slot actions read this frame, and what became of the others. They go with
/// the player: what waits when it leaves is done to nothing.
#[derive(Component, Default, Debug)]
pub struct SlotRequests {
    queue: Vec<SlotAction>,
    /// Full at the first action.
    bucket: Option<Bucket>,
    /// Actions past the frame's or the rate's limit, dropped unanswered.
    pub dropped: u32,
    /// Actions that changed nothing.
    pub refused: u32,
}

impl SlotRequests {
    pub(crate) fn push(&mut self, action: SlotAction) {
        if self.queue.len() < MAX_SLOT_ACTIONS_PER_FRAME {
            self.queue.push(action);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
    }
}

/// On a player: the hotbar slot it last selected, one of its inventory's.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct SelectedSlot(pub u16);

/// Does what each player asked, in the order asked. One whose view was not what the server
/// holds is sent its inventory again, once however many actions said so.
pub(super) fn apply_slot_requests(
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &mut SlotRequests,
            &mut SelectedSlot,
            Option<&mut Told>,
        ),
    >,
    mut items: ItemSystem<'_, '_>,
    limits: Res<'_, SlotActionLimits>,
    tick: Res<'_, Tick>,
) {
    for (player, mut requests, mut selected, told) in &mut players {
        if requests.queue.is_empty() {
            continue;
        }
        let requests = &mut *requests;
        let bucket = requests
            .bucket
            .get_or_insert_with(|| Bucket::full(*tick, limits.burst, limits.refill_ticks));
        let mut stale = false;
        for action in requests.queue.drain(..) {
            if !bucket.take(*tick) {
                requests.dropped = requests.dropped.saturating_add(1);
                continue;
            }
            match items.act(player, &action) {
                Ok(Some(slot)) => selected.0 = slot,
                Ok(None) => {}
                Err(why) => {
                    requests.refused = requests.refused.saturating_add(1);
                    stale |= why == Rejected::Stale;
                    // `debug` only: a client could drive a `warn`.
                    debug!(?why, ?action, "slot action refused");
                }
            }
        }
        if stale && let Some(mut told) = told {
            told.forget();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;
    use std::sync::LazyLock;

    use game_content::ItemRegistry;
    use game_persistence::{PlayerSession, StoredStack};
    use game_protocol::{Container, ItemId, PlayerId, Seen, SlotRef};
    use game_sim::Items;

    use super::super::{Inventory, InventoryLimits, ItemIds};
    use super::*;
    use crate::session::SessionPlayer;
    use crate::world::ChunkSaves;

    static ITEMS: LazyLock<ItemRegistry> =
        LazyLock::new(|| game_content::test_support::shipped().items);

    /// A player holding ten of a block, its actions applied at each update.
    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.insert_resource(Items(ITEMS.clone()))
            .insert_resource(ItemIds::default())
            .insert_resource(InventoryLimits { slots: 9 })
            .insert_resource(SlotActionLimits {
                burst: 5,
                refill_ticks: 10,
            })
            .init_resource::<ChunkSaves>()
            .init_resource::<Tick>()
            .add_systems(Update, apply_slot_requests);
        let session = SessionPlayer {
            player: PlayerId::new(1).unwrap(),
            session: PlayerSession::FIRST,
        };
        let inventory = Inventory::from_stored(vec![StoredStack {
            item: ItemId::new(1).unwrap(),
            name: "mossholm_survival:amethyst_block".to_owned(),
            quantity: NonZeroU16::new(10).unwrap(),
            slot: 0,
        }]);
        let player = app.world_mut().spawn((session, inventory)).id();
        (app, player)
    }

    fn ask(app: &mut App, player: Entity, action: &SlotAction, times: usize) {
        let mut requests = app.world_mut().get_mut::<SlotRequests>(player).unwrap();
        for _ in 0..times {
            requests.push(action.clone());
        }
    }

    /// `(dropped, refused)`.
    fn counted(app: &App, player: Entity) -> (u32, u32) {
        let requests = app.world().get::<SlotRequests>(player).unwrap();
        (requests.dropped, requests.refused)
    }

    #[test]
    fn actions_past_the_frames_and_the_rates_limit_are_dropped() {
        let (mut app, player) = app();
        let select = SlotAction::SelectHotbar { slot: 2 };
        // Eight kept of twelve, five of them taken.
        ask(&mut app, player, &select, 12);
        app.update();
        assert_eq!(counted(&app, player), (4 + 3, 0));
        assert_eq!(
            app.world().get::<SelectedSlot>(player),
            Some(&SelectedSlot(2))
        );
        // Two tokens back after twenty ticks.
        app.world_mut().resource_mut::<Tick>().0 = 20;
        ask(&mut app, player, &select, 3);
        app.update();
        assert_eq!(counted(&app, player), (4 + 3 + 1, 0));
    }

    #[test]
    fn nothing_moves_while_the_world_saves_nothing() {
        let (mut app, player) = app();
        let before = app.world().get::<Inventory>(player).unwrap().clone();
        app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
        let part = SlotAction::Move {
            from: Seen {
                at: SlotRef {
                    container: Container::Player,
                    slot: 0,
                },
                item: ItemId::new(1).unwrap(),
                count: NonZeroU16::new(10).unwrap(),
                revision: before.revision(),
            },
            to: SlotRef {
                container: Container::Player,
                slot: 1,
            },
            count: NonZeroU16::new(4).unwrap(),
        };
        ask(&mut app, player, &part, 1);
        app.update();
        assert_eq!(app.world().get::<Inventory>(player), Some(&before));
        assert_eq!(counted(&app, player), (0, 1));
        assert!(
            app.world()
                .resource::<ChunkSaves>()
                .pending_item_ops()
                .is_empty()
        );
    }
}
