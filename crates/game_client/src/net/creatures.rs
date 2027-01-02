//! What the server tells of the creatures near the player (ADR 0096), kept until the frame's `Scene` stage,
//! where `crate::creatures` takes it.

use std::collections::HashMap;

use bevy::prelude::*;
use game_protocol::{CreatureEvent, CreatureName, CreaturesToClient};
use game_voxel::ItemTypeId;
use lightyear::prelude::MessageReceiver;

use crate::session::land::{Marked, ShownRealm};

/// The most events that wait: far above what one frame brings.
const MOST_WAITING: usize = 64 * 1024;

/// The most kinds kept, whatever the server tells: as many as a set of packs may have.
const MOST_KINDS: usize = game_content::creatures::MAX_CREATURES;

/// What happened to creatures since the last frame, in order.
#[derive(Resource, Default, Debug)]
pub struct CreaturesTold(pub Vec<CreatureEvent>);

/// What may be used on the creatures of each kind (ADR 0102); nothing on those of another.
#[derive(Resource, Default, Debug)]
pub struct CreaturesTake(HashMap<CreatureName, Taken>);

#[derive(Default, Debug)]
struct Taken {
    items: Vec<ItemTypeId>,
    /// An empty hand too.
    bare: bool,
}

impl CreaturesTake {
    /// Whether what is in hand, or an empty hand, is for a creature of `kind`.
    pub fn takes(&self, kind: &CreatureName, item: Option<ItemTypeId>) -> bool {
        self.0.get(kind).is_some_and(|taken| match item {
            Some(item) => taken.items.contains(&item),
            None => taken.bare,
        })
    }

    fn told(&mut self, kind: CreatureName, items: &[ItemTypeId], bare: bool) {
        if self.0.len() < MOST_KINDS || self.0.contains_key(&kind) {
            let items = items.to_vec();
            self.0.insert(kind, Taken { items, bare });
        }
    }
}

pub(super) fn plugin(app: &mut App) {
    // Every frame: lightyear drops unread messages in `Last`.
    app.init_resource::<CreaturesTold>()
        .init_resource::<CreaturesTake>()
        .init_resource::<ShownRealm>()
        .add_systems(
            Update,
            // Both mark what came of the land shown (`ShownRealm`).
            receive
                .in_set(crate::schedule::ClientSet::Receive)
                .before(crate::terrain::far::FarMessages),
        );
    crate::session::land::reset_with_land::<CreaturesTold>(app);
    crate::session::reset_on_leave::<CreaturesTake>(app);
}

fn receive(
    mut links: Query<'_, '_, &mut MessageReceiver<CreaturesToClient>>,
    mut told: ResMut<'_, CreaturesTold>,
    mut take: ResMut<'_, CreaturesTake>,
    mut shown: ResMut<'_, ShownRealm>,
) {
    for mut receiver in &mut links {
        for message in receiver.receive() {
            match message {
                CreaturesToClient::EnterRealm { epoch } => shown.marked(Marked::Creatures, epoch),
                // Of a land left since (ADR 0109): none of them is in the one shown.
                CreaturesToClient::Events { .. } if shown.awaits(Marked::Creatures) => {}
                // A client that draws nothing takes none of them.
                CreaturesToClient::Events { events } => {
                    if told.0.len() < MOST_WAITING {
                        told.0.extend_from_slice(events.as_slice());
                    }
                }
                CreaturesToClient::Takes { kind, items, bare } => {
                    take.told(kind, items.as_slice(), bare);
                }
            }
        }
    }
}
